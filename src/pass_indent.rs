//! Pass 5: Indentation repairs inverting CPython `IndentationError` rules.
//!
//! Mirrors CPython's `tok->indstack[]` in `Parser/tokenizer/tokenizer.c`:
//! - `IndentationError: unexpected indent` on the first code line of a file
//! - `IndentationError: expected an indented block after '...'` after a compound header `:`
//! - `IndentationError: unindent does not match any outer indentation level`

use crate::lexer::{TokenKind, leading_spaces, split_code_and_comment, tokenize};
use crate::{Confidence, FixRecord};

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
    let mut lines: Vec<String> = input.split('\n').map(ToString::to_string).collect();
    if lines.is_empty() {
        return input.to_string();
    }

    // 1. Strip unexpected indentation on the very first non-empty, non-comment code line.
    if let Some(first_idx) = lines.iter().position(|l| is_code_line(l)) {
        let ind = leading_spaces(&lines[first_idx]);
        if ind > 0 {
            lines[first_idx] = lines[first_idx][ind..].to_string();
            records.push(FixRecord {
                line: first_idx + 1,
                rule: "PYFIX_UNEXPECTED_INDENT",
                message: "Removed unexpected leading indentation on first statement".to_string(),
                confidence: Confidence::High,
            });
        }
    }

    // 2. Ensure every compound block header ending with `:` has an indented body or `pass`.
    let mut i = 0usize;
    let mut bracket_depth = 0i32;
    while i < lines.len() {
        let current = lines[i].clone();
        let is_header = bracket_depth == 0 && is_block_header(&current);
        bracket_depth = (bracket_depth + net_bracket_delta(&current)).max(0);

        if is_header {
            let header_indent = leading_spaces(&current);
            let target_indent = header_indent + 4;
            let next_code = find_next_code_line(&lines, i + 1);

            match next_code {
                None => {
                    let pass_line = format!("{}pass", " ".repeat(target_indent));
                    lines.insert(i + 1, pass_line);
                    records.push(FixRecord {
                        line: i + 2,
                        rule: "PYFIX_EMPTY_BLOCK",
                        message: "Inserted 'pass' for empty block at end of file".to_string(),
                        confidence: Confidence::High,
                    });
                    i += 2;
                    continue;
                }
                Some(next_idx) => {
                    let next_indent = leading_spaces(&lines[next_idx]);
                    if next_indent <= header_indent {
                        if starts_sibling_clause(&lines[next_idx]) {
                            let pass_line = format!("{}pass", " ".repeat(target_indent));
                            lines.insert(next_idx, pass_line);
                            records.push(FixRecord {
                                line: next_idx + 1,
                                rule: "PYFIX_EMPTY_BLOCK",
                                message: "Inserted 'pass' for empty block before sibling clause"
                                    .to_string(),
                                confidence: Confidence::High,
                            });
                            i += 1;
                            continue;
                        }
                        let trimmed = lines[next_idx][next_indent..].to_string();
                        lines[next_idx] = format!("{}{}", " ".repeat(target_indent), trimmed);
                        records.push(FixRecord {
                            line: next_idx + 1,
                            rule: "PYFIX_EXPECTED_INDENT",
                            message: format!(
                                "Indented block body to {target_indent} spaces after ':'"
                            ),
                            confidence: Confidence::High,
                        });
                        if let Some(after_idx) = find_next_code_line(&lines, next_idx + 1) {
                            let after_ind = leading_spaces(&lines[after_idx]);
                            if after_ind == next_indent && starts_block_terminator(&lines[after_idx]) {
                                let t2 = lines[after_idx][after_ind..].to_string();
                                lines[after_idx] = format!("{}{}", " ".repeat(target_indent), t2);
                                records.push(FixRecord {
                                    line: after_idx + 1,
                                    rule: "PYFIX_EXPECTED_INDENT",
                                    message: format!(
                                        "Indented trailing block statement to {target_indent} spaces"
                                    ),
                                    confidence: Confidence::High,
                                });
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }

    // 3. Snap mismatched unindents to nearest valid outer level in CPython's `indstack`.
    fix_unindent_mismatch(&mut lines, records);

    lines.join("\n")
}

fn fix_unindent_mismatch(lines: &mut [String], records: &mut Vec<FixRecord>) {
    let mut indstack: Vec<usize> = vec![0];
    let mut bracket_depth = 0i32;

    for (idx, line) in lines.iter_mut().enumerate() {
        let delta = net_bracket_delta(line);
        if bracket_depth > 0 || !is_code_line(line) {
            bracket_depth = (bracket_depth + delta).max(0);
            continue;
        }
        let ind = leading_spaces(line);
        let top = *indstack.last().unwrap_or(&0);
        if ind > top {
            indstack.push(ind);
        } else if ind < top {
            if let Some(pos) = indstack.iter().rposition(|&lvl| lvl == ind) {
                indstack.truncate(pos + 1);
            } else {
                // Find the nearest valid outer indent level in indstack.
                let nearest = indstack
                    .iter()
                    .copied()
                    .min_by_key(|&lvl| lvl.abs_diff(ind))
                    .unwrap_or(0);
                if let Some(pos) = indstack.iter().rposition(|&lvl| lvl == nearest) {
                    indstack.truncate(pos + 1);
                }
                let content = line[ind..].to_string();
                *line = format!("{}{}", " ".repeat(nearest), content);
                records.push(FixRecord {
                    line: idx + 1,
                    rule: "PYFIX_UNINDENT_MISMATCH",
                    message: format!("Aligned mismatched unindent from {ind} to {nearest} spaces"),
                    confidence: Confidence::High,
                });
            }
        }
        bracket_depth = (bracket_depth + delta).max(0);
    }
}

fn is_code_line(line: &str) -> bool {
    let (code, _) = split_code_and_comment(line);
    !code.trim().is_empty()
}

fn find_next_code_line(lines: &[String], start: usize) -> Option<usize> {
    (start..lines.len()).find(|&idx| is_code_line(&lines[idx]))
}

fn is_block_header(line: &str) -> bool {
    let (code, _) = split_code_and_comment(line);
    let trimmed = code.trim();
    if !trimmed.ends_with(':') {
        return false;
    }
    let tokens = tokenize(trimmed);
    let Some(first) = tokens.first() else {
        return false;
    };
    if first.kind != TokenKind::Ident {
        return false;
    }
    match first.text(trimmed) {
        "if" | "elif" | "else" | "for" | "while" | "def" | "class" | "try" | "except"
        | "finally" | "with" | "match" | "case" => true,
        "async" => matches!(
            tokens.get(1).map(|t| t.text(trimmed)).unwrap_or(""),
            "def" | "for" | "with"
        ),
        _ => false,
    }
}

fn starts_sibling_clause(line: &str) -> bool {
    let (code, _) = split_code_and_comment(line);
    let tokens = tokenize(code.trim());
    let Some(first) = tokens.first() else {
        return false;
    };
    first.kind == TokenKind::Ident
        && matches!(
            first.text(code.trim()),
            "elif" | "else" | "except" | "finally" | "case"
        )
}

fn net_bracket_delta(line: &str) -> i32 {
    let mut delta = 0i32;
    for tok in tokenize(line) {
        match tok.kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => delta += 1,
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => delta -= 1,
            _ => {}
        }
    }
    delta
}

fn starts_block_terminator(line: &str) -> bool {
    let (code, _) = split_code_and_comment(line);
    let tokens = tokenize(code.trim());
    let Some(first) = tokens.first() else {
        return false;
    };
    first.kind == TokenKind::Ident
        && matches!(
            first.text(code.trim()),
            "return" | "break" | "continue" | "pass" | "raise" | "yield"
        )
}
