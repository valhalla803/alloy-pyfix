//! Pass 1: Lexical repairs inverting CPython `Parser/tokenizer/tokenizer.c` errors.
//!
//! - Unicode curly quotes (`“”`, `‘’`) outside valid ASCII strings/comments -> ASCII quotes
//! - Leading tab indentation -> 4 spaces (`TabError`)
//! - Unterminated single/double/triple-quoted strings (`SyntaxError: unterminated string literal`)
//! - C/JS logical operators `&&` -> `and`, `||` -> `or` (CPython gh-146495)
//! - Leading zeros in decimal integer literals (`0123` -> `123`)

use crate::lexer::{TokenKind, scan_string, tokenize};
use crate::{Confidence, FixOptions, FixRecord};

pub fn run(input: &str, opts: FixOptions, records: &mut Vec<FixRecord>) -> String {
    let mut current = fix_curly_quotes(input, records);

    if opts.fix_tabs {
        current = fix_leading_tabs(&current, records);
    }
    if opts.fix_unterminated_strings {
        current = fix_unterminated_strings(&current, records);
    }
    if opts.fix_c_logic_ops {
        current = fix_c_logical_operators(&current, records);
    }
    current = fix_leading_zero_ints(&current, records);

    current
}

/// Replaces Unicode curly quotes ONLY outside already-valid ASCII strings and `# comments`.
fn fix_curly_quotes(src: &str, records: &mut Vec<FixRecord>) -> String {
    if !src.contains('\u{201C}')
        && !src.contains('\u{201D}')
        && !src.contains('\u{2018}')
        && !src.contains('\u{2019}')
    {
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
            '\u{201C}' | '\u{201D}' => {
                out.push('"');
                if fixed_lines.last() != Some(&line) {
                    fixed_lines.push(line);
                }
            }
            '\u{2018}' | '\u{2019}' => {
                out.push('\'');
                if fixed_lines.last() != Some(&line) {
                    fixed_lines.push(line);
                }
            }
            _ => out.push(ch),
        }
    }

    for ln in fixed_lines {
        records.push(FixRecord {
            line: ln,
            rule: "PYFIX_CURLY_QUOTES",
            message: "Replaced Unicode curly quotes with ASCII quotes".to_string(),
            confidence: Confidence::High,
        });
    }
    out
}

fn fix_leading_tabs(src: &str, records: &mut Vec<FixRecord>) -> String {
    let mut out = String::with_capacity(src.len());
    let mut tab_lines = Vec::new();
    let had_trailing_nl = src.ends_with('\n');

    for (idx, line) in src.split('\n').enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let lead_len = line
            .bytes()
            .take_while(|&b| b == b' ' || b == b'\t')
            .count();
        let lead = &line[..lead_len];
        if lead.contains('\t') {
            tab_lines.push(idx + 1);
            for b in lead.bytes() {
                if b == b'\t' {
                    out.push_str("    ");
                } else {
                    out.push(' ');
                }
            }
            out.push_str(&line[lead_len..]);
        } else {
            out.push_str(line);
        }
    }

    if !had_trailing_nl && out.ends_with('\n') && !src.ends_with('\n') {
        out.pop();
    }
    for ln in tab_lines {
        records.push(FixRecord {
            line: ln,
            rule: "PYFIX_TAB_INDENT",
            message: "Replaced tab indentation with spaces".to_string(),
            confidence: Confidence::High,
        });
    }
    out
}

