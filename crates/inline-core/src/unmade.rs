//! Unmade with AI: cuts the labels that say "made with AI" out of a picture's file. Content
//! Credentials (C2PA), the IPTC and XMP words platforms look for, and what image generators
//! write into their files.
//!
//! The picture itself is never decoded or saved again, so nothing about it changes. An
//! invisible mark in the pixels, such as Google's SynthID, isn't a label and stays.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::{Regex, RegexBuilder};
use serde::Serialize;

use crate::{Error, Result};

/// The biggest file taken.
const MOST: u64 = 400 << 20;
/// How much of a label's text is kept to show.
const SHOWN: usize = 4000;

/// One label that was in a picture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AiLabel {
    /// What it's called: `Content Credentials (C2PA)`.
    pub kind: String,
    /// What it said, as far as it can be read.
    pub words: String,
}

/// A picture without its labels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unmade {
    pub bytes: Vec<u8>,
    pub labels: Vec<AiLabel>,
}

/// What came of one file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnmadeFile {
    pub original: PathBuf,
    /// The copy without labels, beside the original. None when there was nothing to cut.
    pub clean: Option<PathBuf>,
    pub labels: Vec<AiLabel>,
}

impl UnmadeFile {
    /// What the labels said, in a sentence.
    pub fn said(&self) -> String {
        said(&self.labels)
    }
}

fn regex(re: &str) -> Regex {
    // Checked by the tests: these are all written here.
    RegexBuilder::new(re)
        .size_limit(40 << 20)
        .build()
        .unwrap_or_else(|e| panic!("bad pattern {re}: {e}"))
}

/// Words that call a picture AI's, or that only an image generator writes.
static AI: LazyLock<Regex> = LazyLock::new(|| {
    regex(concat!(
        r"(?i)trainedAlgorithmicMedia|algorithmicMedia\b|compositeSynthetic|\bc2pa\b|c2pa\.|contentauth|contentcredentials",
        r"|generative[ _-]?(?:fill|expand|ai|credits?|upscale|remove|model|recolou?r)|made with (?:google )?ai\b",
        r"|\bai[- ]generated|generated (?:by|with|using) (?:an? )?(?:ai\b|artificial)",
        r"|midjourney|dall[·.\- ]?e\b|adobe[ _]firefly|firefly (?:image|video)|stable[ _-]?diffusion|sdxl|comfyui|novelai|invokeai",
        r"|openai|chatgpt|gpt-image|gpt-4o|google gemini|gemini [0-9]|\bimagen ?[0-9]|black forest labs|flux[.\- ]?1|ideogram ai|leonardo\.ai",
        r"|bing image creator|microsoft designer|\bgrok\b|negative prompt:|steps: ?\d+, ?sampler|cfg scale|job id: ?[0-9a-f]{8}-"
    ))
});

/// Properties that exist to say it, whatever they hold.
const NAMES: &str = "DigitalSourceType|DigitalSourceFileType|AISystemUsed|AISystemVersionUsed|AIPromptInformation|AIPromptWriterName";

/// What generators call the text they put in a PNG.
const GENERATOR_KEYS: [&str; 14] = [
    "parameters",
    "prompt",
    "workflow",
    "negative_prompt",
    "dream",
    "sd-metadata",
    "sd_metadata",
    "invokeai_metadata",
    "invokeai_graph",
    "invokeai_workflow",
    "fooocus_scheme",
    "generation_data",
    "smproj",
    "aigc",
];

fn label(labels: &mut Vec<AiLabel>, kind: &str, words: impl Into<String>) {
    let words = words.into();
    let words: String = words.trim().chars().take(SHOWN).collect();
    match labels.iter_mut().find(|l| l.kind == kind) {
        Some(l) => {
            if !words.is_empty() && !l.words.contains(&words) && l.words.len() < SHOWN {
                if !l.words.is_empty() {
                    l.words.push('\n');
                }
                l.words.push_str(&words);
            }
        }
        None => labels.push(AiLabel {
            kind: kind.into(),
            words,
        }),
    }
}

const C2PA: &str = "Content Credentials (C2PA)";
const XMP: &str = "Photo details (XMP)";
const IPTC: &str = "Photo details (IPTC)";
const EXIF: &str = "Camera details (Exif)";
const TEXT: &str = "Text from an image generator";

/// The readable words in a binary label, each once, in order.
fn words_in(bytes: &[u8]) -> String {
    let mut out: Vec<String> = Vec::new();
    for run in bytes.split(|b| !(0x20..0x7f).contains(b)) {
        // Hashes and certificates are long runs too, but without a space or a dot.
        let s = String::from_utf8_lossy(run);
        let s = s.trim();
        let letters = s.chars().filter(|c| c.is_ascii_alphabetic()).count();
        let ok = s.len() >= 5
            && letters * 10 >= s.len() * 7
            && (s.len() < 40 || s.contains([' ', '/', '.', ':']));
        if ok && !out.iter().any(|o| o == s) {
            out.push(s.to_string());
        }
        if out.len() == 80 {
            break;
        }
    }
    out.join("\n")
}

