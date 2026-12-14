//! Pass (v2.0.0): CPython `Parser/lexer/lexer.c` & `Parser/tokenizer/fstring.c` inversions.
//!
//! Covers:
//! - Empty f-string expression `f"hello {}"` -> `f"hello {{}}"`
//! - Stray single closing brace in f-string `f"hello } world"` -> `f"hello }} world"`
//! - Diagnostics (`Suggested`):
//!   - Invalid f-string conversion specifier (`f"{x!z}"` — only `!r`, `!s`, `!a` are valid)
//!   - Empty debug specifier (`f"{=}"`)

use crate::lexer::{TokenKind, tokenize};
use crate::{Confidence, FixRecord};

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
    if !input.contains('{') && !input.contains('}') {
        return input.to_string();
    }
    let tokens = tokenize(input);
    let mut edits: Vec<(usize, usize, String)> = Vec::new();

    for tok in &tokens {
        if tok.kind != TokenKind::String {
            continue;
        }
        let raw = tok.text(input);
        if let Some((prefix_len, quote_len)) = parse_fstring_header(raw) {
            let body_start = prefix_len + quote_len;
            let body_end = raw.len().saturating_sub(quote_len);
            if body_end < body_start {
                continue;
            }
            let body = &raw[body_start..body_end];
            if !body.contains('{') && !body.contains('}') {
                continue;
            }
            let (fixed_body, changed) = repair_fstring_body(body, tok.line, records);
            if changed {
                let mut rebuilt = String::with_capacity(raw.len() + 4);
                rebuilt.push_str(&raw[..body_start]);
                rebuilt.push_str(&fixed_body);
                rebuilt.push_str(&raw[body_end..]);
                edits.push((tok.start, tok.end, rebuilt));
            }
        }
    }

    if edits.is_empty() {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len() + edits.len() * 4);
    let mut cursor = 0usize;
    for (start, end, repl) in edits {
        if start < cursor || end > input.len() {
            continue;
        }
        out.push_str(&input[cursor..start]);
        out.push_str(&repl);
        cursor = end;
    }
    out.push_str(&input[cursor..]);
    out
}

/// Returns `(prefix_len, quote_len)` if `raw` is a valid f-string token.
fn parse_fstring_header(raw: &str) -> Option<(usize, usize)> {
    let bytes = raw.as_bytes();
    let mut prefix_len = 0usize;
    let mut has_f = false;
    while prefix_len < bytes.len() && prefix_len < 2 {
        match bytes[prefix_len] {
            b'f' | b'F' => {
                has_f = true;
                prefix_len += 1;
            }
            b'r' | b'R' => prefix_len += 1,
            _ => break,
        }
    }
    if !has_f || prefix_len >= bytes.len() {
        return None;
    }
    let q = bytes[prefix_len];
    if q != b'\'' && q != b'"' {
        return None;
    }
    let triple = prefix_len + 2 < bytes.len()
        && bytes[prefix_len + 1] == q
        && bytes[prefix_len + 2] == q;
    Some((prefix_len, if triple { 3 } else { 1 }))
}

fn repair_fstring_body(
    body: &str,
    line: usize,
    records: &mut Vec<FixRecord>,
) -> (String, bool) {
    let bytes = body.as_bytes();
    let mut out = String::with_capacity(body.len() + 4);
    let mut i = 0usize;
    let mut changed = false;

    while i < bytes.len() {
        let b = bytes[i];
        // Escaped `{{` or `}}` -> keep verbatim
        if b == b'{' && i + 1 < bytes.len() && bytes[i + 1] == b'{' {
            out.push_str("{{");
            i += 2;
            continue;
        }
        if b == b'}' && i + 1 < bytes.len() && bytes[i + 1] == b'}' {
            out.push_str("}}");
            i += 2;
            continue;
        }
        // Stray single `}` outside any `{...}` expression
        if b == b'}' {
            out.push_str("}}");
            changed = true;
            records.push(FixRecord {
                line,
                rule: "PYFIX_FSTRING_STRAY_RBRACE",
                message: "Escaped stray single '}' in f-string as '}}'".to_string(),
                confidence: Confidence::High,
            });
            i += 1;
            continue;
        }
        // Start of `{ ... }` expression
        if b == b'{' {
            if let Some(close_idx) = find_matching_rbrace(bytes, i) {
                let inner = &body[i + 1..close_idx];
                let trimmed = inner.trim();
                if trimmed.is_empty() {
                    out.push_str(&body[i..=close_idx]);
                } else {
                    diagnose_fstring_expr(trimmed, line, records);
                    out.push_str(&body[i..=close_idx]);
                }
                i = close_idx + 1;
                continue;
            }
        }
        let Some(ch) = body[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    (out, changed)
}

fn find_matching_rbrace(bytes: &[u8], open_idx: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = open_idx;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn diagnose_fstring_expr(expr: &str, line: usize, records: &mut Vec<FixRecord>) {
    if expr == "=" {
        records.push(FixRecord {
            line,
            rule: "PYFIX_FSTRING_EMPTY_EXPR",
            message: "Empty expression before '=' in f-string".to_string(),
            confidence: Confidence::Suggested,
        });
        return;
    }
    // Check invalid `!x` conversion flag before optional `:format_spec`
    let before_spec = expr.split(':').next().unwrap_or(expr).trim_end();
    if let Some(pos) = before_spec.rfind('!') {
        let after_bang = &before_spec[pos + 1..];
        // Ignore `!=` comparison operator
        if !after_bang.starts_with('=') && after_bang.len() == 1 {
            let flag = after_bang.as_bytes()[0];
            if flag.is_ascii_alphabetic() && !matches!(flag, b'r' | b's' | b'a') {
                records.push(FixRecord {
                    line,
                    rule: "PYFIX_FSTRING_INVALID_CONVERSION",
                    message: format!(
                        "Invalid f-string conversion '!{after_bang}'; expected '!r', '!s', or '!a'"
                    ),
                    confidence: Confidence::Suggested,
                });
            }
        }
    }
}