fn fix_unterminated_strings(src: &str, records: &mut Vec<FixRecord>) -> String {
    let tokens = tokenize(src);
    let mut insertions: Vec<(usize, &'static str, usize)> = Vec::new();

    for tok in &tokens {
        if tok.kind == TokenKind::UnterminatedString {
            let text = tok.text(src);
            if let Some(closing) = infer_closing_quote(text) {
                insertions.push((tok.end, closing, tok.line));
            }
        }
    }

    if insertions.is_empty() {
        return src.to_string();
    }

    let mut out = String::with_capacity(src.len() + insertions.len() * 3);
    let mut cursor = 0usize;
    for (pos, closing, line) in insertions {
        if pos >= cursor && pos <= src.len() {
            out.push_str(&src[cursor..pos]);
            out.push_str(closing);
            cursor = pos;
            records.push(FixRecord {
                line,
                rule: "PYFIX_UNTERMINATED_STRING",
                message: format!("Closed unterminated string with {closing}"),
                confidence: Confidence::High,
            });
        }
    }
    out.push_str(&src[cursor..]);
    out
}

fn infer_closing_quote(raw: &str) -> Option<&'static str> {
    let bytes = raw.as_bytes();
    let quote_pos = bytes.iter().position(|&b| b == b'\'' || b == b'"')?;
    let q = bytes[quote_pos];
    let triple = quote_pos + 2 < bytes.len()
        && bytes[quote_pos + 1] == q
        && bytes[quote_pos + 2] == q;
    match (q, triple) {
        (b'"', true) => Some("\"\"\""),
        (b'\'', true) => Some("'''"),
        (b'"', false) => Some("\""),
        (b'\'', false) => Some("'"),
        _ => None,
    }
}

fn fix_c_logical_operators(src: &str, records: &mut Vec<FixRecord>) -> String {
    let tokens = tokenize(src);
    let mut replacements: Vec<(usize, usize, &'static str, usize)> = Vec::new();

    for tok in &tokens {
        if tok.kind == TokenKind::Op {
            match tok.text(src) {
                "&&" => replacements.push((tok.start, tok.end, " and ", tok.line)),
                "||" => replacements.push((tok.start, tok.end, " or ", tok.line)),
                _ => {}
            }
        }
    }

    if replacements.is_empty() {
        return src.to_string();
    }

    let mut out = String::with_capacity(src.len() + replacements.len() * 4);
    let mut cursor = 0usize;
    for (start, end, repl, line) in replacements {
        if start < cursor || end > src.len() {
            continue;
        }
        let before = &src[cursor..start];
        out.push_str(before.trim_end_matches(' '));
        out.push_str(repl);
        let mut next = end;
        while next < src.len() && src.as_bytes()[next] == b' ' {
            next += 1;
        }
        cursor = next;
        records.push(FixRecord {
            line,
            rule: "PYFIX_C_LOGIC_OP",
            message: format!("Replaced C-style operator with '{}'", repl.trim()),
            confidence: Confidence::High,
        });
    }
    out.push_str(&src[cursor..]);
    out
}

fn fix_leading_zero_ints(src: &str, records: &mut Vec<FixRecord>) -> String {
    let tokens = tokenize(src);
    let mut edits: Vec<(usize, usize, String, usize)> = Vec::new();

    for tok in &tokens {
        if tok.kind != TokenKind::Number {
            continue;
        }
        let text = tok.text(src);
        let bytes = text.as_bytes();
        if bytes.len() >= 2
            && bytes[0] == b'0'
            && bytes[1].is_ascii_digit()
            && bytes.iter().all(|b| b.is_ascii_digit())
        {
            let stripped = text.trim_start_matches('0');
            let fixed = if stripped.is_empty() { "0" } else { stripped };
            if fixed != text {
                edits.push((tok.start, tok.end, fixed.to_string(), tok.line));
            }
        }
    }

    if edits.is_empty() {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len());
    let mut cursor = 0usize;
    for (start, end, fixed, line) in edits {
        if start < cursor || end > src.len() {
            continue;
        }
        out.push_str(&src[cursor..start]);
        out.push_str(&fixed);
        cursor = end;
        records.push(FixRecord {
            line,
            rule: "PYFIX_LEADING_ZERO",
            message: format!("Removed invalid leading zero in decimal integer '{fixed}'"),
            confidence: Confidence::High,
        });
    }
    out.push_str(&src[cursor..]);
    out
}