/// The picture's bytes without any label, and the labels that were in it.
pub fn unmake(bytes: &[u8]) -> Result<Unmade> {
    let mut labels = Vec::new();
    let clean = if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        jpeg(bytes, &mut labels)
    } else if bytes.starts_with(PNG) {
        png(bytes, &mut labels)
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        webp(bytes, &mut labels)
    } else if bytes.starts_with(b"GIF8") {
        gif(bytes, &mut labels)
    } else if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
        let mut b = bytes.to_vec();
        tiff(&mut b, &mut labels);
        Some(b)
    } else if bytes.get(4..8) == Some(b"ftyp") {
        heif(bytes, &mut labels)
    } else {
        return Err(Error::Invalid(
            "That isn't a picture Inline can clean. It takes JPEG, PNG, WebP, GIF, TIFF, AVIF and HEIC."
                .into(),
        ));
    };
    let bytes = clean.ok_or_else(|| {
        Error::Invalid("That picture's file is damaged, so Inline left it alone.".into())
    })?;
    Ok(Unmade { bytes, labels })
}

/// What the labels said, as a sentence: `It said: edited with AI in Adobe Photoshop.`
pub fn said(labels: &[AiLabel]) -> String {
    if labels.is_empty() {
        return "It had no AI label.".into();
    }
    let all: String = labels
        .iter()
        .map(|l| l.words.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let low = all.to_lowercase();
    const TOOLS: [(&str, &str); 22] = [
        ("photoshop", "Adobe Photoshop"),
        ("lightroom", "Adobe Lightroom"),
        ("illustrator", "Adobe Illustrator"),
        ("adobe express", "Adobe Express"),
        ("firefly", "Adobe Firefly"),
        ("chatgpt", "ChatGPT"),
        ("dall", "DALL·E"),
        ("openai", "OpenAI"),
        ("gpt-image", "OpenAI"),
        ("midjourney", "Midjourney"),
        ("google ai", "Google AI"),
        ("google", "Google AI"),
        ("microsoft", "Microsoft"),
        ("comfyui", "ComfyUI"),
        ("novelai", "NovelAI"),
        ("invokeai", "InvokeAI"),
        ("grok", "Grok"),
        ("black forest labs", "FLUX"),
        ("ideogram", "Ideogram"),
        ("canva", "Canva"),
        ("sampler", "Stable Diffusion"),
        ("stable diffusion", "Stable Diffusion"),
    ];
    let by = TOOLS.iter().find(|(k, _)| low.contains(k)).map(|(_, n)| *n);
    let generative = [
        ("generative fill", "Generative Fill"),
        ("generative_fill", "Generative Fill"),
        ("generativefill", "Generative Fill"),
        ("generative expand", "Generative Expand"),
        ("generative_expand", "Generative Expand"),
    ]
    .iter()
    .find(|(k, _)| low.contains(k))
    .map(|(_, n)| *n);
    let edited = low.contains("compositewithtrained") || low.contains("compositesynthetic");
    let made = low.contains("trainedalgorithmicmedia") && !edited
        || labels.iter().any(|l| l.kind == TEXT)
        || low.contains("made with");
    let doing = match (generative, edited, made) {
        (Some(g), ..) => format!("edited with {g}"),
        (None, true, _) => "edited with AI".into(),
        (None, false, true) => "made with AI".into(),
        _ if AI.is_match(&all) && by.is_some_and(|b| b != "Adobe Photoshop") => {
            "made with AI".into()
        }
        _ => {
            return match by {
                Some(b) => format!("It said it came from {b}. Some sites show that as AI."),
                None => "It had a label some sites show as AI.".into(),
            };
        }
    };
    match by {
        // A generator made it; an editor is where it was made.
        Some(b) if doing.ends_with("with AI") && !b.starts_with("Adobe") => {
            format!("It said: {} with {b}.", doing.trim_end_matches(" with AI"))
        }
        Some(b) => format!("It said: {doing} in {b}."),
        None => format!("It said: {doing}."),
    }
}

/// Cleans a picture into a copy beside it, `poster clean.jpg`. The original isn't touched.
pub fn unmake_file(original: &Path) -> Result<UnmadeFile> {
    let size = std::fs::metadata(original)
        .map_err(|e| Error::io(original.display(), e))?
        .len();
    if size > MOST {
        return Err(Error::Invalid("That file is too big.".into()));
    }
    let bytes = std::fs::read(original).map_err(|e| Error::io(original.display(), e))?;
    let done = unmake(&bytes)?;
    let mut out = UnmadeFile {
        original: original.to_path_buf(),
        clean: None,
        labels: done.labels,
    };
    if out.labels.is_empty() {
        return Ok(out);
    }
    // Looked at again, so "gone" is never just hoped.
    if let Some(left) = unmake(&done.bytes)?.labels.first() {
        return Err(Error::Invalid(format!(
            "Part of a label is still there ({}), so Inline didn't save a copy.",
            left.kind
        )));
    }
    let stem = original
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = original
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    for n in 1..1000 {
        let name = match n {
            1 => format!("{stem} clean{ext}"),
            n => format!("{stem} clean {n}{ext}"),
        };
        let path = original.with_file_name(name);
        // Done before: that copy is the one.
        if std::fs::read(&path).is_ok_and(|b| b == done.bytes) {
            out.clean = Some(path);
            return Ok(out);
        }
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut f) => {
                use std::io::Write;
                if let Err(e) = f.write_all(&done.bytes) {
                    drop(f);
                    let _ = std::fs::remove_file(&path);
                    return Err(Error::io(path.display(), e));
                }
                out.clean = Some(path);
                return Ok(out);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(Error::io(path.display(), e)),
        }
    }
    Err(Error::Invalid(
        "There are too many copies of that picture already.".into(),
    ))
}

