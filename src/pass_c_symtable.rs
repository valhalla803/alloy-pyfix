//! Pass (v1.1.0): CPython `Python/compile.c` & `Python/symtable.c` inversions.
//!
//! Covers:
//! - Bare starred assignment target `*a = expr` -> `*a, = expr`
//! - `global x = 1` -> `global x\nx = 1` and `nonlocal x = 1` -> `nonlocal x\nx = 1`
//! - Diagnostics (`Suggested`):
//!   - Duplicate parameter name in `def f(a, b, a):`
//!   - `nonlocal` declaration at module level (indent 0)
//!   - `from __future__ import ...` appearing after executable statements (skipping multi-line docstrings)

use std::collections::HashSet;

use crate::lexer::{TokenKind, leading_spaces, split_code_and_comment, tokenize};
use crate::{Confidence, FixRecord};

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
    let fixed = fix_compile_and_scope_statements(input, records);
    diagnose_symtable_and_compile(&fixed, records);
    fixed
}

fn fix_compile_and_scope_statements(input: &str, records: &mut Vec<FixRecord>) -> String {
    let mut out_lines = Vec::new();
    for (idx, raw_line) in input.split('\n').enumerate() {
        let line_no = idx + 1;
        let (code_raw, comment) = split_code_and_comment(raw_line);
        let indent_len = leading_spaces(code_raw);
        let indent = &code_raw[..indent_len];
        let trimmed = code_raw[indent_len..].trim_end();

        if let Some(fixed) = try_fix_starred_lhs(trimmed) {
            records.push(FixRecord {
                line: line_no,
                rule: "PYFIX_BARE_STAR_TARGET",
                message: "Added trailing ',' to bare starred assignment target".to_string(),
                confidence: Confidence::High,
            });
            push_with_comment(&mut out_lines, indent, &fixed, code_raw, comment);
            continue;
        }

        if let Some((decl, assign, kw)) = try_split_scope_assign(trimmed) {
            records.push(FixRecord {
                line: line_no,
                rule: "PYFIX_SCOPE_DECL_ASSIGN",
                message: format!("Split '{kw}' declaration and assignment onto separate lines"),
                confidence: Confidence::High,
            });
            out_lines.push(format!("{indent}{decl}"));
            push_with_comment(&mut out_lines, indent, &assign, code_raw, comment);
            continue;
        }

        out_lines.push(raw_line.to_string());
    }
    out_lines.join("\n")
}

fn push_with_comment(
    out_lines: &mut Vec<String>,
    indent: &str,
    code: &str,
    code_raw: &str,
    comment: &str,
) {
    if comment.is_empty() {
        out_lines.push(format!("{indent}{code}"));
    } else {
        let gap = if code_raw.ends_with(' ') { " " } else { "  " };
        out_lines.push(format!("{indent}{code}{gap}{comment}"));
    }
}

/// Converts `*a = expr` -> `*a, = expr`.
fn try_fix_starred_lhs(trimmed: &str) -> Option<String> {
    let tokens = tokenize(trimmed);
    if tokens.len() >= 4
        && tokens[0].kind == TokenKind::Op
        && tokens[0].text(trimmed) == "*"
        && tokens[1].kind == TokenKind::Ident
        && tokens[2].kind == TokenKind::Assign
    {
        let name = tokens[1].text(trimmed);
        let rhs = trimmed[tokens[2].end..].trim_start();
        return Some(format!("*{name}, = {rhs}"));
    }
    None
}

/// Converts `global x = 1` -> `("global x", "x = 1", "global")` (and `nonlocal`).
fn try_split_scope_assign(trimmed: &str) -> Option<(String, String, &'static str)> {
    let tokens = tokenize(trimmed);
    if tokens.len() >= 4
        && tokens[0].kind == TokenKind::Ident
        && tokens[1].kind == TokenKind::Ident
        && tokens[2].kind == TokenKind::Assign
    {
        let kw = match tokens[0].text(trimmed) {
            "global" => "global",
            "nonlocal" => "nonlocal",
            _ => return None,
        };
        let name = tokens[1].text(trimmed);
        let rhs = trimmed[tokens[2].end..].trim_start();
        return Some((format!("{kw} {name}"), format!("{name} = {rhs}"), kw));
    }
    None
}

