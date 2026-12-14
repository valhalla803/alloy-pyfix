//! Pass (v1.1.0): CPython `Parser/tokenizer/tokenizer.c` inversions.
//!
//! Covers:
//! - Invisible Unicode junk (`U+200B` ZWSP, `U+FEFF` BOM) and NBSP (`U+00A0`) outside strings/comments
//! - Arabic/fullwidth punctuation outside strings/comments (`U+060C`/`U+FF0C` -> `,`, `U+061B`/`U+FF1B` -> `;`, `U+FF1A` -> `:`, `U+FF08`/`U+FF09` -> `()`, `U+FF1D` -> `=`)
//! - Trailing whitespace after line-continuation `\` outside strings/comments
//! - Python 2 backtick repr (`` `x` `` -> `repr(x)`) outside strings/comments
//! - Diagnostics (`Suggested`): invalid binary/octal/hex digits (`0b102`, `0o89`, `0x1G`), incomplete scientific exponent (`1e+`)

use crate::lexer::{TokenKind, scan_string, tokenize};
use crate::{Confidence, FixRecord};

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
    let mut current = fix_unicode_punctuation_and_invisible(input, records);
    current = fix_trailing_backslash_spaces(&current, records);
    current = fix_py2_backticks(&current, records);
    diagnose_tokenizer_numbers(&current, records);
    current
}

fn fix_unicode_punctuation_and_invisible(src: &str, records: &mut Vec<FixRecord>) -> String {
    let has_suspect = src.chars().any(|c| {
        matches!(
            c,
            '\u{200B}' | '\u{FEFF}' | '\u{00A0}' | '\u{060C}' | '\u{061B}' | '\u{FF1A}'
                | '\u{FF0C}' | '\u{FF1B}' | '\u{FF08}' | '\u{FF09}' | '\u{FF1D}'
        )
    });
    if !has_suspect {
        return src.to_string();
    }

    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0usize;
    let mut line = 1usize;
    let mut fixed_lines = Vec::new();

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'#' {
            let start = i;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            out.push_str(&src[start..i]);
            continue;
        }
        if b == b'\'' || b == b'"' {
            let (end, closed, nls) = scan_string(bytes, i);
            if closed {
                out.push_str(&src[i..end]);
                line += nls;
                i = end;
                continue;
            }
        }
        let Some(ch) = src[i..].chars().next() else {
            break;
        };
        i += ch.len_utf8();
        match ch {
            '\n' => {
                line += 1;
                out.push('\n');
            }
            '\u{200B}' | '\u{FEFF}' => {
                record_line(&mut fixed_lines, line);
            }
            '\u{00A0}' => {
                out.push(' ');
                record_line(&mut fixed_lines, line);
            }
            '\u{060C}' | '\u{FF0C}' => {
                out.push(',');
                record_line(&mut fixed_lines, line);
            }
            '\u{061B}' | '\u{FF1B}' => {
                out.push(';');
                record_line(&mut fixed_lines, line);
            }
            '\u{FF1A}' => {
                out.push(':');
                record_line(&mut fixed_lines, line);
            }
            '\u{FF08}' => {
                out.push('(');
                record_line(&mut fixed_lines, line);
            }
            '\u{FF09}' => {
                out.push(')');
                record_line(&mut fixed_lines, line);
            }
            '\u{FF1D}' => {
                out.push('=');
                record_line(&mut fixed_lines, line);
            }
            _ => out.push(ch),
        }
    }

    for ln in fixed_lines {
        records.push(FixRecord {
            line: ln,
            rule: "PYFIX_UNICODE_PUNCT",
            message: "Normalized non-ASCII punctuation or invisible character".to_string(),
            confidence: Confidence::High,
        });
    }
    out
}

fn record_line(lines: &mut Vec<usize>, line: usize) {
    if lines.last() != Some(&line) {
        lines.push(line);
    }
}