// ---------------------------------------------------------------------------
// XMP
// ---------------------------------------------------------------------------

enum Xmp {
    Same,
    Changed(String),
    Gone,
}

/// Takes the AI words out of an XMP packet, and keeps the rest: who made it, its rating.
fn xmp(text: &str, labels: &mut Vec<AiLabel>) -> Xmp {
    static NAMED: LazyLock<[Regex; 3]> = LazyLock::new(|| {
        [
            regex(&format!(
                r#"\s[\w.-]+:(?:{NAMES})\s*=\s*(?:"[^"]*"|'[^']*')"#
            )),
            regex(&format!(
                r"(?s)<[\w.-]+:(?:{NAMES})(?:\s[^>]*)?(?:/>|>.*?</[\w.-]+:(?:{NAMES})>)"
            )),
            // Where C2PA's label is, when it's on the web instead of in the file.
            regex(
                r#"(?s)\sdcterms:provenance\s*=\s*(?:"[^"]*"|'[^']*')|<dcterms:provenance(?:\s[^>]*)?(?:/>|>.*?</dcterms:provenance>)"#,
            ),
        ]
    });
    /// One line of an editing history, one attribute, one plain element.
    static PARTS: LazyLock<[Regex; 4]> = LazyLock::new(|| {
        [
            regex(r"(?s)<rdf:li\b[^>]*/>"),
            regex(r"(?s)<rdf:li\b[^>]*[^/>]>.*?</rdf:li>|<rdf:li>.*?</rdf:li>"),
            regex(r#"\s[\w.-]+:[\w.-]+\s*=\s*(?:"[^"]*"|'[^']*')"#),
            regex(r"<[\w.-]+:[\w.-]+(?:\s[^>]*)?>[^<]*</[\w.-]+:[\w.-]+>"),
        ]
    });
    let mut out = text.to_string();
    let mut cut: Vec<String> = Vec::new();
    for re in NAMED.iter() {
        out = re
            .replace_all(&out, |c: &regex::Captures| {
                cut.push(c[0].trim().to_string());
                ""
            })
            .into_owned();
    }
    if AI.is_match(&out) {
        for re in PARTS.iter() {
            out = re
                .replace_all(&out, |c: &regex::Captures| {
                    // A namespace is only an address for names.
                    if AI.is_match(&c[0]) && !c[0].trim_start().starts_with("xmlns:") {
                        cut.push(c[0].trim().to_string());
                        String::new()
                    } else {
                        c[0].to_string()
                    }
                })
                .into_owned();
        }
        static NAMESPACES: LazyLock<Regex> =
            LazyLock::new(|| regex(r#"\sxmlns:[\w.-]+\s*=\s*(?:"[^"]*"|'[^']*')"#));
        if AI.is_match(&NAMESPACES.replace_all(&out, "")) {
            label(labels, XMP, text);
            return Xmp::Gone;
        }
    }
    if cut.is_empty() {
        return Xmp::Same;
    }
    label(labels, XMP, cut.join("\n"));
    Xmp::Changed(out)
}

/// The same, for a packet that must stay as long as it was: spaces at its end make up for it.
fn xmp_in_place(bytes: &mut [u8], labels: &mut Vec<AiLabel>) {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return;
    };
    let new = match xmp(text, labels) {
        Xmp::Same => return,
        Xmp::Changed(t) => t,
        Xmp::Gone => String::new(),
    };
    let n = new.len().min(bytes.len());
    bytes[..n].copy_from_slice(&new.as_bytes()[..n]);
    bytes[n..].fill(b' ');
}

// ---------------------------------------------------------------------------
// Exif and TIFF
// ---------------------------------------------------------------------------

struct Order(bool);

impl Order {
    fn u16(&self, b: &[u8], at: usize) -> Option<u16> {
        let v: [u8; 2] = b.get(at..at + 2)?.try_into().ok()?;
        Some(if self.0 {
            u16::from_le_bytes(v)
        } else {
            u16::from_be_bytes(v)
        })
    }
    fn u32(&self, b: &[u8], at: usize) -> Option<u32> {
        let v: [u8; 4] = b.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if self.0 {
            u32::from_le_bytes(v)
        } else {
            u32::from_be_bytes(v)
        })
    }
    fn put16(&self, b: &mut [u8], at: usize, v: u16) {
        let v = if self.0 {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        };
        b[at..at + 2].copy_from_slice(&v);
    }
    fn put32(&self, b: &mut [u8], at: usize, v: u32) {
        let v = if self.0 {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        };
        b[at..at + 4].copy_from_slice(&v);
    }
    fn of(b: &[u8]) -> Option<Order> {
        match b.get(..4)? {
            b"II*\0" => Some(Order(true)),
            b"MM\0*" => Some(Order(false)),
            _ => None,
        }
    }
}

fn utf16(b: &[u8], little: bool) -> String {
    let units: Vec<u16> = b
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| {
            if little {
                u16::from_le_bytes(*c)
            } else {
                u16::from_be_bytes(*c)
            }
        })
        .collect();
    String::from_utf16_lossy(&units)
        .trim_end_matches('\0')
        .to_string()
}

