//! Interface language. Chinese is the default and English is complete: every string is written with both at the
//! place it is used, so a missing translation cannot exist.

use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Chinese,
    English,
}

pub fn set_language(language: Language) {
    ENGLISH.store(language == Language::English, Ordering::Relaxed);
}

pub fn language() -> Language {
    if ENGLISH.load(Ordering::Relaxed) {
        Language::English
    } else {
        Language::Chinese
    }
}

/// The string for the current language.
pub fn t(zh: &'static str, en: &'static str) -> &'static str {
    match language() {
        Language::Chinese => zh,
        Language::English => en,
    }
}

/// A number with thousands separators ("13,782").
pub fn count(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::count;
    use std::fs;
    use std::path::{Path, PathBuf};

    fn is_cjk_or_fullwidth(c: char) -> bool {
        matches!(
            c,
            '\u{3000}'..='\u{303f}' // CJK symbols and punctuation (「」、《》。)
            | '\u{3400}'..='\u{4dbf}' // CJK Extension A
            | '\u{4e00}'..='\u{9fff}' // CJK Unified Ideographs
            | '\u{f900}'..='\u{faff}' // CJK Compatibility Ideographs
            | '\u{ff01}'..='\u{ff1f}' // Fullwidth punctuation (，；：（）)
        )
    }

    fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
        let mut entries: Vec<_> = fs::read_dir(dir)
            .expect("read src dir")
            .map(|e| e.expect("dir entry").path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                collect_rs_files(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                out.push(path);
            }
        }
    }

    /// Strip the `#[cfg(test)]` tail and line comments while preserving UTF-8 string literals intact.
    /// Scope: scans production code before the first `#[cfg(test)]` for `t(zh, en)` pairs and
    /// `Language::English` match arms; it does not cover raw hardcoded strings that bypass `i18n`.
    fn production_source(raw: &str) -> String {
        let body = raw.split("#[cfg(test)]").next().unwrap_or(raw);
        let bytes = body.as_bytes();
        let mut out = String::with_capacity(body.len());
        let mut i = 0;
        let mut in_string = false;
        while i < bytes.len() {
            let b = bytes[i];
            if in_string {
                if b == b'\\' && i + 1 < bytes.len() {
                    out.push('\\');
                    i += 1;
                    let escaped = body[i..].chars().next().unwrap();
                    out.push(escaped);
                    i += escaped.len_utf8();
                    continue;
                }
                if b == b'"' {
                    in_string = false;
                }
                let ch = body[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            } else {
                if b == b'"' {
                    in_string = true;
                }
                let ch = body[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
        }
        out
    }

    fn parse_string_literal(s: &str) -> Option<(String, &str)> {
        let rest = s.strip_prefix('"')?;
        let mut val = String::new();
        let mut chars = rest.char_indices();
        while let Some((idx, ch)) = chars.next() {
            if ch == '\\' {
                let (_, escaped) = chars.next()?;
                val.push(match escaped {
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    other => other,
                });
            } else if ch == '"' {
                return Some((val, &rest[idx + 1..]));
            } else {
                val.push(ch);
            }
        }
        None
    }

    fn is_ident_byte(b: u8) -> bool {
        b.is_ascii_alphanumeric() || b == b'_'
    }

    /// Extract all literal `t("zh", "en")` pairs from preprocessed Rust source.
    fn extract_t_calls(src: &str) -> Vec<(String, String)> {
        let mut pairs = Vec::new();
        let bytes = src.as_bytes();
        let mut i = 0;
        let mut in_string = false;
        while i < bytes.len() {
            let b = bytes[i];
            if in_string {
                if b == b'\\' {
                    i += 2;
                    continue;
                }
                if b == b'"' {
                    in_string = false;
                }
                i += 1;
                continue;
            }
            if b == b'"' {
                in_string = true;
                i += 1;
                continue;
            }
            if b == b't'
                && (i == 0 || !is_ident_byte(bytes[i - 1]))
                && i + 1 < bytes.len()
                && !is_ident_byte(bytes[i + 1])
            {
                let after_t = src[i + 1..].trim_start();
                if let Some(after_paren) = after_t.strip_prefix('(')
                    && let Some((zh, rest)) = parse_string_literal(after_paren.trim_start())
                    && let Some(after_comma) = rest.trim_start().strip_prefix(',')
                    && let Some((en, rest)) = parse_string_literal(after_comma.trim_start())
                {
                    let tail = rest.trim_start().trim_start_matches(',').trim_start();
                    if tail.starts_with(')') {
                        pairs.push((zh, en));
                        let consumed = src.len() - tail.len();
                        i = consumed + 1;
                        continue;
                    }
                }
            }
            i += 1;
        }
        pairs
    }

    /// Extract string literals from `Language::English ... => <arm>` match arms.
    fn extract_english_arm_strings(src: &str) -> (usize, Vec<String>) {
        let mut arms = 0;
        let mut literals = Vec::new();
        let mut cursor = src;
        while let Some(pos) = cursor.find("Language::English") {
            let after_pat = &cursor[pos + "Language::English".len()..];
            let Some(arrow) = after_pat.find("=>") else {
                break;
            };
            // Skip `Language::English` comparisons outside match arms (e.g. `== Language::English`).
            let between = &after_pat[..arrow];
            if between.contains(';') || between.contains('{') || between.contains('}') {
                cursor = after_pat;
                continue;
            }
            arms += 1;
            let body = after_pat[arrow + 2..].trim_start();
            let mut depth_brace = 0usize;
            let mut depth_paren = 0usize;
            let mut depth_bracket = 0usize;
            let mut j = 0;
            let b = body.as_bytes();
            while j < b.len() {
                if b[j] == b'"'
                    && let Some((lit, rest)) = parse_string_literal(&body[j..])
                {
                    literals.push(lit);
                    j = body.len() - rest.len();
                    continue;
                }
                match b[j] {
                    b'{' => depth_brace += 1,
                    b'}' => {
                        if depth_brace == 0 {
                            break;
                        }
                        depth_brace -= 1;
                        if depth_brace == 0 && depth_paren == 0 && depth_bracket == 0 {
                            j += 1;
                            break;
                        }
                    }
                    b'(' => depth_paren += 1,
                    b')' => depth_paren = depth_paren.saturating_sub(1),
                    b'[' => depth_bracket += 1,
                    b']' => depth_bracket = depth_bracket.saturating_sub(1),
                    b',' if depth_brace == 0 && depth_paren == 0 && depth_bracket == 0 => {
                        j += 1;
                        break;
                    }
                    _ => {}
                }
                j += 1;
            }
            cursor = &body[j..];
        }
        (arms, literals)
    }

    fn scan_source(rel: &str, raw: &str) -> (usize, usize, Vec<String>) {
        let src = production_source(raw);
        let mut violations = Vec::new();
        let t_calls = extract_t_calls(&src);
        let t_count = t_calls.len();

        for (zh, en) in t_calls {
            if zh.trim().is_empty() {
                violations.push(format!("{rel}: empty Chinese text for English {en:?}"));
            }
            if en.trim().is_empty() {
                violations.push(format!("{rel}: empty English text for Chinese {zh:?}"));
            }
            if en.chars().any(is_cjk_or_fullwidth) {
                violations.push(format!("{rel}: CJK/fullwidth leaked in t() English {en:?}"));
            }
        }

        let (arms, literals) = extract_english_arm_strings(&src);
        for lit in literals {
            if lit.chars().any(is_cjk_or_fullwidth) {
                violations.push(format!(
                    "{rel}: CJK/fullwidth leaked in Language::English arm {lit:?}"
                ));
            }
        }

        (t_count, arms, violations)
    }

    #[test]
    fn scanner_catches_injected_chinese_leaks() {
        let sample = r#"
            fn demo(lang: Language) -> &'static str {
                let _ok = t("中文", "Clean English");
                let _leak_t = t("中文", "English残留");
                let _leak_punct = t("中文", "hello，world");
                let _leak_empty = t("中文", "   ");
                match lang {
                    Language::Chinese => "正常中文",
                    Language::English => "English残留",
                }
            }
        "#;
        let (t_count, arms, violations) = scan_source("probe.rs", sample);
        assert_eq!(t_count, 4);
        assert_eq!(arms, 1);
        assert_eq!(
            violations.len(),
            4,
            "expected all 4 injected issues to be caught, got: {violations:?}"
        );
        assert!(
            violations
                .iter()
                .any(|v| v.contains("t() English \"English残留\""))
        );
        assert!(
            violations
                .iter()
                .any(|v| v.contains("Language::English arm \"English残留\""))
        );
        assert!(violations.iter().any(|v| v.contains("hello，world")));
        assert!(violations.iter().any(|v| v.contains("empty English text")));
    }

    #[test]
    fn english_translations_have_no_chinese_leaks() {
        let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        collect_rs_files(&src_dir, &mut files);

        let mut total_t = 0usize;
        let mut total_arms = 0usize;
        let mut violations = Vec::new();

        for path in &files {
            let raw = fs::read_to_string(path).expect("read source file");
            let rel = path
                .strip_prefix(&src_dir)
                .unwrap_or(path)
                .display()
                .to_string();
            let (t_count, arms, file_violations) = scan_source(&rel, &raw);
            total_t += t_count;
            total_arms += arms;
            violations.extend(file_violations);
        }

        assert!(
            total_t >= 500,
            "expected >= 500 t(zh, en) calls, parsed only {total_t}"
        );
        assert!(
            total_arms >= 50,
            "expected >= 50 Language::English match arms, parsed only {total_arms}"
        );
        assert!(
            violations.is_empty(),
            "English translation leaks found:\n{}",
            violations.join("\n")
        );
    }

    #[test]
    fn count_formats_thousands_separators() {
        assert_eq!(count(0), "0");
        assert_eq!(count(999), "999");
        assert_eq!(count(1_000), "1,000");
        assert_eq!(count(12_480), "12,480");
        assert_eq!(count(1_234_567), "1,234,567");
    }
}