fn diagnose_symtable_and_compile(src: &str, records: &mut Vec<FixRecord>) {
    let mut seen_executable_stmt = false;
    let mut in_triple: Option<&'static str> = None;

    for (idx, raw) in src.split('\n').enumerate() {
        let line_no = idx + 1;
        if let Some(delim) = in_triple {
            if raw.contains(delim) {
                in_triple = None;
            }
            continue;
        }

        let (code, _) = split_code_and_comment(raw);
        let trimmed = code.trim();
        if trimmed.is_empty() {
            continue;
        }
        let ind = leading_spaces(code);

        // 1. `from __future__ import ...` after executable code
        if trimmed.starts_with("from __future__ import ") {
            if seen_executable_stmt {
                records.push(FixRecord {
                    line: line_no,
                    rule: "PYFIX_FUTURE_NOT_FIRST",
                    message: "'from __future__' imports must occur at the beginning of the file"
                        .to_string(),
                    confidence: Confidence::Suggested,
                });
            }
            continue;
        }

        // Allow single-line and multi-line module docstrings before `from __future__`
        if !seen_executable_stmt && ind == 0 {
            if let Some(rest) = trimmed.strip_prefix("\"\"\"") {
                if !rest.contains("\"\"\"") {
                    in_triple = Some("\"\"\"");
                }
                continue;
            }
            if let Some(rest) = trimmed.strip_prefix("'''") {
                if !rest.contains("'''") {
                    in_triple = Some("'''");
                }
                continue;
            }
            if trimmed.starts_with('"') || trimmed.starts_with('\'') {
                continue;
            }
        }
        seen_executable_stmt = true;

        // 2. `nonlocal` at module level (indent 0)
        if ind == 0 && trimmed.starts_with("nonlocal ") {
            records.push(FixRecord {
                line: line_no,
                rule: "PYFIX_NONLOCAL_AT_MODULE",
                message: "'nonlocal' declaration is not allowed at module level".to_string(),
                confidence: Confidence::Suggested,
            });
        }

        // 3. Duplicate parameter names in `def` / `async def`
        if trimmed.starts_with("def ") || trimmed.starts_with("async def ") {
            check_duplicate_params(trimmed, line_no, records);
        }
    }
}

fn check_duplicate_params(trimmed: &str, line_no: usize, records: &mut Vec<FixRecord>) {
    let (Some(o), Some(c)) = (trimmed.find('('), trimmed.rfind(')')) else {
        return;
    };
    if c <= o {
        return;
    }
    let params = &trimmed[o + 1..c];
    let mut seen: HashSet<&str> = HashSet::new();
    let mut depth = 0i32;
    let mut seg_start = 0usize;
    let bytes = params.as_bytes();

    for i in 0..=bytes.len() {
        let at_end = i == bytes.len();
        if !at_end {
            match bytes[i] {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth -= 1,
                _ => {}
            }
        }
        if at_end || (depth == 0 && bytes[i] == b',') {
            let part = params[seg_start..i].trim();
            seg_start = i + 1;
            let stripped = part.trim_start_matches('*');
            let name = stripped
                .split([':', '='])
                .next()
                .unwrap_or("")
                .trim();
            if !name.is_empty() && name != "/" && !seen.insert(name) {
                records.push(FixRecord {
                    line: line_no,
                    rule: "PYFIX_DUPLICATE_PARAM",
                    message: format!("Duplicate parameter '{name}' in function definition"),
                    confidence: Confidence::Suggested,
                });
            }
        }
    }
}
