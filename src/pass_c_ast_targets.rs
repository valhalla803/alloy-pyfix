//! Pass (v3.0.0): CPython `Grammar/python.gram` `invalid_for_target`, `invalid_assignment`,
//! `invalid_named_expression`, & `Python/symtable.c` comprehension walrus inversions.
//!
//! Covers:
//! - `for <ident> if <expr>:` -> `for <ident> in <expr>:` (`invalid_for_target`)
//! - Diagnostics (`Suggested`):
//!   - `del a = 1` (`cannot delete assignment expression`)
//!   - `x, y += 1` / `(x, y) += 1` / `[x, y] += 1` (`illegal expression for augmented assignment`)
//!   - `yield x = 1` (`assignment to yield expression not possible`)
//!   - `a.b := 1` / `a[0] := 1` / `1 := x` (`cannot use assignment expressions with attribute/subscript/literal`)
//!   - `[a := 1 for a in xs]` (`assignment expression cannot rebind comprehension iteration variable`)

use crate::lexer::{TokenKind, leading_spaces, split_code_and_comment, tokenize};
use crate::{Confidence, FixRecord};

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
    let fixed = fix_for_if_typo(input, records);
    diagnose_ast_targets(&fixed, records);
    fixed
}

/// Repairs `for x if iterable:` -> `for x in iterable:` (CPython `invalid_for_target`).
fn fix_for_if_typo(input: &str, records: &mut Vec<FixRecord>) -> String {
    let mut out_lines = Vec::new();
    for (idx, raw_line) in input.split('\n').enumerate() {
        let line_no = idx + 1;
        let (code_raw, comment) = split_code_and_comment(raw_line);
        let indent_len = leading_spaces(code_raw);
        let indent = &code_raw[..indent_len];
        let trimmed = code_raw[indent_len..].trim_end();

        if let Some(fixed) = try_fix_for_if_line(trimmed) {
            records.push(FixRecord {
                line: line_no,
                rule: "PYFIX_FOR_IF_TO_IN",
                message: "Replaced 'if' with 'in' after 'for' loop target".to_string(),
                confidence: Confidence::High,
            });
            if comment.is_empty() {
                out_lines.push(format!("{indent}{fixed}"));
            } else {
                let gap = if code_raw.ends_with(' ') { " " } else { "  " };
                out_lines.push(format!("{indent}{fixed}{gap}{comment}"));
            }
        } else {
            out_lines.push(raw_line.to_string());
        }
    }
    out_lines.join("\n")
}

fn try_fix_for_if_line(trimmed: &str) -> Option<String> {
    let prefix = if trimmed.starts_with("async for ") {
        "async for "
    } else if trimmed.starts_with("for ") {
        "for "
    } else {
        return None;
    };
    let rest = &trimmed[prefix.len()..];
    if rest.contains(" in ") {
        return None;
    }
    let tokens = tokenize(rest);
    if tokens.len() >= 3
        && tokens[0].kind == TokenKind::Ident
        && tokens[1].kind == TokenKind::Ident
        && tokens[1].text(rest) == "if"
    {
        let target = tokens[0].text(rest);
        let iterable = rest[tokens[1].end..].trim_start();
        if !iterable.is_empty() {
            return Some(format!("{prefix}{target} in {iterable}"));
        }
    }
    None
}

fn diagnose_ast_targets(src: &str, records: &mut Vec<FixRecord>) {
    for (idx, raw) in src.split('\n').enumerate() {
        let line_no = idx + 1;
        let (code, _) = split_code_and_comment(raw);
        let trimmed = code.trim();
        if trimmed.is_empty() {
            continue;
        }
        let tokens = tokenize(trimmed);
        if tokens.is_empty() {
            continue;
        }

        // 1. `del a = 1` (top-level `=` inside `del` statement)
        if tokens[0].kind == TokenKind::Ident && tokens[0].text(trimmed) == "del" {
            let mut depth = 0i32;
            for tok in &tokens[1..] {
                match tok.kind {
                    TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
                    TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => depth -= 1,
                    TokenKind::Assign if depth == 0 => {
                        records.push(FixRecord {
                            line: line_no,
                            rule: "PYFIX_INVALID_DEL_TARGET",
                            message: "Cannot delete an assignment expression".to_string(),
                            confidence: Confidence::Suggested,
                        });
                        break;
                    }
                    _ => {}
                }
            }
        }

        // 2. `yield x = 1` (assignment to yield expression)
        if tokens[0].kind == TokenKind::Ident && tokens[0].text(trimmed) == "yield" {
            let mut depth = 0i32;
            for tok in &tokens[1..] {
                match tok.kind {
                    TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
                    TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => depth -= 1,
                    TokenKind::Assign if depth == 0 => {
                        records.push(FixRecord {
                            line: line_no,
                            rule: "PYFIX_ASSIGN_TO_YIELD",
                            message: "Assignment to 'yield' expression is not possible".to_string(),
                            confidence: Confidence::Suggested,
                        });
                        break;
                    }
                    _ => {}
                }
            }
        }

        // 3. Illegal augmented assignment target: `x, y += 1`, `(x, y) += 1`, `[x, y] += 1`
        check_illegal_augassign(trimmed, &tokens, line_no, records);

        // 4. Invalid walrus `:=` target (`a.b := 1`, `a[0] := 1`, `1 := x`) & comprehension rebind
        check_walrus_rules(trimmed, &tokens, line_no, records);
    }
}

