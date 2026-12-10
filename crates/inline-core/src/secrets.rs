//! The secret check run on every write. A match is refused, and the error names
//! the kind of secret, never the value.

use std::sync::LazyLock;

use regex::Regex;

struct Pattern {
    kind: &'static str,
    re: Regex,
    /// When set, the first capture group must hold both letters and digits.
    mixed_value: bool,
}

static PATTERNS: LazyLock<Vec<Pattern>> = LazyLock::new(|| {
    let p = |kind, re: &str, mixed_value| Pattern {
        kind,
        re: Regex::new(re).unwrap_or_else(|e| panic!("bad secret pattern {re}: {e}")),
        mixed_value,
    };
    vec![
        p("a private key", r"-----BEGIN [A-Z ]*PRIVATE KEY", false),
        p("an AWS key", r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b", false),
        p(
            "an AWS secret key",
            r#"(?i)aws.{0,24}secret.{0,24}[:=]\s*['"]?[A-Za-z0-9/+=]{40}"#,
            false,
        ),
        p(
            "an Anthropic API key",
            r"\bsk-ant-[A-Za-z0-9_\-]{20,}",
            false,
        ),
        p(
            "an OpenAI API key",
            r"\bsk-(?:proj-|svcacct-|admin-)?[A-Za-z0-9_\-]{32,}",
            false,
        ),
        p(
            "a GitHub token",
            r"\b(?:gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{40,})",
            false,
        ),
        p("a Slack token", r"\bxox[abposr]-[A-Za-z0-9-]{10,}", false),
        p("a Google API key", r"\bAIza[0-9A-Za-z_\-]{35}", false),
        p(
            "a Stripe key",
            r"\b[sr]k_(?:live|test)_[0-9A-Za-z]{16,}",
            false,
        ),
        p(
            "a JSON web token",
            r"\beyJ[A-Za-z0-9_\-]{10,}\.eyJ[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}",
            false,
        ),
        p(
            "a connection string with a password",
            r"\b[a-z][a-z0-9+.\-]*://[^\s:/@]+:[^\s@/]{3,}@",
            false,
        ),
        p(
            "a password or token",
            r#"(?i)\b(?:password|passwd|pwd|secret|token|api[_\-]?key|access[_\-]?key|client[_\-]?secret)\b["']?\s*[:=]\s*["']?([^\s"']{16,})"#,
            true,
        ),
    ]
});

/// Returns the kind of the first secret found in `text`, if any.
pub fn find(text: &str) -> Option<&'static str> {
    for p in PATTERNS.iter() {
        if p.mixed_value {
            for caps in p.re.captures_iter(text) {
                let v = caps.get(1).map(|m| m.as_str()).unwrap_or("");
                let letters = v.chars().any(|c| c.is_ascii_alphabetic());
                let digits = v.chars().any(|c| c.is_ascii_digit());
                if letters && digits {
                    return Some(p.kind);
                }
            }
        } else if p.re.is_match(text) {
            return Some(p.kind);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fake keys built from a seeded generator at test time, so no real key and
    /// no key-shaped literal is ever in the source.
    struct Fake(u64);
    impl Fake {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn chars(&mut self, alphabet: &str, n: usize) -> String {
            let a: Vec<char> = alphabet.chars().collect();
            (0..n)
                .map(|_| a[(self.next() % a.len() as u64) as usize])
                .collect()
        }
    }
    const UPPER_DIGITS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    const ALNUM: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

    #[test]
    fn finds_generated_fake_keys() {
        let mut f = Fake(0x5eed_1234_abcd_0001);
        let cases = [
            (
                format!("key {}{}", "AKIA", f.chars(UPPER_DIGITS, 16)),
                "an AWS key",
            ),
            (
                format!("use {}{} here", "sk-ant-api03-", f.chars(ALNUM, 40)),
                "an Anthropic API key",
            ),
            (
                format!("{}{}", "sk-proj-", f.chars(ALNUM, 48)),
                "an OpenAI API key",
            ),
            (
                format!("token {}{}", "ghp_", f.chars(ALNUM, 36)),
                "a GitHub token",
            ),
            (
                format!("{}{}", "xoxb-", f.chars(ALNUM, 24)),
                "a Slack token",
            ),
            (
                format!("{}{}", "AIza", f.chars(ALNUM, 35)),
                "a Google API key",
            ),
            (
                format!("{}{}", "sk_live_", f.chars(ALNUM, 24)),
                "a Stripe key",
            ),
            (
                format!("-----BEGIN {}PRIVATE KEY-----", "OPENSSH "),
                "a private key",
            ),
            (
                format!(
                    "eyJ{}.eyJ{}.{}",
                    f.chars(ALNUM, 20),
                    f.chars(ALNUM, 30),
                    f.chars(ALNUM, 30)
                ),
                "a JSON web token",
            ),
            (
                format!("postgres://admin:{}@db.local/app", f.chars(ALNUM, 12)),
                "a connection string with a password",
            ),
            (
                format!("API_KEY={}9", f.chars(ALNUM, 20)),
                "a password or token",
            ),
        ];
        for (text, kind) in &cases {
            assert_eq!(find(text), Some(*kind), "{text}");
        }
    }

    #[test]
    fn ordinary_guidance_passes() {
        for text in [
            "Never commit secrets or .env files.",
            "Use design tokens; no raw px or hex values in views.",
            "Rojo serves on port 34872 in this setup.",
            "Control height comes from the text size; no tall pills with small text inside.",
            "Ask first: anything that spends money, deletes data, or sends or publishes something.",
            "token: see the theme file",
            "Use the accent token: primary600 for links.",
            "https://claude.ai/artifact/XoPxVBW39Do1jXgpzg8Y3D",
            "id: 01JF2C4DX9M3T8ZKQ0W6R2Y9VB",
        ] {
            assert_eq!(find(text), None, "{text}");
        }
    }

    #[test]
    fn error_names_kind_not_value() {
        let mut f = Fake(7);
        let key = format!("{}{}", "AKIA", f.chars(UPPER_DIGITS, 16));
        let kind = find(&key).unwrap();
        let msg = crate::Error::Secret(kind).to_string();
        assert!(msg.contains("AWS key"));
        assert!(!msg.contains(&key));
    }
}