/// A text field of Exif as words.
fn exif_text(tag: u16, v: &[u8], o: &Order) -> String {
    const COMMENT: u16 = 0x9286;
    if tag == COMMENT && v.starts_with(b"UNICODE\0") {
        // Software doesn't agree on the byte order here, so it's told from the text.
        let v = &v[8..];
        let zero_first = v.as_chunks::<2>().0.iter().filter(|c| c[0] == 0).count();
        let zero_second = v.as_chunks::<2>().0.iter().filter(|c| c[1] == 0).count();
        let little = if zero_first == zero_second {
            o.0
        } else {
            zero_second > zero_first
        };
        return utf16(v, little);
    }
    if (0x9C9B..=0x9C9F).contains(&tag) {
        return utf16(v, true);
    }
    let v = if tag == COMMENT && v.len() > 8 {
        &v[8..]
    } else {
        v
    };
    String::from_utf8_lossy(v)
        .trim_end_matches('\0')
        .to_string()
}

/// Cleans a TIFF, or the small one that Exif is, without moving anything in it.
fn tiff(b: &mut [u8], labels: &mut Vec<AiLabel>) {
    const EXIF_PART: u16 = 0x8769;
    const XMP_TAG: u16 = 700;
    const C2PA_TAG: u16 = 0xCD41;
    const DESCRIPTION: u16 = 0x010E;
    const ARTIST: u16 = 0x013B;
    let Some(o) = Order::of(b) else { return };
    // Grok signs its pictures: a signature as the description, an id as the artist.
    let mut signed = false;
    let mut parts: Vec<usize> = o.u32(b, 4).map(|v| v as usize).into_iter().collect();
    let mut seen = Vec::new();
    while let Some(at) = parts.pop() {
        if seen.contains(&at) || seen.len() > 64 {
            continue;
        }
        seen.push(at);
        let Some(count) = o.u16(b, at) else { continue };
        let mut n = count as usize;
        let first = at + 2;
        if b.len() < first + n * 12 {
            continue;
        }
        let mut i = 0;
        while i < n {
            let e = first + i * 12;
            let (Some(tag), Some(kind), Some(len)) =
                (o.u16(b, e), o.u16(b, e + 2), o.u32(b, e + 4))
            else {
                break;
            };
            if tag == EXIF_PART
                && let Some(v) = o.u32(b, e + 8)
            {
                parts.push(v as usize);
            }
            let size = match kind {
                1 | 2 | 6 | 7 => len as usize,
                _ => 0,
            };
            let from = if size <= 4 {
                Some(e + 8)
            } else {
                o.u32(b, e + 8).map(|v| v as usize)
            };
            let range = from.and_then(|f| Some(f..f.checked_add(size)?));
            let Some(range) = range.filter(|r| size > 0 && r.end <= b.len()) else {
                i += 1;
                continue;
            };
            if tag == XMP_TAG {
                xmp_in_place(&mut b[range], labels);
                i += 1;
                continue;
            }
            let gone = if tag == C2PA_TAG {
                label(labels, C2PA, words_in(&b[range.clone()]));
                true
            } else if matches!(kind, 1 | 2 | 7) && size < 4 << 20 {
                let text = exif_text(tag, &b[range.clone()], &o);
                let grok = tag == DESCRIPTION
                    && text
                        .strip_prefix("Signature: ")
                        .is_some_and(|s| s.len() > 60 && !s.trim().contains(' '));
                signed |= grok;
                // Notes of the camera's maker and small pictures aren't words.
                let ai = grok
                    || (signed && tag == ARTIST)
                    || (!matches!(tag, 0x927C | 0x02BC | 0x8649) && AI.is_match(&text));
                if ai {
                    label(
                        labels,
                        EXIF,
                        if grok {
                            "Grok's signature".into()
                        } else {
                            text
                        },
                    );
                }
                ai
            } else {
                false
            };
            if !gone {
                i += 1;
                continue;
            }
            // Its value is wiped, and the entries after it move up: those are all one size.
            b[range].fill(0);
            let end = first + n * 12;
            let next: Option<[u8; 4]> = b.get(end..end + 4).and_then(|v| v.try_into().ok());
            b.copy_within(e + 12..end, e);
            b[end - 12..end].fill(0);
            if let Some(next) = next {
                b[end - 12..end - 8].copy_from_slice(&next);
                b[end..end + 4].fill(0);
            }
            n -= 1;
            o.put16(b, at, n as u16);
        }
        if let Some(next) = o.u32(b, first + n * 12)
            && next != 0
        {
            parts.insert(0, next as usize);
        }
    }
}

/// Exif as it's stored in a file: maybe with `Exif\0\0` before it.
fn exif(b: &mut [u8], labels: &mut Vec<AiLabel>) {
    let skip = if b.starts_with(b"Exif\0\0") { 6 } else { 0 };
    tiff(&mut b[skip..], labels);
}

