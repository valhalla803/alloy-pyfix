//! Pass (v3.0.0): CPython `Python/future.c` inversions.
//!
//! Covers:
//! - `from future import <known_feature>` -> `from __future__ import <known_feature>`
//! - Common `__future__` typos (`annotation` -> `annotations`, `print_functions` -> `print_function`)
//! - Diagnostic (`Suggested`): unknown `__future__` feature (`future feature 'X' is not defined`)

use crate::lexer::{leading_spaces, split_code_and_comment};
use crate::{Confidence, FixRecord};

const KNOWN_FUTURES: &[&str] = &[
    "nested_scopes",
    "generators",
    "division",
    "absolute_import",
    "with_statement",
    "print_function",
    "unicode_literals",
    "barry_as_FLUFL",
    "generator_stop",
    "annotations",
];

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
    let mut out_lines = Vec::new();

    for (idx, raw_line) in input.split('\n').enumerate() {
        let line_no = idx + 1;
        let (code_raw, comment) = split_code_and_comment(raw_line);
        let indent_len = leading_spaces(code_raw);
        let indent = &code_raw[..indent_len];
        let trimmed = code_raw[indent_len..].trim_end();

        if let Some(rhs) = trimmed.strip_prefix("from future import ") {
            let names = parse_imported_names(rhs);
            if !names.is_empty() && names.iter().all(|n| is_known_or_typo(n)) {
                let fixed_rhs = fix_future_typos(rhs, line_no, records);
                records.push(FixRecord {
                    line: line_no,
                    rule: "PYFIX_FUTURE_DUNDER",
                    message: "Replaced 'from future import' with 'from __future__ import'"
                        .to_string(),
                    confidence: Confidence::High,
                });
                let code = format!("from __future__ import {fixed_rhs}");
                push_with_comment(&mut out_lines, indent, &code, code_raw, comment);
                continue;
            }
        }

        if let Some(rhs) = trimmed.strip_prefix("from __future__ import ") {
            let fixed_rhs = fix_future_typos(rhs, line_no, records);
            let changed = fixed_rhs != rhs;
            for name in parse_imported_names(&fixed_rhs) {
                if !KNOWN_FUTURES.contains(&name.as_str()) {
                    records.push(FixRecord {
                        line: line_no,
                        rule: "PYFIX_UNDEFINED_FUTURE_FEATURE",
                        message: format!("Future feature '{name}' is not defined"),
                        confidence: Confidence::Suggested,
                    });
                }
            }
            if changed {
                let code = format!("from __future__ import {fixed_rhs}");
                push_with_comment(&mut out_lines, indent, &code, code_raw, comment);
                continue;
            }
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

fn parse_imported_names(rhs: &str) -> Vec<String> {
    let clean = rhs.trim().trim_start_matches('(').trim_end_matches(')');
    clean
        .split(',')
        .filter_map(|part| {
            let first = part.trim().split_whitespace().next()?;
            if first.is_empty() {
                None
            } else {
                Some(first.to_string())
            }
        })
        .collect()
}

fn is_known_or_typo(name: &str) -> bool {
    KNOWN_FUTURES.contains(&name)
        || matches!(name, "annotation" | "print_functions" | "unicode_literal")
}

fn fix_future_typos(rhs: &str, line_no: usize, records: &mut Vec<FixRecord>) -> String {
    let mut parts_out = Vec::new();
    let mut any_fixed = false;
    for part in rhs.split(',') {
        let trimmed = part.trim();
        let replaced = match trimmed {
            "annotation" => {
                any_fixed = true;
                "annotations"
            }
            "print_functions" => {
                any_fixed = true;
                "print_function"
            }
            "unicode_literal" => {
                any_fixed = true;
                "unicode_literals"
            }
            _ => trimmed,
        };
        parts_out.push(replaced);
    }
    if any_fixed {
        records.push(FixRecord {
            line: line_no,
            rule: "PYFIX_FUTURE_TYPO",
            message: "Corrected typo in '__future__' feature name".to_string(),
            confidence: Confidence::High,
        });
        parts_out.join(", ")
    } else {
        rhs.to_string()
    }
}
