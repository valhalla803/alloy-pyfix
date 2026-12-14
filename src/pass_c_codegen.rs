//! Pass (v2.0.0): CPython `Python/codegen.c` & `Python/compile.c` inversions.
//!
//! Covers:
//! - `"is"` / `"is not"` with int, float, or string literal -> `==` / `!=`
//!   (CPython `Python/codegen.c`: `"is" with 'int'/'str'/'float' literal. Did you mean "=="?`)
//! - Diagnostics (`Suggested`):
//!   - `del None` / `del True` / `del False` (`cannot delete literal`)
//!   - `return` / `yield` at module level (indent 0)
//!   - `break` / `continue` at module level (indent 0)
//!   - `break` / `continue` / `return` inside an `except*` block (CPython `Python/codegen.c`)
//!   - `return` inside a `finally:` block (CPython `SyntaxWarning: 'return' in 'finally' block`)

use crate::lexer::{TokenKind, leading_spaces, split_code_and_comment, tokenize};
use crate::{Confidence, FixRecord};

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
    let fixed = fix_is_with_literal(input, records);
    diagnose_codegen_rules(&fixed, records);
    fixed
}

/// Replaces `x is <num/str>` with `x == <num/str>` and `x is not <num/str>` with `x != <num/str>`.
/// Never touches `is None`, `is True`, `is False`, or `is ...`.
fn fix_is_with_literal(src: &str, records: &mut Vec<FixRecord>) -> String {
    let tokens = tokenize(src);
    let mut edits: Vec<(usize, usize, &'static str, usize, &'static str)> = Vec::new();
    let mut i = 0usize;

    while i < tokens.len() {
        if tokens[i].kind == TokenKind::Ident && tokens[i].text(src) == "is" {
            let line = tokens[i].line;
            // Check `is not <literal>`
            if i + 2 < tokens.len()
                && tokens[i + 1].line == line
                && tokens[i + 2].line == line
                && tokens[i + 1].kind == TokenKind::Ident
                && tokens[i + 1].text(src) == "not"
                && is_value_literal(&tokens[i + 2])
            {
                edits.push((
                    tokens[i].start,
                    tokens[i + 1].end,
                    "!=",
                    line,
                    "Replaced 'is not' with literal using '!='",
                ));
                i += 3;
                continue;
            }
            // Check `is <literal>`
            if i + 1 < tokens.len()
                && tokens[i + 1].line == line
                && is_value_literal(&tokens[i + 1])
            {
                edits.push((
                    tokens[i].start,
                    tokens[i].end,
                    "==",
                    line,
                    "Replaced 'is' with literal using '=='",
                ));
                i += 2;
                continue;
            }
        }
        i += 1;
    }

    if edits.is_empty() {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len());
    let mut cursor = 0usize;
    for (start, end, repl, line, msg) in edits {
        if start < cursor || end > src.len() {
            continue;
        }
        out.push_str(&src[cursor..start]);
        out.push_str(repl);
        cursor = end;
        records.push(FixRecord {
            line,
            rule: "PYFIX_IS_LITERAL",
            message: msg.to_string(),
            confidence: Confidence::High,
        });
    }
    out.push_str(&src[cursor..]);
    out
}

fn is_value_literal(tok: &crate::lexer::Token) -> bool {
    matches!(tok.kind, TokenKind::Number | TokenKind::String)
}

fn diagnose_codegen_rules(src: &str, records: &mut Vec<FixRecord>) {
    let mut except_star_indent: Option<usize> = None;
    let mut finally_indent: Option<usize> = None;

    for (idx, raw) in src.split('\n').enumerate() {
        let line_no = idx + 1;
        let (code, _) = split_code_and_comment(raw);
        let trimmed = code.trim();
        if trimmed.is_empty() {
            continue;
        }
        let ind = leading_spaces(code);

        // Close active block trackers when dedenting back to or past their header indent.
        if let Some(es_ind) = except_star_indent {
            if ind <= es_ind {
                except_star_indent = None;
            }
        }
        if let Some(fin_ind) = finally_indent {
            if ind <= fin_ind {
                finally_indent = None;
            }
        }

        if trimmed.starts_with("except* ") || trimmed.starts_with("except*(") {
            except_star_indent = Some(ind);
            continue;
        }
        if trimmed == "finally:" {
            finally_indent = Some(ind);
            continue;
        }

        let first_word = trimmed
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .next()
            .unwrap_or("");

        // 1. `del None` / `del True` / `del False`
        if let Some(rest) = trimmed.strip_prefix("del ") {
            let target = rest.trim();
            if matches!(target, "None" | "True" | "False") {
                records.push(FixRecord {
                    line: line_no,
                    rule: "PYFIX_CANNOT_DELETE_LITERAL",
                    message: format!("Cannot delete literal '{target}'"),
                    confidence: Confidence::Suggested,
                });
            }
        }

        // 2. Top-level (indent 0) `return`, `yield`, `break`, `continue`
        if ind == 0 {
            match first_word {
                "return" => records.push(FixRecord {
                    line: line_no,
                    rule: "PYFIX_RETURN_OUTSIDE_FUNCTION",
                    message: "'return' outside function".to_string(),
                    confidence: Confidence::Suggested,
                }),
                "yield" => records.push(FixRecord {
                    line: line_no,
                    rule: "PYFIX_YIELD_OUTSIDE_FUNCTION",
                    message: "'yield' outside function".to_string(),
                    confidence: Confidence::Suggested,
                }),
                "break" | "continue" => records.push(FixRecord {
                    line: line_no,
                    rule: "PYFIX_JUMP_OUTSIDE_LOOP",
                    message: format!("'{first_word}' outside loop"),
                    confidence: Confidence::Suggested,
                }),
                _ => {}
            }
        }

        // 3. `break`, `continue`, or `return` directly inside an `except*` block
        if except_star_indent.is_some()
            && matches!(first_word, "break" | "continue" | "return")
        {
            records.push(FixRecord {
                line: line_no,
                rule: "PYFIX_JUMP_IN_EXCEPT_STAR",
                message: format!(
                    "'{first_word}' cannot appear inside an 'except*' block"
                ),
                confidence: Confidence::Suggested,
            });
        }

        // 4. `return` inside a `finally:` block
        if finally_indent.is_some() && first_word == "return" {
            records.push(FixRecord {
                line: line_no,
                rule: "PYFIX_RETURN_IN_FINALLY",
                message: "'return' in 'finally' block silences active exceptions".to_string(),
                confidence: Confidence::Suggested,
            });
        }
    }
}