fn check_illegal_augassign(
    trimmed: &str,
    tokens: &[crate::lexer::Token],
    line_no: usize,
    records: &mut Vec<FixRecord>,
) {
    let mut depth = 0i32;
    let mut saw_top_comma = false;
    let mut saw_inner_comma = false;
    for (i, tok) in tokens.iter().enumerate() {
        match tok.kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => depth -= 1,
            TokenKind::Comma if depth == 0 => saw_top_comma = true,
            TokenKind::Comma if depth == 1 => saw_inner_comma = true,
            TokenKind::Op if depth == 0 && is_augassign(tok.text(trimmed)) => {
                let is_list_lhs = tokens[0].kind == TokenKind::LBracket && i >= 2;
                let is_tuple_paren_lhs =
                    tokens[0].kind == TokenKind::LParen && (saw_inner_comma || i == 2);
                if saw_top_comma || is_list_lhs || is_tuple_paren_lhs {
                    records.push(FixRecord {
                        line: line_no,
                        rule: "PYFIX_ILLEGAL_AUGASSIGN_TARGET",
                        message: "Illegal target for augmented assignment (tuple/list cannot be augmented)"
                            .to_string(),
                        confidence: Confidence::Suggested,
                    });
                }
                break;
            }
            _ => {}
        }
    }
}

fn is_augassign(op: &str) -> bool {
    matches!(
        op,
        "+=" | "-=" | "*=" | "/=" | "//=" | "%=" | "**=" | "@=" | "&=" | "|=" | "^=" | "<<=" | ">>="
    )
}

fn check_walrus_rules(
    trimmed: &str,
    tokens: &[crate::lexer::Token],
    line_no: usize,
    records: &mut Vec<FixRecord>,
) {
    for (i, tok) in tokens.iter().enumerate() {
        if tok.kind != TokenKind::Op || tok.text(trimmed) != ":=" || i == 0 {
            continue;
        }
        let prev = &tokens[i - 1];
        let invalid_target = match prev.kind {
            TokenKind::Number | TokenKind::String | TokenKind::RBracket | TokenKind::RParen => true,
            TokenKind::Ident => {
                i >= 2 && tokens[i - 2].kind == TokenKind::Op && tokens[i - 2].text(trimmed) == "."
            }
            _ => false,
        };
        if invalid_target {
            records.push(FixRecord {
                line: line_no,
                rule: "PYFIX_INVALID_WALRUS_TARGET",
                message: "Assignment expression ':=' target must be a simple variable name"
                    .to_string(),
                confidence: Confidence::Suggested,
            });
            continue;
        }
        // Check `[a := 1 for a in xs]` comprehension iteration variable rebind
        if prev.kind == TokenKind::Ident {
            let walrus_var = prev.text(trimmed);
            for j in (i + 1)..tokens.len().saturating_sub(2) {
                if tokens[j].kind == TokenKind::Ident
                    && tokens[j].text(trimmed) == "for"
                    && tokens[j + 1].kind == TokenKind::Ident
                    && tokens[j + 1].text(trimmed) == walrus_var
                    && tokens[j + 2].kind == TokenKind::Ident
                    && tokens[j + 2].text(trimmed) == "in"
                {
                    records.push(FixRecord {
                        line: line_no,
                        rule: "PYFIX_WALRUS_REBINDS_COMP_VAR",
                        message: format!(
                            "Assignment expression cannot rebind comprehension variable '{walrus_var}'"
                        ),
                        confidence: Confidence::Suggested,
                    });
                    break;
                }
            }
        }
    }
}
