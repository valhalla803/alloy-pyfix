//! Pass (v0.7.0): String prefixes, f-string braces, and numeric literal underscore repairs.
//!
//! Inverts CPython `Parser/tokenizer/tokenizer.c` literal errors:
//! - Space between string prefix and quote (`f "hi {x}"` -> `f"hi {x}"`, `r "\d+"` -> `r"\d+"`)
//! - Invalid numeric underscores (`100_` -> `100`, `1__000` -> `1_000`)
//! - Unclosed `{` inside f-strings (`f"val={x"` -> `f"val={x}"`)
//! - Diagnostics (`Suggested`): invalid `fb`/`bf` string prefix, empty `0x`/`0b`/`0o` literal

use crate::lexer::{TokenKind, tokenize};
use crate::{Confidence, FixRecord};

#[derive(Debug, Clone)]
enum LitEdit {
    Replace(usize, usize, String, usize, &'static str, String),
}

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
    let mut current = fix_spaced_string_prefixes(input, records);
    current = fix_numeric_underscores(&current, records);
    current = fix_fstring_unclosed_braces(&current, records);
    diagnose_literals(&current, records);
    current
}

/// Fixes `f "hello"` / `r "\n"` / `b "bytes"` -> `f"hello"` / `r"\n"` / `b"bytes"`.
fn fix_spaced_string_prefixes(src: &str, records: &mut Vec<FixRecord>) -> String {
    let tokens = tokenize(src);
    let mut edits: Vec<LitEdit> = Vec::new();

    for i in 0..tokens.len().saturating_sub(1) {
        let a = &tokens[i];
        let b = &tokens[i + 1];
        if a.line != b.line || a.kind != TokenKind::Ident || b.kind != TokenKind::String {
            continue;
        }
        let prefix = a.text(src);
        let is_valid_prefix = matches!(
            prefix,
            "f" | "F" | "r" | "R" | "b" | "B" | "u" | "U"
                | "fr" | "rf" | "FR" | "RF" | "fR" | "rF" | "Fr" | "Rf"
                | "br" | "rb" | "BR" | "RB" | "bR" | "rB" | "Br" | "Rb"
        );
        let str_text = b.text(src);
        let starts_with_quote = str_text.starts_with('"') || str_text.starts_with('\'');
        if is_valid_prefix && starts_with_quote && only_spaces(src, a.end, b.start) {
            edits.push(LitEdit::Replace(
                a.start,
                b.start,
                prefix.to_string(),
                a.line,
                "PYFIX_STR_PREFIX_SPACE",
                format!("Removed space between string prefix '{prefix}' and quote"),
            ));
        }
    }

    apply_lit_edits(src, edits, records)
}

fn only_spaces(src: &str, start: usize, end: usize) -> bool {
    end > start && end <= src.len() && src.as_bytes()[start..end].iter().all(|&b| b == b' ')
}

/// Fixes `100_` -> `100` and `1__000` -> `1_000`.
fn fix_numeric_underscores(src: &str, records: &mut Vec<FixRecord>) -> String {
    let tokens = tokenize(src);
    let mut edits: Vec<LitEdit> = Vec::new();

    for tok in &tokens {
        if tok.kind != TokenKind::Number {
            continue;
        }
        let text = tok.text(src);
        if !text.contains('_') {
            continue;
        }
        let mut cleaned = text.to_string();
        while cleaned.contains("__") {
            cleaned = cleaned.replace("__", "_");
        }
        cleaned = cleaned.trim_end_matches('_').to_string();
        if cleaned != text && !cleaned.is_empty() {
            edits.push(LitEdit::Replace(
                tok.start,
                tok.end,
                cleaned.clone(),
                tok.line,
                "PYFIX_NUM_UNDERSCORE",
                format!("Normalized numeric literal underscores to '{cleaned}'"),
            ));
        }
    }

    apply_lit_edits(src, edits, records)
}