// ---------------------------------------------------------------------------
// JPEG
// ---------------------------------------------------------------------------

const XMP_HEAD: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const XMP_MORE: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";
const IRB_HEAD: &[u8] = b"Photoshop 3.0\0";

/// One marker segment: its kind, and what's in it.
type Segment<'a> = (u8, &'a [u8]);

/// A JPEG's segments before the picture, and where the picture starts.
fn segments(b: &[u8]) -> Option<(Vec<Segment<'_>>, usize)> {
    let mut out = Vec::new();
    let mut at = 2;
    loop {
        if *b.get(at)? != 0xFF {
            return None;
        }
        // Any number of FF may stand before a marker.
        while *b.get(at + 1)? == 0xFF {
            at += 1;
        }
        let kind = b[at + 1];
        if kind == 0xDA || kind == 0xD9 {
            return Some((out, at));
        }
        let len = u16::from_be_bytes([*b.get(at + 2)?, *b.get(at + 3)?]) as usize;
        if len < 2 {
            return None;
        }
        out.push((kind, b.get(at + 4..at + 2 + len)?));
        at += 2 + len;
    }
}

fn jpeg(b: &[u8], labels: &mut Vec<AiLabel>) -> Option<Vec<u8>> {
    let (all, picture) = segments(b)?;
    // Content Credentials go over several segments with one number.
    let box_of = |s: &[u8]| -> Option<u16> {
        (s.get(..2)? == b"JP" && s.get(12..16)? == b"jumb")
            .then(|| u16::from_be_bytes([s[2], s[3]]))
    };
    let mut creds: Vec<(u16, Vec<u8>)> = Vec::new();
    for (kind, s) in &all {
        if *kind == 0xEB
            && let Some(n) = box_of(s)
        {
            match creds.iter_mut().find(|(m, _)| *m == n) {
                Some((_, v)) => v.extend_from_slice(&s[16..]),
                None => creds.push((n, s[16..].to_vec())),
            }
        }
    }
    creds.retain(|(_, v)| find(v, b"c2pa").is_some());
    for (_, v) in &creds {
        label(labels, C2PA, words_in(v));
    }
    // The part of XMP that didn't fit in its segment.
    let more: Vec<u8> = all
        .iter()
        .filter(|(k, s)| *k == 0xE1 && s.starts_with(XMP_MORE))
        .filter_map(|(_, s)| s.get(XMP_MORE.len() + 40..))
        .flatten()
        .copied()
        .collect();
    let more_said = String::from_utf8_lossy(&more);
    let drop_more = AI.is_match(&more_said);
    if drop_more {
        let words: Vec<&str> = AI.find_iter(&more_said).map(|m| m.as_str()).collect();
        label(labels, XMP, words.join("\n"));
    }

    let mut out = Vec::with_capacity(b.len());
    out.extend_from_slice(&b[..2]);
    // Where the list of further pictures in the file is, in the old file and the new.
    let mut lists: Vec<(usize, usize)> = Vec::new();
    let mut old_at = 2;
    for (kind, s) in all {
        let mut keep = |s: &[u8]| {
            out.extend_from_slice(&[0xFF, kind]);
            out.extend_from_slice(&((s.len() + 2) as u16).to_be_bytes());
            out.extend_from_slice(s);
        };
        // Extra FFs before a marker aren't kept, so places are counted from the segments.
        let here = at_of(b, s);
        match kind {
            0xEB if box_of(s).is_some_and(|n| creds.iter().any(|(m, _)| *m == n)) => {}
            0xE1 if s.starts_with(XMP_HEAD) => {
                let text = String::from_utf8_lossy(&s[XMP_HEAD.len()..]);
                let text = if drop_more {
                    static LINK: LazyLock<Regex> = LazyLock::new(|| {
                        regex(
                            r#"\s[\w.-]+:HasExtendedXMP\s*=\s*(?:"[^"]*"|'[^']*')|<[\w.-]+:HasExtendedXMP>[^<]*</[\w.-]+:HasExtendedXMP>"#,
                        )
                    });
                    LINK.replace_all(&text, "").into_owned()
                } else {
                    text.into_owned()
                };
                match xmp(&text, labels) {
                    Xmp::Same if !drop_more => keep(s),
                    Xmp::Same => keep(&[XMP_HEAD, text.as_bytes()].concat()),
                    Xmp::Changed(t) => keep(&[XMP_HEAD, t.as_bytes()].concat()),
                    Xmp::Gone => {}
                }
            }
            0xE1 if s.starts_with(XMP_MORE) && drop_more => {}
            0xE1 if s.starts_with(b"Exif\0") => {
                let mut v = s.to_vec();
                exif(&mut v, labels);
                keep(&v);
            }
            0xED if s.starts_with(IRB_HEAD) => {
                let v = irb(&s[IRB_HEAD.len()..], labels);
                if !v.is_empty() {
                    keep(&[IRB_HEAD, &v].concat());
                }
            }
            0xFE if AI.is_match(&String::from_utf8_lossy(s)) => {
                label(labels, TEXT, String::from_utf8_lossy(s));
            }
            _ => {
                keep(s);
                if kind == 0xE2 && s.starts_with(b"MPF\0") {
                    lists.push((here, out.len() - s.len()));
                }
            }
        }
        old_at = here + s.len();
    }
    debug_assert!(old_at <= picture);
    let new_picture = out.len();
    out.extend_from_slice(&b[picture..]);
    for (old, new) in lists {
        further_pictures(&mut out, new, picture - old, new_picture - new, b.len());
    }
    Some(out)
}

