//! Pass (v3.0.0): CPython `Parser/string_parser.c` inversions.
//!
//! Covers:
//! - Python 2 `ur"..."` / `ru"..."` string prefixes -> `r"..."` (always `SyntaxError` in Python 3)
//! - Diagnostics (`Suggested`):
//!   - Invalid escape sequences in non-raw strings (`"\d"`, `"\s"`, `"\q"`, `"C:\Users"`)
//!   - Truncated `\xXX` or `\uXXXX` hex escapes in non-raw strings

use crate::lexer::{TokenKind, tokenize};
use crate::{Confidence, FixRecord};

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
    let fixed = fix_py2_ur_prefixes(input, records);
    diagnose_string_escapes(&fixed, records);
    fixed
}

/// Converts Python 2 `ur"..."` / `ru"..."` (case-insensitive) into Python 3 `r"..."`.
fn fix_py2_ur_prefixes(src: &str, records: &mut Vec<FixRecord>) -> String {
    let tokens = tokenize(src);
    let mut edits: Vec<(usize, usize, &'static str, usize)> = Vec::new();

    for tok in &tokens {
        if tok.kind != TokenKind::String {
            continue;
        }
        let raw = tok.text(src);
        let bytes = raw.as_bytes();
        if bytes.len() >= 4 && matches!(bytes[2], b'\'' | b'"') {
            let p0 = bytes[0].to_ascii_lowercase();
            let p1 = bytes[1].to_ascii_lowercase();
            if (p0 == b'u' && p1 == b'r') || (p0 == b'r' && p1 == b'u') {
                edits.push((tok.start, tok.start + 2, "r", tok.line));
            }
        }
    }

    if edits.is_empty() {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len());
    let mut cursor = 0usize;
    for (start, end, repl, line) in edits {
        if start < cursor || end > src.len() {
            continue;
        }
        out.push_str(&src[cursor..start]);
        out.push_str(repl);
        cursor = end;
        records.push(FixRecord {
            line,
            rule: "PYFIX_PY2_UR_PREFIX",
            message: "Converted Python 2 'ur'/'ru' string prefix to 'r'".to_string(),
            confidence: Confidence::High,
        });
    }
    out.push_str(&src[cursor..]);
    out
}

fn diagnose_string_escapes(src: &str, records: &mut Vec<FixRecord>) {
    if !src.contains('\\') {
        return;
    }
    let tokens = tokenize(src);
    for tok in &tokens {
        if tok.kind != TokenKind::String {
            continue;
        }
        let raw = tok.text(src);
        let (is_raw, is_bytes, body) = split_string_parts(raw);
        if is_raw || !body.contains('\\') {
            continue;
        }
        check_escapes_in_body(body, is_bytes, tok.line, records);
    }
}

fn split_string_parts(raw: &str) -> (bool, bool, &str) {
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    let mut is_raw = false;
    let mut is_bytes = false;
    while i < bytes.len() && i < 2 && !matches!(bytes[i], b'\'' | b'"') {
        match bytes[i].to_ascii_lowercase() {
            b'r' => is_raw = true,
            b'b' => is_bytes = true,
            _ => {}
        }
        i += 1;
    }
    if i >= bytes.len() {
        return (is_raw, is_bytes, "");
    }
    let q = bytes[i];
    let qlen = if i + 2 < bytes.len() && bytes[i + 1] == q && bytes[i + 2] == q {
        3
    } else {
        1
    };
    let start = i + qlen;
    let end = raw.len().saturating_sub(qlen);
    if end < start {
        (is_raw, is_bytes, "")
    } else {
        (is_raw, is_bytes, &raw[start..end])
    }
}

fn check_escapes_in_body(body: &str, is_bytes: bool, line: usize, records: &mut Vec<FixRecord>) {
    let bytes = body.as_bytes();
    let mut i = 0usize;
    let mut reported_invalid = false;

    while i + 1 < bytes.len() {
        if bytes[i] != b'\\' {
            i += 1;
            continue;
        }
        let next = bytes[i + 1];
        match next {
            b'\\' | b'\'' | b'"' | b'a' | b'b' | b'f' | b'n' | b'r' | b't' | b'v' | b'\n'
            | b'0'..=b'7' => {
                i += 2;
            }
            b'x' => {
                if !has_hex_digits(bytes, i + 2, 2) {
                    records.push(FixRecord {
                        line,
                        rule: "PYFIX_INVALID_HEX_ESCAPE",
                        message: "Truncated '\\xXX' hex escape sequence in string literal"
                            .to_string(),
                        confidence: Confidence::Suggested,
                    });
                    return;
                }
                i += 4;
            }
            b'u' if !is_bytes => {
                if !has_hex_digits(bytes, i + 2, 4) {
                    records.push(FixRecord {
                        line,
                        rule: "PYFIX_INVALID_HEX_ESCAPE",
                        message: "Truncated '\\uXXXX' Unicode escape sequence in string literal"
                            .to_string(),
                        confidence: Confidence::Suggested,
                    });
                    return;
                }
                i += 6;
            }
            b'U' if !is_bytes => {
                if !has_hex_digits(bytes, i + 2, 8) {
                    records.push(FixRecord {
                        line,
                        rule: "PYFIX_INVALID_HEX_ESCAPE",
                        message: "Truncated '\\UXXXXXXXX' Unicode escape sequence in string literal"
                            .to_string(),
                        confidence: Confidence::Suggested,
                    });
                    return;
                }
                i += 10;
            }
            b'N' if !is_bytes && i + 2 < bytes.len() && bytes[i + 2] == b'{' => {
                i += 3;
            }
            _ => {
                if !reported_invalid && next.is_ascii_graphic() {
                    reported_invalid = true;
                    let ch = next as char;
                    records.push(FixRecord {
                        line,
                        rule: "PYFIX_INVALID_ESCAPE_SEQ",
                        message: format!(
                            "Invalid escape sequence '\\{ch}' in non-raw string; use raw string r\"...\" or '\\\\{ch}'"
                        ),
                        confidence: Confidence::Suggested,
                    });
                }
                i += 2;
            }
        }
    }
}

fn has_hex_digits(bytes: &[u8], start: usize, count: usize) -> bool {
    start + count <= bytes.len() && bytes[start..start + count].iter().all(u8::is_ascii_hexdigit)
}
