use super::*;

const MANIFEST: &[u8] = b"\0\0\0\x20jumbc2pa\0\x11\0\x10\x01claim_generator\0Adobe Photoshop 26.1\x01\x02c2pa.edited\0http://cv.iptc.org/newscodes/digitalsourcetype/compositeWithTrainedAlgorithmicMedia\x01Generative Fill\0";
const GOOD_XMP: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:c2pa="http://c2pa.org/" xmp:Rating="4" xmp:CreatorTool="Adobe Photoshop 26.1"@@><dc:creator><rdf:Seq><rdf:li>Mara</rdf:li></rdf:Seq></dc:creator>##</rdf:Description></rdf:RDF></x:xmpmeta>"#;

fn packet(attribute: &str, inside: &str) -> String {
    GOOD_XMP.replace("@@", attribute).replace("##", inside)
}

const AI_ATTRIBUTE: &str = r#" Iptc4xmpExt:DigitalSourceType="http://cv.iptc.org/newscodes/digitalsourcetype/trainedAlgorithmicMedia""#;

fn segment(kind: u8, v: &[u8]) -> Vec<u8> {
    let mut out = vec![0xFF, kind];
    out.extend_from_slice(&((v.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(v);
    out
}

/// Not a picture anyone could look at, but a well-formed file: the part from FF DA on is what
/// must come out as it went in.
const SCAN: &[u8] = b"\xFF\xDA\0\x08\x01\x01\0\0\x3F\0some picture data \xFF\0 c2pa \xFF\xD9";

fn a_jpeg(parts: &[Vec<u8>]) -> Vec<u8> {
    [&[0xFF, 0xD8][..], &parts.concat(), SCAN].concat()
}

fn credentials(n: u16, z: u32, v: &[u8]) -> Vec<u8> {
    let mut s = b"JP".to_vec();
    s.extend_from_slice(&n.to_be_bytes());
    s.extend_from_slice(&z.to_be_bytes());
    s.extend_from_slice(b"\0\0\x10\0jumb");
    s.extend_from_slice(v);
    segment(0xEB, &s)
}

/// A little-endian Exif with these text fields, `next` pointing nowhere.
fn an_exif(fields: &[(u16, u16, &[u8])]) -> Vec<u8> {
    let mut b = b"II*\0\x08\0\0\0".to_vec();
    b.extend_from_slice(&(fields.len() as u16).to_le_bytes());
    let mut far = 8 + 2 + fields.len() * 12 + 4;
    let mut data = Vec::new();
    for (tag, kind, v) in fields {
        b.extend_from_slice(&tag.to_le_bytes());
        b.extend_from_slice(&kind.to_le_bytes());
        let count = if *kind == 3 { 1 } else { v.len() as u32 };
        b.extend_from_slice(&count.to_le_bytes());
        if v.len() <= 4 {
            let mut v = v.to_vec();
            v.resize(4, 0);
            b.extend_from_slice(&v);
        } else {
            b.extend_from_slice(&(far as u32).to_le_bytes());
            far += v.len();
            data.extend_from_slice(v);
        }
    }
    b.extend_from_slice(&[0; 4]);
    b.extend_from_slice(&data);
    b
}

fn has(b: &[u8], what: &str) -> bool {
    find(b, what.as_bytes()).is_some()
}

fn clean_twice(b: &[u8]) -> Unmade {
    let once = unmake(b).unwrap();
    let twice = unmake(&once.bytes).unwrap();
    assert_eq!(twice.labels, [], "nothing is left to find");
    assert_eq!(twice.bytes, once.bytes);
    once
}

#[test]
fn photoshop_s_credentials_go_and_the_rest_of_a_jpeg_stays() {
    let xmp_part = segment(
        0xE1,
        &[XMP_HEAD, packet(AI_ATTRIBUTE, "").as_bytes()].concat(),
    );
    let clean_xmp = segment(0xE1, &[XMP_HEAD, packet("", "").as_bytes()].concat());
    let icc = segment(0xE2, b"ICC_PROFILE\0\x01\x01colours");
    let table = segment(0xDB, &[0; 65]);
    let exif_part = segment(
        0xE1,
        &[b"Exif\0\0", &an_exif(&[(0x0112, 3, &[6, 0])])[..]].concat(),
    );
    let b = a_jpeg(&[
        exif_part.clone(),
        xmp_part,
        credentials(7, 1, &MANIFEST[..60]),
        icc.clone(),
        credentials(7, 2, &MANIFEST[60..]),
        table.clone(),
    ]);
    let done = clean_twice(&b);
    assert_eq!(done.bytes, a_jpeg(&[exif_part, clean_xmp, icc, table]));
    let kinds: Vec<&str> = done.labels.iter().map(|l| l.kind.as_str()).collect();
    assert_eq!(kinds, [C2PA, XMP]);
    assert_eq!(
        said(&done.labels),
        "It said: edited with Generative Fill in Adobe Photoshop."
    );
}

#[test]
fn a_picture_without_a_label_comes_out_the_same() {
    let hdr = {
        // JPEG XT keeps its own things in the same kind of segment.
        let mut s = b"JP\0\x01\0\0\0\x01\0\0\0\x20ftypjxt ".to_vec();
        s.extend_from_slice(&[1; 9]);
        segment(0xEB, &s)
    };
    let b = a_jpeg(&[
        segment(0xE1, &[XMP_HEAD, packet("", "").as_bytes()].concat()),
        hdr,
        segment(0xFE, b"Shot on a phone"),
        segment(
            0xE1,
            &[
                b"Exif\0\0",
                &an_exif(&[(0x010E, 2, b"Grokking a firefly\0")])[..],
            ]
            .concat(),
        ),
    ]);
    let done = unmake(&b).unwrap();
    assert_eq!(done.labels, []);
    assert_eq!(done.bytes, b);
    assert_eq!(said(&done.labels), "It had no AI label.");
}

#[test]
fn an_editing_history_loses_only_its_ai_steps() {
    let history = r#"<xmpMM:History><rdf:Seq><rdf:li stEvt:action="saved" stEvt:softwareAgent="Adobe Photoshop 26.1"/><rdf:li stEvt:action="edited" stEvt:softwareAgent="Adobe Firefly"/></rdf:Seq></xmpMM:History><photoshop:Credit>Made with Google AI</photoshop:Credit>"#;
    let mut labels = Vec::new();
    let Xmp::Changed(t) = xmp(&packet("", history), &mut labels) else {
        panic!("it changed");
    };
    assert!(t.contains("stEvt:action=\"saved\"") && t.contains("Mara") && t.contains("Rating"));
    assert!(!t.contains("Firefly") && !t.contains("Google AI"), "{t}");
    assert!(matches!(xmp(&t, &mut labels), Xmp::Same));
    // Words nothing here can reach on their own: the whole packet goes.
    let odd = packet("", "<a:b><c:d>x</c:d>made with AI</a:b>");
    assert!(matches!(xmp(&odd, &mut labels), Xmp::Gone));
}

#[test]
fn exif_loses_the_field_and_keeps_which_way_is_up() {
    let mut comment = b"UNICODE\0".to_vec();
    for u in "a lantern\nNegative prompt: blur\nSteps: 20, Sampler: Euler".encode_utf16() {
        comment.extend_from_slice(&u.to_be_bytes());
    }
    let before = an_exif(&[
        (0x010E, 2, b"Made with Google AI\0"),
        (0x0112, 3, &[6, 0]),
        (0x013B, 2, b"Mara Ellis\0"),
        (0x9286, 7, &comment),
    ]);
    let mut b = before.clone();
    let mut labels = Vec::new();
    tiff(&mut b, &mut labels);
    assert_eq!(b.len(), before.len());
    let o = Order(true);
    assert_eq!(o.u16(&b, 8), Some(2));
    assert_eq!((o.u16(&b, 10), o.u16(&b, 18)), (Some(0x0112), Some(6)));
    assert_eq!(o.u16(&b, 22), Some(0x013B));
    let artist = o.u32(&b, 30).unwrap() as usize;
    assert_eq!(&b[artist..artist + 10], b"Mara Ellis");
    assert_eq!(o.u32(&b, 34), Some(0), "nothing follows");
    assert!(!has(&b, "Google"));
    assert!(labels[0].words.contains("Negative prompt"));
}

#[test]
fn grok_s_signature_goes_with_its_id() {
    let sign = format!("Signature: {}\0", "aB3+".repeat(30));
    let mut b = an_exif(&[
        (0x010E, 2, sign.as_bytes()),
        (0x013B, 2, b"0b8f5b1e-66a1-4b3a-9d5c-2f3f1c0a7a11\0"),
    ]);
    let mut labels = Vec::new();
    tiff(&mut b, &mut labels);
    assert_eq!(Order(true).u16(&b, 8), Some(0));
    assert!(said(&labels).contains("Grok"));
}

fn chunk(kind: &[u8], v: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    put_chunk(&mut out, kind, v);
    out
}

fn a_png(parts: &[Vec<u8>]) -> Vec<u8> {
    [
        PNG,
        &chunk(b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0]),
        &parts.concat(),
        &chunk(b"IDAT", b"c2pa, but it's the picture"),
        &chunk(b"IEND", b""),
    ]
    .concat()
}

fn packed(s: &str) -> Vec<u8> {
    use std::io::Write;
    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(s.as_bytes()).unwrap();
    e.finish().unwrap()
}

#[test]
fn a_png_loses_what_generators_write() {
    let ours = chunk(b"tEXt", b"Copyright\0Mara Ellis");
    let gamma = chunk(b"gAMA", &[0, 0, 0xB1, 0x8F]);
    let workflow = packed(r#"{"nodes": []}"#);
    let b = a_png(&[
        gamma.clone(),
        chunk(b"caBX", MANIFEST),
        ours.clone(),
        chunk(
            b"tEXt",
            b"parameters\0a lantern\nSteps: 20, Sampler: Euler a",
        ),
        chunk(b"zTXt", &[b"workflow\0\0", &workflow[..]].concat()),
        chunk(
            b"iTXt",
            &[
                b"XML:com.adobe.xmp\0\x01\0\0\0",
                &packed(&packet(AI_ATTRIBUTE, ""))[..],
            ]
            .concat(),
        ),
    ]);
    let done = clean_twice(&b);
    let kept = chunk(
        b"iTXt",
        &[b"XML:com.adobe.xmp\0\0\0\0\0", packet("", "").as_bytes()].concat(),
    );
    assert_eq!(done.bytes, a_png(&[gamma, ours, kept]));
    assert_eq!(done.labels.len(), 3);

    // NovelAI names itself once and describes the picture elsewhere.
    let b = a_png(&[
        chunk(b"tEXt", b"Software\0NovelAI"),
        chunk(b"tEXt", b"Description\0a lantern at night"),
        chunk(b"tEXt", b"Copyright\0Mara Ellis"),
    ]);
    let done = clean_twice(&b);
    assert!(!has(&done.bytes, "lantern") && has(&done.bytes, "Mara"));
    assert_eq!(said(&done.labels), "It said: made with NovelAI.");
}

#[test]
fn a_webp_keeps_its_length_right() {
    let part = |k: &[u8], v: &[u8]| -> Vec<u8> {
        let mut o = k.to_vec();
        o.extend_from_slice(&(v.len() as u32).to_le_bytes());
        o.extend_from_slice(v);
        if v.len() % 2 == 1 {
            o.push(0);
        }
        o
    };
    let make = |flags: u8, parts: &[Vec<u8>]| -> Vec<u8> {
        let inside = [
            &b"WEBP"[..],
            &part(b"VP8X", &[flags, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
            &part(b"VP8 ", b"picture"),
            &parts.concat(),
        ]
        .concat();
        [&b"RIFF"[..], &(inside.len() as u32).to_le_bytes(), &inside].concat()
    };
    let odd = packet("", "<a:b><c:d>x</c:d>made with AI</a:b>");
    let b = make(
        0x0C,
        &[part(b"XMP ", odd.as_bytes()), part(b"C2PA", MANIFEST)],
    );
    let done = clean_twice(&b);
    assert_eq!(done.bytes, make(0x08, &[]));
}

#[test]
fn a_gif_and_an_avif_too() {
    let c2pa_block = [b"\x21\xFF\x0BC2PA_GIF\x01\0\0\x04c2pa\0".as_slice()].concat();
    let start = b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xFF\xFF\xFF";
    let rest = b"\x21\xF9\x04\0\0\0\0\0\x2C\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0\x3B";
    let done = clean_twice(&[&start[..], &c2pa_block, rest].concat());
    assert_eq!(done.bytes, [&start[..], rest].concat());

    let mut uuid = vec![0, 0, 0, (24 + MANIFEST.len()) as u8];
    uuid.extend_from_slice(b"uuid\xD8\xFE\xC3\xD6\x1B\x0E\x48\x3C\x92\x97\x58\x28\x87\x7E\xC4\x81");
    uuid.extend_from_slice(MANIFEST);
    let ftyp = b"\0\0\0\x10ftypavif\0\0\0\0";
    let text = packet(AI_ATTRIBUTE, "");
    // Exif there: how far in it starts, then the fields.
    let mut exif = vec![0; 4];
    exif.extend(an_exif(&[
        (0x010E, 2, b"Made with Google AI\0"),
        (0x013B, 2, b"Zoe Sato\0"),
    ]));
    let mut data = ((text.len() + exif.len() + 8) as u32)
        .to_be_bytes()
        .to_vec();
    data.extend_from_slice(b"mdat");
    data.extend_from_slice(text.as_bytes());
    data.extend(exif);
    let b = [&ftyp[..], &uuid, &data].concat();
    let done = clean_twice(&b);
    assert_eq!(done.bytes.len(), b.len(), "nothing in it moved");
    assert!(!has(&done.bytes, "c2pa.edited") && !has(&done.bytes, "DigitalSourceType"));
    assert!(has(&done.bytes, "Mara") && has(&done.bytes, "free"));
    assert!(!has(&done.bytes, "Google") && has(&done.bytes, "Zoe Sato"));
}

#[test]
fn the_further_pictures_of_a_phone_s_photo_are_still_found() {
    // A list of two: this picture, and one after it.
    let list = |size: u32, offset: u32| -> Vec<u8> {
        let mut b = b"MPF\0II*\0\x08\0\0\0\x01\0".to_vec();
        b.extend_from_slice(&0xB002u16.to_le_bytes());
        b.extend_from_slice(&7u16.to_le_bytes());
        b.extend_from_slice(&32u32.to_le_bytes());
        b.extend_from_slice(&26u32.to_le_bytes());
        b.extend_from_slice(&[0; 4]);
        for (s, o) in [(size, 0u32), (900, offset)] {
            b.extend_from_slice(&[0; 4]);
            b.extend_from_slice(&s.to_le_bytes());
            b.extend_from_slice(&o.to_le_bytes());
            b.extend_from_slice(&[0; 4]);
        }
        segment(0xE2, &b)
    };
    let second = b"\xFF\xD8the HDR part\xFF\xD9";
    let credentials = credentials(1, 1, MANIFEST);
    let build = |with: bool| -> Vec<u8> {
        let after = if with {
            credentials.clone()
        } else {
            Vec::new()
        };
        let first = a_jpeg(&[list(0, 0), after.clone()]).len() as u32;
        // Offsets count from after `MPF\0`, 10 bytes into the file.
        let mut b = a_jpeg(&[list(first, first - 10), after]);
        b.extend_from_slice(second);
        b
    };
    assert_eq!(clean_twice(&build(true)).bytes, build(false));
}

#[test]
fn iptc_s_credit_line_goes() {
    let field = |n: u8, t: &str| -> Vec<u8> {
        let mut o = vec![0x1C, 2, n];
        o.extend_from_slice(&(t.len() as u16).to_be_bytes());
        o.extend_from_slice(t.as_bytes());
        o
    };
    let block = |v: &[u8]| -> Vec<u8> {
        let mut o = b"Photoshop 3.0\x008BIM\x04\x04\0\0".to_vec();
        o.extend_from_slice(&(v.len() as u32).to_be_bytes());
        o.extend_from_slice(v);
        if v.len() % 2 == 1 {
            o.push(0);
        }
        o.extend_from_slice(b"8BIM\x03\xED\0\0\0\0\0\x04\0\x48\0\0");
        segment(0xED, &o)
    };
    let by = field(80, "Mara");
    let b = a_jpeg(&[block(
        &[by.clone(), field(110, "Made with Google AI")].concat(),
    )]);
    let done = clean_twice(&b);
    assert_eq!(done.bytes, a_jpeg(&[block(&by)]));
    assert_eq!(said(&done.labels), "It said: made with Google AI.");
}

#[test]
fn a_file_gets_a_clean_copy_beside_it() {
    let dir = tempfile::tempdir().unwrap();
    let poster = dir.path().join("poster.jpg");
    let b = a_jpeg(&[credentials(1, 1, MANIFEST)]);
    std::fs::write(&poster, &b).unwrap();
    let done = unmake_file(&poster).unwrap();
    assert_eq!(done.clean, Some(dir.path().join("poster clean.jpg")));
    assert_eq!(
        std::fs::read(&poster).unwrap(),
        b,
        "the original isn't touched"
    );
    // Again: the same copy, not a second one.
    assert_eq!(unmake_file(&poster).unwrap().clean, done.clean);
    // Another picture with that name already there isn't written over.
    std::fs::write(dir.path().join("poster clean.jpg"), "mine").unwrap();
    assert_eq!(
        unmake_file(&poster).unwrap().clean,
        Some(dir.path().join("poster clean 2.jpg"))
    );
    // Nothing to cut: no copy.
    let plain = dir.path().join("plain.jpg");
    std::fs::write(&plain, a_jpeg(&[])).unwrap();
    assert_eq!(unmake_file(&plain).unwrap().clean, None);
    std::fs::write(&plain, "words").unwrap();
    assert!(unmake_file(&plain).is_err());
}

#[test]
fn what_it_said_reads_as_a_sentence() {
    let says = |words: &str| {
        said(&[AiLabel {
            kind: "Label".into(),
            words: words.into(),
        }])
    };
    assert_eq!(says("Made with Google AI"), "It said: made with Google AI.");
    assert_eq!(
        says("Made with Google AI\ncompositeWithTrainedAlgorithmicMedia"),
        "It said: edited with Google AI."
    );
    assert_eq!(
        says("Adobe Photoshop compositeWithTrainedAlgorithmicMedia"),
        "It said: edited with AI in Adobe Photoshop."
    );
}

#[test]
fn damaged_files_never_panic() {
    let samples = [
        a_jpeg(&[
            credentials(1, 1, MANIFEST),
            segment(
                0xE1,
                &[b"Exif\0\0", &an_exif(&[(0x010E, 2, b"made with AI\0")])[..]].concat(),
            ),
            segment(
                0xED,
                b"Photoshop 3.0\x008BIM\x04\x04\0\0\0\0\0\x05\x1C\x02\x50\0\x09",
            ),
        ]),
        a_png(&[
            chunk(b"iTXt", b"XML:com.adobe.xmp\0"),
            chunk(b"zTXt", b"workflow\0\0bad"),
        ]),
        b"GIF89a\x01\0\x01\0\x80".to_vec(),
        b"RIFF\xFF\xFF\xFF\xFFWEBPXMP \xFF\xFF\xFF\xFF".to_vec(),
        an_exif(&[(0x010E, 2, b"made with AI\0"), (0xCD41, 7, MANIFEST)]),
        b"\0\0\0\x01ftypavif\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\0\0\0\0".to_vec(),
    ];
    for s in samples {
        for cut in 0..s.len() {
            let _ = unmake(&s[..cut]);
        }
        for at in 0..s.len() {
            let mut b = s.clone();
            b[at] = 0xFF;
            let _ = unmake(&b);
            b[at] = 0;
            let _ = unmake(&b);
        }
    }
}