/// Where a slice of `b` starts in it.
fn at_of(b: &[u8], part: &[u8]) -> usize {
    part.as_ptr() as usize - b.as_ptr() as usize
}

/// A phone's photo can hold more pictures after the first (its HDR part), found by how far
/// they are from the list in the first one. That has changed by what was cut out between.
fn further_pictures(out: &mut [u8], list: usize, before: usize, after: usize, _old_len: usize) {
    let shorter = before as i64 - after as i64;
    if shorter == 0 {
        return;
    }
    let start = list + 4;
    let Some(o) = out.get(start..).and_then(Order::of) else {
        return;
    };
    let Some(ifd) = o.u32(out, start + 4).map(|v| start + v as usize) else {
        return;
    };
    let Some(n) = o.u16(out, ifd) else { return };
    for i in 0..n as usize {
        let e = ifd + 2 + i * 12;
        if o.u16(out, e) != Some(0xB002) {
            continue;
        }
        let (Some(len), Some(at)) = (o.u32(out, e + 4), o.u32(out, e + 8)) else {
            return;
        };
        for k in 0..(len / 16) as usize {
            let p = start + at as usize + k * 16;
            let (Some(size), Some(offset)) = (o.u32(out, p + 4), o.u32(out, p + 8)) else {
                return;
            };
            if offset == 0 {
                o.put32(out, p + 4, (size as i64 - shorter).max(0) as u32);
            } else {
                o.put32(out, p + 8, (offset as i64 - shorter).max(0) as u32);
            }
        }
    }
}

/// Photoshop's own blocks: IPTC is one of them. Those with AI words go.
fn irb(b: &[u8], labels: &mut Vec<AiLabel>) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut at = 0;
    while b.get(at..at + 4) == Some(b"8BIM") {
        let Some(name) = b.get(at + 6).map(|n| *n as usize) else {
            break;
        };
        // Names and blocks are padded to even lengths.
        let head = at + 6 + (name + 2) / 2 * 2;
        let Some(size) = b
            .get(head..head + 4)
            .and_then(|v| v.try_into().ok())
            .map(|v: [u8; 4]| u32::from_be_bytes(v) as usize)
        else {
            break;
        };
        let Some(inside) = b.get(head + 4..(head + 4).saturating_add(size)) else {
            break;
        };
        let end = (head + 4 + size + size % 2).min(b.len());
        const IPTC_BLOCK: [u8; 2] = [0x04, 0x04];
        if b[at + 4..at + 6] == IPTC_BLOCK {
            let v = iptc(inside, labels);
            if v.len() == inside.len() {
                out.extend_from_slice(&b[at..end]);
            } else if !v.is_empty() {
                out.extend_from_slice(&b[at..head]);
                out.extend_from_slice(&(v.len() as u32).to_be_bytes());
                out.extend_from_slice(&v);
                if v.len() % 2 == 1 {
                    out.push(0);
                }
            }
        } else if size < 1 << 20 && AI.is_match(&String::from_utf8_lossy(inside)) {
            label(labels, "Photoshop's notes", words_in(inside));
        } else {
            out.extend_from_slice(&b[at..end]);
        }
        at = end;
    }
    out.extend_from_slice(&b[at..]);
    out
}

/// IPTC's fields, without those that say AI.
fn iptc(b: &[u8], labels: &mut Vec<AiLabel>) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut at = 0;
    while b.get(at) == Some(&0x1C) && at + 5 <= b.len() {
        let size = u16::from_be_bytes([b[at + 3], b[at + 4]]) as usize;
        let end = at + 5 + size;
        // A size over 32767 is written another way, and only used for pictures.
        if size > 0x7FFF || end > b.len() {
            break;
        }
        let text = String::from_utf8_lossy(&b[at + 5..end]);
        if AI.is_match(&text) {
            label(labels, IPTC, text);
        } else {
            out.extend_from_slice(&b[at..end]);
        }
        at = end;
    }
    out.extend_from_slice(&b[at..]);
    out
}

fn find(b: &[u8], what: &[u8]) -> Option<usize> {
    b.windows(what.len()).position(|w| w == what)
}

// ---------------------------------------------------------------------------
// PNG
// ---------------------------------------------------------------------------

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const PNG_XMP: &str = "XML:com.adobe.xmp";

fn inflate(b: &[u8]) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(b)
        .take(16 << 20)
        .read_to_end(&mut out)
        .ok()?;
    Some(out)
}

fn put_chunk(out: &mut Vec<u8>, kind: &[u8], inside: &[u8]) {
    out.extend_from_slice(&(inside.len() as u32).to_be_bytes());
    let from = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(inside);
    let mut crc = flate2::Crc::new();
    crc.update(&out[from..]);
    out.extend_from_slice(&crc.sum().to_be_bytes());
}