/// Removes trailing spaces/tabs after a line-continuation `\` outside strings and comments.
fn fix_trailing_backslash_spaces(src: &str, records: &mut Vec<FixRecord>) -> String {
    if !src.contains('\\') {
        return src.to_string();
    }
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0usize;
    let mut line = 1usize;

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'#' {
            let start = i;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            out.push_str(&src[start..i]);
            continue;
        }
        if b == b'\'' || b == b'"' {
            let (end, closed, nls) = scan_string(bytes, i);
            if closed {
                out.push_str(&src[i..end]);
                line += nls;
                i = end;
                continue;
            }
        }
        if b == b'\\' {
            let mut j = i + 1;
            while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
                j += 1;
            }
            if j > i + 1 && (j == bytes.len() || bytes[j] == b'\n') {
                out.push('\\');
                records.push(FixRecord {
                    line,
                    rule: "PYFIX_TRAILING_BACKSLASH_SPACE",
                    message: "Removed trailing whitespace after line continuation '\\'".to_string(),
                    confidence: Confidence::High,
                });
                i = j;
                continue;
            }
        }
        let Some(ch) = src[i..].chars().next() else {
            break;
        };
        if ch == '\n' {
            line += 1;
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Converts Python 2 backtick repr `` `expr` `` to `repr(expr)` outside strings/comments.
fn fix_py2_backticks(src: &str, records: &mut Vec<FixRecord>) -> String {
    if !src.contains('`') {
        return src.to_string();
    }
    let tokens = tokenize(src);
    let mut edits: Vec<(usize, usize, String, usize)> = Vec::new();
    let mut i = 0usize;

    while i < tokens.len() {
        if tokens[i].kind == TokenKind::Other && tokens[i].text(src) == "`" {
            let line = tokens[i].line;
            let mut j = i + 1;
            while j < tokens.len() && tokens[j].line == line {
                if tokens[j].kind == TokenKind::Other && tokens[j].text(src) == "`" {
                    let inner = src[tokens[i].end..tokens[j].start].trim();
                    if !inner.is_empty() {
                        edits.push((tokens[i].start, tokens[j].end, format!("repr({inner})"), line));
                    }
                    i = j;
                    break;
                }
                j += 1;
            }
        }
        i += 1;
    }

    if edits.is_empty() {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len() + edits.len() * 6);
    let mut cursor = 0usize;
    for (start, end, repl, line) in edits {
        if start < cursor || end > src.len() {
            continue;
        }
        out.push_str(&src[cursor..start]);
        out.push_str(&repl);
        cursor = end;
        records.push(FixRecord {
            line,
            rule: "PYFIX_PY2_BACKTICK",
            message: "Replaced Python 2 backticks with repr(...)".to_string(),
            confidence: Confidence::High,
        });
    }
    out.push_str(&src[cursor..]);
    out
}

fn diagnose_tokenizer_numbers(src: &str, records: &mut Vec<FixRecord>) {
    let tokens = tokenize(src);
    for (idx, tok) in tokens.iter().enumerate() {
        if tok.kind != TokenKind::Number {
            continue;
        }
        let t = tok.text(src);
        let lower = t.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("0b") {
            if !rest.is_empty() && !rest.bytes().all(|b| matches!(b, b'0' | b'1' | b'_')) {
                records.push(FixRecord {
                    line: tok.line,
                    rule: "PYFIX_INVALID_RADIX_DIGIT",
                    message: format!("Invalid digit in binary literal '{t}'"),
                    confidence: Confidence::Suggested,
                });
            }
        } else if let Some(rest) = lower.strip_prefix("0o") {
            if !rest.is_empty() && !rest.bytes().all(|b| matches!(b, b'0'..=b'7' | b'_')) {
                records.push(FixRecord {
                    line: tok.line,
                    rule: "PYFIX_INVALID_RADIX_DIGIT",
                    message: format!("Invalid digit in octal literal '{t}'"),
                    confidence: Confidence::Suggested,
                });
            }
        } else if let Some(rest) = lower.strip_prefix("0x") {
            if !rest.is_empty() && !rest.bytes().all(|b| b.is_ascii_hexdigit() || b == b'_') {
                records.push(FixRecord {
                    line: tok.line,
                    rule: "PYFIX_INVALID_RADIX_DIGIT",
                    message: format!("Invalid digit in hexadecimal literal '{t}'"),
                    confidence: Confidence::Suggested,
                });
            }
        } else if lower.ends_with('e') {
            let followed_by_digits = tokens
                .get(idx + 1)
                .is_some_and(|n| n.kind == TokenKind::Op && matches!(n.text(src), "+" | "-"))
                && tokens.get(idx + 2).is_some_and(|n| n.kind == TokenKind::Number);
            if !followed_by_digits {
                records.push(FixRecord {
                    line: tok.line,
                    rule: "PYFIX_INCOMPLETE_EXPONENT",
                    message: format!("Incomplete scientific notation literal '{t}'"),
                    confidence: Confidence::Suggested,
                });
            }
        }
    }
}
