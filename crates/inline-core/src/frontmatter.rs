//! Markdown files with YAML frontmatter. Unknown keys survive a rewrite because
//! the frontmatter is kept as an ordered mapping, and the body is kept byte for byte.

use yaml_serde::{Mapping, Value};

use crate::{Error, Result};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Doc {
    pub meta: Mapping,
    pub body: String,
}

impl Doc {
    pub fn parse(text: &str) -> Result<Doc> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let Some(rest) = text
            .strip_prefix("---\n")
            .or_else(|| text.strip_prefix("---\r\n"))
        else {
            return Ok(Doc {
                meta: Mapping::new(),
                body: text.to_string(),
            });
        };
        // Find the closing `---` line.
        let mut offset = 0;
        for line in rest.split_inclusive('\n') {
            if line.trim_end_matches(['\r', '\n']) == "---" {
                let yaml = &rest[..offset];
                let body = &rest[offset + line.len()..];
                let meta = if yaml.trim().is_empty() {
                    Mapping::new()
                } else {
                    match yaml_serde::from_str::<Value>(yaml) {
                        Ok(Value::Mapping(m)) => m,
                        Ok(Value::Null) => Mapping::new(),
                        Ok(_) => return Err(Error::Invalid("frontmatter is not a mapping".into())),
                        Err(e) => return Err(Error::Invalid(format!("bad frontmatter: {e}"))),
                    }
                };
                return Ok(Doc {
                    meta,
                    body: body.to_string(),
                });
            }
            offset += line.len();
        }
        Err(Error::Invalid("frontmatter has no closing ---".into()))
    }

    pub fn to_text(&self) -> Result<String> {
        let mut out = String::from("---\n");
        if !self.meta.is_empty() {
            let yaml = yaml_serde::to_string(&self.meta)
                .map_err(|e| Error::Invalid(format!("can't write frontmatter: {e}")))?;
            out.push_str(&yaml);
            if !yaml.ends_with('\n') {
                out.push('\n');
            }
        }
        out.push_str("---\n");
        out.push_str(&self.body);
        Ok(out)
    }

    pub fn get_str(&self, key: &str) -> Option<String> {
        match self.meta.get(key)? {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            Value::Bool(b) => Some(b.to_string()),
            _ => None,
        }
        .filter(|s| !s.trim().is_empty())
    }

    pub fn get_u64(&self, key: &str) -> Option<u64> {
        self.meta.get(key)?.as_u64()
    }

    pub fn get_list(&self, key: &str) -> Vec<String> {
        match self.meta.get(key) {
            Some(Value::Sequence(seq)) => seq
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect(),
            Some(Value::String(s)) if !s.trim().is_empty() => vec![s.clone()],
            _ => Vec::new(),
        }
    }

    /// Sets a key, keeping its position if it already exists.
    pub fn set(&mut self, key: &str, value: impl Into<Value>) {
        self.meta
            .insert(Value::String(key.to_string()), value.into());
    }

    pub fn set_opt(&mut self, key: &str, value: Option<&str>) {
        if let Some(v) = value.map(str::trim).filter(|v| !v.is_empty()) {
            self.set(key, v.to_string());
        }
    }

    pub fn remove(&mut self, key: &str) {
        self.meta.shift_remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_keys_survive_a_rewrite() {
        let text = "---\nid: 01ABC\nlevel: avoid\ncolour_hint: blue\nnested:\n  a: 1\n  b: [x, y]\nstatus: proposed\n---\nNo tall pills.\n\nSecond paragraph stays.\n";
        let mut doc = Doc::parse(text).unwrap();
        doc.remove("status");
        doc.set("why", "Tags read as buttons.");
        let out = doc.to_text().unwrap();
        let again = Doc::parse(&out).unwrap();
        assert_eq!(again.get_str("colour_hint").as_deref(), Some("blue"));
        assert_eq!(
            yaml_serde::to_string(again.meta.get("nested").unwrap()).unwrap(),
            "a: 1\nb:\n- x\n- y\n"
        );
        assert_eq!(again.get_str("status"), None);
        assert_eq!(again.body, "No tall pills.\n\nSecond paragraph stays.\n");
        // Order is kept: known and unknown keys stay where they were.
        let keys: Vec<_> = again
            .meta
            .keys()
            .map(|k| k.as_str().unwrap().to_string())
            .collect();
        assert_eq!(keys, ["id", "level", "colour_hint", "nested", "why"]);
    }

    #[test]
    fn crlf_and_no_frontmatter() {
        let doc = Doc::parse("---\r\ntitle: UI\r\n---\r\nBody\r\n").unwrap();
        assert_eq!(doc.get_str("title").as_deref(), Some("UI"));
        assert_eq!(doc.body, "Body\r\n");
        let plain = Doc::parse("just text").unwrap();
        assert!(plain.meta.is_empty());
        assert_eq!(plain.body, "just text");
    }

    #[test]
    fn unclosed_frontmatter_is_an_error() {
        assert!(Doc::parse("---\ntitle: x\nbody").is_err());
    }
}