/// A PNG text chunk's name and words.
fn png_text(kind: &[u8], b: &[u8]) -> Option<(String, String)> {
    let zero = b.iter().position(|c| *c == 0)?;
    let key = String::from_utf8_lossy(&b[..zero]).into_owned();
    let rest = &b[zero + 1..];
    let latin = |v: &[u8]| -> String {
        // It should be Latin-1, and is often UTF-8.
        String::from_utf8(v.to_vec()).unwrap_or_else(|_| v.iter().map(|c| *c as char).collect())
    };
    let words = match kind {
        b"tEXt" => latin(rest),
        b"zTXt" => latin(&inflate(rest.get(1..)?)?),
        _ => {
            let packed = *rest.first()? == 1;
            let mut words = rest.get(2..)?;
            // The language, and the name in that language.
            for _ in 0..2 {
                words = &words[words.iter().position(|c| *c == 0)? + 1..];
            }
            if packed {
                String::from_utf8_lossy(&inflate(words)?).into_owned()
            } else {
                String::from_utf8_lossy(words).into_owned()
            }
        }
    };
    Some((key, words))
}

fn png(b: &[u8], labels: &mut Vec<AiLabel>) -> Option<Vec<u8>> {
    let mut chunks: Vec<(&[u8], &[u8], &[u8])> = Vec::new();
    let mut at = PNG.len();
    loop {
        let len = u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize;
        let end = at.checked_add(12)?.checked_add(len)?;
        let whole = b.get(at..end)?;
        chunks.push((&whole[4..8], &whole[8..8 + len], whole));
        at = end;
        if &whole[4..8] == b"IEND" {
            break;
        }
    }
    let is_text = |k: &[u8]| matches!(k, b"tEXt" | b"zTXt" | b"iTXt");
    // A generator that names itself in one text wrote the others too.
    let by_generator = chunks
        .iter()
        .filter(|(k, ..)| is_text(k))
        .filter_map(|(k, v, _)| png_text(k, v))
        .any(|(key, words)| {
            matches!(
                key.as_str(),
                "Software" | "Source" | "Title" | "Description"
            ) && AI.is_match(&words)
        });
    let mut out = Vec::with_capacity(b.len());
    out.extend_from_slice(PNG);
    for (kind, inside, whole) in chunks {
        match kind {
            b"caBX" => label(labels, C2PA, words_in(inside)),
            b"eXIf" => {
                let mut v = inside.to_vec();
                exif(&mut v, labels);
                if v == inside {
                    out.extend_from_slice(whole);
                } else {
                    put_chunk(&mut out, kind, &v);
                }
            }
            k if is_text(k) => {
                let Some((key, words)) = png_text(k, inside) else {
                    out.extend_from_slice(whole);
                    continue;
                };
                if key == PNG_XMP {
                    match xmp(&words, labels) {
                        Xmp::Same => out.extend_from_slice(whole),
                        Xmp::Changed(t) => {
                            let v = [PNG_XMP.as_bytes(), b"\0\0\0\0\0", t.as_bytes()].concat();
                            put_chunk(&mut out, b"iTXt", &v);
                        }
                        Xmp::Gone => {}
                    }
                } else if GENERATOR_KEYS.contains(&key.to_lowercase().as_str())
                    || AI.is_match(&words)
                    || (by_generator
                        && matches!(
                            key.as_str(),
                            "Software"
                                | "Source"
                                | "Title"
                                | "Description"
                                | "Comment"
                                | "Author"
                                | "Generation time"
                                | "Creation Time"
                        ))
                {
                    label(labels, TEXT, format!("{key}: {words}"));
                } else {
                    out.extend_from_slice(whole);
                }
            }
            _ => out.extend_from_slice(whole),
        }
    }
    out.extend_from_slice(&b[at..]);
    Some(out)
}

// ---------------------------------------------------------------------------
// WebP
// ---------------------------------------------------------------------------

fn webp(b: &[u8], labels: &mut Vec<AiLabel>) -> Option<Vec<u8>> {
    const HAS_XMP: u8 = 0x04;
    let mut out = b.get(..12)?.to_vec();
    let mut header = None;
    let mut xmp_gone = false;
    let mut at = 12;
    let put = |out: &mut Vec<u8>, kind: &[u8], v: &[u8]| {
        out.extend_from_slice(kind);
        out.extend_from_slice(&(v.len() as u32).to_le_bytes());
        out.extend_from_slice(v);
        if v.len() % 2 == 1 {
            out.push(0);
        }
    };
    let end = (8 + u32::from_le_bytes(b.get(4..8)?.try_into().ok()?) as usize).min(b.len());
    while at + 8 <= end {
        let kind = &b[at..at + 4];
        let len = u32::from_le_bytes(b[at + 4..at + 8].try_into().ok()?) as usize;
        let inside = b.get(at + 8..(at + 8).checked_add(len)?)?;
        match kind {
            b"C2PA" => label(labels, C2PA, words_in(inside)),
            b"XMP " => match xmp(&String::from_utf8_lossy(inside), labels) {
                Xmp::Same => put(&mut out, kind, inside),
                Xmp::Changed(t) => put(&mut out, kind, t.as_bytes()),
                Xmp::Gone => xmp_gone = true,
            },
            b"EXIF" => {
                let mut v = inside.to_vec();
                exif(&mut v, labels);
                put(&mut out, kind, &v);
            }
            _ => {
                if kind == b"VP8X" {
                    header = Some(out.len() + 8);
                }
                put(&mut out, kind, inside);
            }
        }
        at += 8 + len + len % 2;
    }
    if let Some(h) = header.filter(|h| xmp_gone && *h < out.len()) {
        out[h] &= !HAS_XMP;
    }
    let size = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    // Whatever stands after the picture isn't part of it, and stays.
    out.extend_from_slice(b.get(end + end % 2..).unwrap_or_default());
    Some(out)
}

