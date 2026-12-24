//! The look's rule: views never use raw sizes or colours. Everything comes from
//! `inline_ui::theme` and the components.

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    #[test]
    fn no_raw_sizes_or_hex_colours_outside_theme_and_components() {
        let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        collect_rs_files(&src_dir, &mut files);

        let mut violations = Vec::new();
        for path in files {
            let rel = path
                .strip_prefix(&src_dir)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if rel == "design_rules.rs" || rel.starts_with("components/") {
                continue;
            }
            let content = fs::read_to_string(&path).expect("read source file");
            for (idx, line) in content.lines().enumerate() {
                let code = strip_line_comment(line);
                if has_call(code, "px(") {
                    violations.push(format!("{rel}:{}: raw `px(` call", idx + 1));
                }
                if has_call(code, "rems(") {
                    violations.push(format!("{rel}:{}: raw `rems(` call", idx + 1));
                }
                if has_call(code, "rgb(") || has_call(code, "rgba(") || has_call(code, "hsla(") {
                    violations.push(format!("{rel}:{}: raw colour constructor", idx + 1));
                }
                if has_hex_colour(code) {
                    violations.push(format!("{rel}:{}: raw hex colour", idx + 1));
                }
            }
        }
        assert!(
            violations.is_empty(),
            "Raw sizes or colours outside theme.rs and components:\n{}",
            violations.join("\n")
        );
    }

    /// `gpui::img` keeps every picture it ever drew until the app closes: a day of use took
    /// more than a gigabyte. `crate::pictures` lets go of them.
    #[test]
    fn pictures_go_through_the_app_that_lets_them_go() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        collect_rs_files(&src, &mut files);
        let mut found = Vec::new();
        for path in &files {
            if path.ends_with("design_rules.rs") || path.ends_with("pictures.rs") {
                continue;
            }
            for (i, line) in fs::read_to_string(path).unwrap().lines().enumerate() {
                let code = strip_line_comment(line);
                if has_call(code, "img(") || code.contains("fetch_asset") {
                    found.push(format!("{}:{}", path.display(), i + 1));
                }
            }
        }
        assert!(
            found.is_empty(),
            "use crate::pictures here:\n{}",
            found.join("\n")
        );
    }

    /// A GIF's place in its frames is kept by the picture's id. The same id on a picture with
    /// fewer frames stops the app, so ids come from `pictures::moving`.
    #[test]
    fn a_picture_gets_its_id_from_pictures() {
        let mut files = Vec::new();
        collect_rs_files(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut files,
        );
        /// Past the brackets that open at `at`.
        fn past(code: &str, at: usize) -> usize {
            let mut deep = 0;
            for (i, c) in code[at..].char_indices() {
                match c {
                    '(' => deep += 1,
                    ')' if deep == 1 => return at + i + 1,
                    ')' => deep -= 1,
                    _ => {}
                }
            }
            code.len()
        }
        let has_own_id = |code: &str| {
            let makes = ["show(", "small(", "sharp(", "whole(", "decoded(", "pasted("];
            makes.iter().any(|m| {
                let call = format!("pictures::{m}");
                code.match_indices(&call).any(|(i, _)| {
                    let mut at = past(code, i + call.len() - 1);
                    while let Some(rest) = code[at..].strip_prefix('.') {
                        if rest.starts_with("id(") {
                            return true;
                        }
                        let Some(open) = rest.find('(') else { break };
                        at = past(code, at + 1 + open);
                    }
                    false
                })
            })
        };
        assert!(has_own_id("x(pictures::show(p(1)).w(a(2)).id(3))"));
        assert!(!has_own_id(
            "div().id(1).child(pictures::show(p).w(2)).id(3)"
        ));
        let mut found = Vec::new();
        for path in files.iter().filter(|p| !p.ends_with("design_rules.rs")) {
            let text = fs::read_to_string(path).unwrap();
            let code: String = text
                .lines()
                .flat_map(|l| strip_line_comment(l).split_whitespace())
                .collect();
            if has_own_id(&code) {
                found.push(path.display().to_string());
            }
        }
        assert!(found.is_empty(), "use pictures::moving in {found:?}");
    }

    /// GPUI's Windows shader divides by a shadow's blur, so one with none is never drawn. That
    /// took the edge and the light off every raised key for three days without a word.
    #[test]
    fn no_shadow_without_blur() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut files = Vec::new();
        for name in ["inline-app", "inline-ui", "inline-setup"] {
            collect_rs_files(&crates.join(name).join("src"), &mut files);
        }
        let mut found = Vec::new();
        for path in files.iter().filter(|p| !p.ends_with("design_rules.rs")) {
            for (i, line) in fs::read_to_string(path).unwrap().lines().enumerate() {
                let code: String = strip_line_comment(line).split_whitespace().collect();
                if code.contains("blur_radius:px(0.") || code.contains("blur_radius:gpui::px(0.") {
                    found.push(format!("{}:{}", path.display(), i + 1));
                }
            }
        }
        assert!(
            found.is_empty(),
            "use theme::crisp() for a sharp line:\n{}",
            found.join("\n")
        );
    }

    fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_rs_files(&path, out);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }

    fn strip_line_comment(line: &str) -> &str {
        match line.find("//") {
            Some(i) => &line[..i],
            None => line,
        }
    }

    fn has_call(code: &str, needle: &str) -> bool {
        let bytes = code.as_bytes();
        let nbytes = needle.as_bytes();
        let mut i = 0;
        while i + nbytes.len() <= bytes.len() {
            if &bytes[i..i + nbytes.len()] == nbytes {
                let prev_ok = i == 0
                    || !(bytes[i - 1].is_ascii_alphanumeric()
                        || bytes[i - 1] == b'_'
                        || bytes[i - 1] == b':');
                if prev_ok {
                    return true;
                }
            }
            i += 1;
        }
        false
    }

    fn has_hex_colour(code: &str) -> bool {
        let bytes = code.as_bytes();
        for i in 0..bytes.len() {
            if i + 8 <= bytes.len()
                && bytes[i] == b'0'
                && (bytes[i + 1] == b'x' || bytes[i + 1] == b'X')
                && bytes[i + 2..i + 8].iter().all(|b| b.is_ascii_hexdigit())
            {
                return true;
            }
            if i + 7 <= bytes.len()
                && bytes[i] == b'#'
                && bytes[i + 1..i + 7].iter().all(|b| b.is_ascii_hexdigit())
            {
                return true;
            }
        }
        false
    }
}
