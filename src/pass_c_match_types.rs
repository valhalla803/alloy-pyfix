//! Pass (v2.0.0): CPython PEP 634 `match`/`case` & PEP 695 `type`/type-param inversions.
//!
//! Covers:
//! - Rust/JS-style `case <pattern> =>` -> `case <pattern>:`
//! - PEP 695 `type Alias == Expr` -> `type Alias = Expr`
//! - Diagnostics (`Suggested`):
//!   - Unreachable `case` after irrefutable wildcard `case _:` (CPython `Grammar/python.gram`)
//!   - Empty type parameter list `def f[]():` / `class Box[]:` (CPython `Grammar/python.gram`)
//!   - Duplicate type parameter `def f[T, T]():` / `class Box[T, T]:` (CPython `Python/symtable.c`)

use std::collections::HashSet;

use crate::lexer::{leading_spaces, split_code_and_comment};
use crate::{Confidence, FixRecord};

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
    let fixed = fix_match_and_type_lines(input, records);
    diagnose_match_and_type_params(&fixed, records);
    fixed
}

fn fix_match_and_type_lines(input: &str, records: &mut Vec<FixRecord>) -> String {
    let mut out_lines = Vec::new();

    for (idx, raw_line) in input.split('\n').enumerate() {
        let line_no = idx + 1;
        let (code_raw, comment) = split_code_and_comment(raw_line);
        let indent_len = leading_spaces(code_raw);
        let indent = &code_raw[..indent_len];
        let trimmed = code_raw[indent_len..].trim_end();

        if trimmed.is_empty() {
            out_lines.push(raw_line.to_string());
            continue;
        }

        let mut code = trimmed.to_string();
        let mut modified = false;

        // 1. `case <pattern> =>` -> `case <pattern>:`
        if code.starts_with("case ") {
            if let Some(before_arrow) = code.strip_suffix("=>") {
                let lhs = before_arrow.trim_end();
                if lhs.len() > "case".len() {
                    code = format!("{lhs}:");
                    modified = true;
                    records.push(FixRecord {
                        line: line_no,
                        rule: "PYFIX_CASE_ARROW",
                        message: "Replaced '=>' with ':' in 'case' clause".to_string(),
                        confidence: Confidence::High,
                    });
                }
            }
        }

        // 2. PEP 695 `type Alias == Expr` -> `type Alias = Expr`
        if let Some(after_type) = code.strip_prefix("type ") {
            if let Some((lhs, rhs)) = after_type.split_once("==") {
                let lhs_trim = lhs.trim();
                let rhs_trim = rhs.trim();
                if is_type_alias_lhs(lhs_trim) && !rhs_trim.is_empty() && !rhs_trim.starts_with('=')
                {
                    code = format!("type {lhs_trim} = {rhs_trim}");
                    modified = true;
                    records.push(FixRecord {
                        line: line_no,
                        rule: "PYFIX_TYPE_ALIAS_EQ",
                        message: "Replaced '==' with '=' in 'type' alias statement".to_string(),
                        confidence: Confidence::High,
                    });
                }
            }
        }

        if modified {
            if comment.is_empty() {
                out_lines.push(format!("{indent}{code}"));
            } else {
                let gap = if code_raw.ends_with(' ') { " " } else { "  " };
                out_lines.push(format!("{indent}{code}{gap}{comment}"));
            }
        } else {
            out_lines.push(raw_line.to_string());
        }
    }

    out_lines.join("\n")
}

fn is_type_alias_lhs(lhs: &str) -> bool {
    let base = lhs.split('[').next().unwrap_or(lhs).trim();
    !base.is_empty()
        && base
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !base.as_bytes()[0].is_ascii_digit()
}

fn diagnose_match_and_type_params(src: &str, records: &mut Vec<FixRecord>) {
    let mut wildcard_case_at: Option<(usize, usize)> = None;

    for (idx, raw) in src.split('\n').enumerate() {
        let line_no = idx + 1;
        let (code, _) = split_code_and_comment(raw);
        let trimmed = code.trim();
        if trimmed.is_empty() {
            continue;
        }
        let ind = leading_spaces(code);

        // 1. Unreachable `case` after `case _:` at same indent
        if trimmed == "case _:" {
            wildcard_case_at = Some((line_no, ind));
        } else if trimmed.starts_with("case ") {
            if let Some((w_line, w_ind)) = wildcard_case_at {
                if w_ind == ind {
                    records.push(FixRecord {
                        line: w_line,
                        rule: "PYFIX_WILDCARD_CASE_NOT_LAST",
                        message: "Wildcard 'case _:' makes remaining patterns unreachable"
                            .to_string(),
                        confidence: Confidence::Suggested,
                    });
                    wildcard_case_at = None;
                }
            }
        } else if let Some((_, w_ind)) = wildcard_case_at {
            if ind <= w_ind {
                wildcard_case_at = None;
            }
        }

        // 2. PEP 695 type parameter list on `def` / `async def` / `class` / `type`
        if let Some(params) = extract_type_params(trimmed) {
            let p_trim = params.trim();
            if p_trim.is_empty() {
                records.push(FixRecord {
                    line: line_no,
                    rule: "PYFIX_EMPTY_TYPE_PARAMS",
                    message: "Type parameter list '[]' cannot be empty".to_string(),
                    confidence: Confidence::Suggested,
                });
            } else {
                let mut seen: HashSet<&str> = HashSet::new();
                for part in p_trim.split(',') {
                    let clean = part.trim().trim_start_matches('*');
                    let name = clean.split([':', '=']).next().unwrap_or("").trim();
                    if !name.is_empty() && !seen.insert(name) {
                        records.push(FixRecord {
                            line: line_no,
                            rule: "PYFIX_DUPLICATE_TYPE_PARAM",
                            message: format!("Duplicate type parameter '{name}'"),
                            confidence: Confidence::Suggested,
                        });
                    }
                }
            }
        }
    }
}

fn extract_type_params(trimmed: &str) -> Option<&str> {
    let rest = trimmed
        .strip_prefix("async def ")
        .or_else(|| trimmed.strip_prefix("def "))
        .or_else(|| trimmed.strip_prefix("class "))
        .or_else(|| trimmed.strip_prefix("type "))?;
    let bytes = rest.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
        i += 1;
    }
    if i == 0 || i >= bytes.len() || bytes[i] != b'[' {
        return None;
    }
    let mut depth = 0i32;
    for j in i..bytes.len() {
        match bytes[j] {
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&rest[i + 1..j]);
                }
            }
            _ => {}
        }
    }
    None
}