// ---------------------------------------------------------------------------
// GIF
// ---------------------------------------------------------------------------

fn gif(b: &[u8], labels: &mut Vec<AiLabel>) -> Option<Vec<u8>> {
    // A run of blocks, each with its length before it, ended by an empty one.
    let blocks_end = |mut at: usize| -> Option<usize> {
        loop {
            let n = *b.get(at)? as usize;
            at += 1 + n;
            if n == 0 {
                return Some(at);
            }
        }
    };
    let table = |flags: u8| -> usize {
        if flags & 0x80 != 0 {
            3 << ((flags & 7) + 1)
        } else {
            0
        }
    };
    let mut at = 13 + table(*b.get(10)?);
    let mut out = b.get(..at)?.to_vec();
    loop {
        match *b.get(at)? {
            0x2C => {
                let end = blocks_end(at + 11 + table(*b.get(at + 9)?))?;
                out.extend_from_slice(&b[at..end]);
                at = end;
            }
            0x21 => {
                let kind = *b.get(at + 1)?;
                let end = blocks_end(at + 2)?;
                let whole = &b[at..end];
                let who = whole.get(3..14).unwrap_or_default();
                if kind == 0xFF && who.starts_with(b"C2PA_GIF") {
                    label(labels, C2PA, words_in(whole));
                } else if kind == 0xFF
                    && who.starts_with(b"XMP Data")
                    && AI.is_match(&String::from_utf8_lossy(whole))
                {
                    label(labels, XMP, words_in(whole));
                } else if kind == 0xFE && AI.is_match(&String::from_utf8_lossy(whole)) {
                    label(labels, TEXT, words_in(whole));
                } else {
                    out.extend_from_slice(whole);
                }
                at = end;
            }
            _ => {
                out.extend_from_slice(&b[at..]);
                return Some(out);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// AVIF and HEIC
// ---------------------------------------------------------------------------

/// Everything in these files is found by its place in the file, so nothing may move: a label's
/// box becomes an empty one of the same size.
fn heif(b: &[u8], labels: &mut Vec<AiLabel>) -> Option<Vec<u8>> {
    const C2PA_BOX: [u8; 16] = [
        0xD8, 0xFE, 0xC3, 0xD6, 0x1B, 0x0E, 0x48, 0x3C, 0x92, 0x97, 0x58, 0x28, 0x87, 0x7E, 0xC4,
        0x81,
    ];
    let brand = b.get(8..12)?;
    if ![
        b"avif", b"avis", b"heic", b"heix", b"heim", b"heis", b"mif1", b"msf1",
    ]
    .iter()
    .any(|k| *k == brand)
    {
        return None;
    }
    let mut out = b.to_vec();
    let mut at = 0;
    while at + 8 <= b.len() {
        let small = u32::from_be_bytes(b[at..at + 4].try_into().ok()?) as usize;
        let (len, head) = match small {
            0 => (b.len() - at, 8),
            1 => (
                usize::try_from(u64::from_be_bytes(b.get(at + 8..at + 16)?.try_into().ok()?))
                    .ok()?,
                16,
            ),
            n => (n, 8),
        };
        let end = at
            .checked_add(len)
            .filter(|e| len >= head && *e <= b.len())?;
        let inside = &b[at + head..end];
        if &b[at + 4..at + 8] == b"uuid" && inside.starts_with(&C2PA_BOX) {
            label(labels, C2PA, words_in(&inside[16..]));
            out[at + 4..at + 8].copy_from_slice(b"free");
            out[at + head..end].fill(0);
        }
        at = end;
    }
    if let (Some(from), Some(to)) = (find(&out, b"<x:xmpmeta"), find(&out, b"</x:xmpmeta>"))
        && from < to
    {
        xmp_in_place(&mut out[from..to + 12], labels);
    }
    // Exif is an item of its own: four bytes that say how far in it starts, sometimes its
    // name, then a small TIFF. Its end isn't known here, but it's walked by its own lengths.
    let starts: Vec<usize> = out
        .windows(8)
        .enumerate()
        .filter(|(_, w)| (w[..4] == [0; 4] || w[..4] == *b"if\0\0") && Order::of(&w[4..]).is_some())
        .map(|(i, _)| i + 4)
        .collect();
    for at in starts {
        tiff(&mut out[at..], labels);
    }
    Some(out)
}

#[cfg(test)]
mod tests;