/// Closes a single unclosed `{expr` right before the closing quote of an f-string.
fn fix_fstring_unclosed_braces(src: &str, records: &mut Vec<FixRecord>) -> String {
    let tokens = tokenize(src);
    let mut edits: Vec<LitEdit> = Vec::new();

    for tok in &tokens {
        if tok.kind != TokenKind::String {
            continue;
        }
        let text = tok.text(src);
        let Some((quote_start, quote_len)) = fstring_quote_bounds(text) else {
            continue;
        };
        if text.len() < quote_start + quote_len * 2 {
            continue;
        }
        let inner = &text[quote_start + quote_len..text.len() - quote_len];
        let unclosed = count_unclosed_fstring_braces(inner);
        if unclosed > 0 {
            let insert_at = tok.end - quote_len;
            let closers = "}".repeat(unclosed);
            edits.push(LitEdit::Replace(
                insert_at,
                insert_at,
                closers.clone(),
                tok.line,
                "PYFIX_FSTRING_BRACE",
                format!("Closed unclosed f-string brace with '{closers}'"),
            ));
        }
    }

    apply_lit_edits(src, edits, records)
}

fn fstring_quote_bounds(text: &str) -> Option<(usize, usize)> {
    let q_pos = text.find(['"', '\''])?;
    let prefix = &text[..q_pos];
    if !prefix.contains('f') && !prefix.contains('F') {
        return None;
    }
    let bytes = text.as_bytes();
    let q = bytes[q_pos];
    let triple = q_pos + 2 < bytes.len() && bytes[q_pos + 1] == q && bytes[q_pos + 2] == q;
    Some((q_pos, if triple { 3 } else { 1 }))
}

fn count_unclosed_fstring_braces(inner: &str) -> usize {
    let bytes = inner.as_bytes();
    let mut i = 0usize;
    let mut open = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                    i += 2;
                    continue;
                }
                open += 1;
            }
            b'}' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'}' && open == 0 {
                    i += 2;
                    continue;
                }
                open = open.saturating_sub(1);
            }
            _ => {}
        }
        i += 1;
    }
    open
}

fn diagnose_literals(src: &str, records: &mut Vec<FixRecord>) {
    let tokens = tokenize(src);
    for tok in &tokens {
        if tok.kind == TokenKind::Number {
            let t = tok.text(src);
            if matches!(t, "0x" | "0X" | "0b" | "0B" | "0o" | "0O") {
                records.push(FixRecord {
                    line: tok.line,
                    rule: "PYFIX_INCOMPLETE_RADIX",
                    message: format!("Incomplete numeric literal '{t}'"),
                    confidence: Confidence::Suggested,
                });
            }
        }
        if tok.kind == TokenKind::String {
            let t = tok.text(src);
            if let Some(q) = t.find(['"', '\'']) {
                let pfx = &t[..q];
                if pfx.eq_ignore_ascii_case("fb") || pfx.eq_ignore_ascii_case("bf") {
                    records.push(FixRecord {
                        line: tok.line,
                        rule: "PYFIX_INVALID_STR_PREFIX",
                        message: format!("Invalid combined string prefix '{pfx}'"),
                        confidence: Confidence::Suggested,
                    });
                }
            }
        }
    }
}

fn apply_lit_edits(src: &str, mut edits: Vec<LitEdit>, records: &mut Vec<FixRecord>) -> String {
    if edits.is_empty() {
        return src.to_string();
    }
    edits.sort_by_key(|LitEdit::Replace(s, ..)| *s);
    let mut out = String::with_capacity(src.len() + 16);
    let mut cursor = 0usize;
    for LitEdit::Replace(start, end, repl, line, rule, msg) in edits {
        if start < cursor || end > src.len() {
            continue;
        }
        out.push_str(&src[cursor..start]);
        out.push_str(&repl);
        cursor = end;
        records.push(FixRecord {
            line,
            rule,
            message: msg,
            confidence: Confidence::High,
        });
    }
    out.push_str(&src[cursor..]);
    out
}
