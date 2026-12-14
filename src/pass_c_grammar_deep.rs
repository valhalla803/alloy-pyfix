//! Pass (v2.0.0): Deep CPython `Grammar/python.gram` `invalid_*` inversions.
//!
//! Covers:
//! - `except* A, B:` -> `except* (A, B):` (CPython 3.11+ multiple exception types in `except*`)
//! - `x in not y` -> `x not in y`
//! - Lua/MATLAB not-equal `~=` -> `!=`
//! - JS `for x of xs:` -> `for x in xs:`
//! - Lua/Pascal/Bash `if cond then:` / `elif cond then:` -> `if cond:` / `elif cond:`
//! - Lua/Ruby `while cond do:` / `for x in xs do:` -> `while cond:` / `for x in xs:`
//! - Common async typos `asnyc ` / `aync ` -> `async `
//! - Diagnostics (`Suggested`): `from x import * as y`, empty `yield from`, `raise from e`

use crate::lexer::{TokenKind, leading_spaces, split_code_and_comment, tokenize};
use crate::{Confidence, FixRecord};

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
    let mut current = fix_token_grammar_deep(input, records);
    current = fix_line_grammar_deep(&current, records);
    diagnose_grammar_deep(&current, records);
    current
}

fn fix_token_grammar_deep(src: &str, records: &mut Vec<FixRecord>) -> String {
    let tokens = tokenize(src);
    let mut edits: Vec<(usize, usize, &'static str, usize, &'static str, &'static str)> = Vec::new();
    let mut i = 0usize;

    while i + 1 < tokens.len() {
        let a = &tokens[i];
        let b = &tokens[i + 1];
        if a.line == b.line {
            let at = a.text(src);
            let bt = b.text(src);
            let adj = a.end == b.start;

            // 1. `in not` -> `not in`
            if a.kind == TokenKind::Ident && at == "in" && b.kind == TokenKind::Ident && bt == "not"
            {
                edits.push((
                    a.start,
                    b.end,
                    "not in",
                    a.line,
                    "PYFIX_IN_NOT",
                    "Reordered 'in not' to 'not in'",
                ));
                i += 2;
                continue;
            }
            // 2. `~=` -> `!=`
            if adj && at == "~" && bt == "=" {
                edits.push((
                    a.start,
                    b.end,
                    "!=",
                    a.line,
                    "PYFIX_TILDE_EQ",
                    "Replaced '~=' with '!='",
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
    let mut out = String::with_capacity(src.len() + edits.len() * 4);
    let mut cursor = 0usize;
    for (start, end, repl, line, rule, msg) in edits {
        if start < cursor || end > src.len() {
            continue;
        }
        out.push_str(&src[cursor..start]);
        out.push_str(repl);
        cursor = end;
        records.push(FixRecord {
            line,
            rule,
            message: msg.to_string(),
            confidence: Confidence::High,
        });
    }
    out.push_str(&src[cursor..]);
    out
}

fn fix_line_grammar_deep(input: &str, records: &mut Vec<FixRecord>) -> String {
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

        // 1. `asnyc ` / `aync ` -> `async `
        if let Some(rest) = code
            .strip_prefix("asnyc ")
            .or_else(|| code.strip_prefix("aync "))
        {
            if rest.starts_with("def ") || rest.starts_with("for ") || rest.starts_with("with ") {
                code = format!("async {rest}");
                modified = true;
                records.push(FixRecord {
                    line: line_no,
                    rule: "PYFIX_ASYNC_TYPO",
                    message: "Fixed typo in 'async' keyword".to_string(),
                    confidence: Confidence::High,
                });
            }
        }

        // 2. `except* A, B:` -> `except* (A, B):`
        if let Some(fixed) = try_fix_except_star_tuple(&code) {
            code = fixed;
            modified = true;
            records.push(FixRecord {
                line: line_no,
                rule: "PYFIX_EXCEPT_STAR_TUPLE",
                message: "Parenthesized multiple exception types in 'except*'".to_string(),
                confidence: Confidence::High,
            });
        }

        // 3. `for x of xs:` -> `for x in xs:`
        if let Some(fixed) = try_fix_for_of(&code) {
            code = fixed;
            modified = true;
            records.push(FixRecord {
                line: line_no,
                rule: "PYFIX_FOR_OF",
                message: "Replaced 'of' with 'in' in 'for' loop".to_string(),
                confidence: Confidence::High,
            });
        }

        // 4. `if cond then:` / `elif cond then:` -> `if cond:` / `elif cond:`
        if (code.starts_with("if ") || code.starts_with("elif ")) && code.ends_with(" then:") {
            let new_len = code.len() - " then:".len();
            code.truncate(new_len);
            code.push(':');
            modified = true;
            records.push(FixRecord {
                line: line_no,
                rule: "PYFIX_TRAILING_THEN",
                message: "Removed redundant 'then' before ':'".to_string(),
                confidence: Confidence::High,
            });
        }

        // 5. `while cond do:` / `for x in xs do:` -> `while cond:` / `for x in xs:`
        if (code.starts_with("while ") || code.starts_with("for ")) && code.ends_with(" do:") {
            let new_len = code.len() - " do:".len();
            code.truncate(new_len);
            code.push(':');
            modified = true;
            records.push(FixRecord {
                line: line_no,
                rule: "PYFIX_TRAILING_DO",
                message: "Removed redundant 'do' before ':'".to_string(),
                confidence: Confidence::High,
            });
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

fn try_fix_except_star_tuple(code: &str) -> Option<String> {
    let rest = code.strip_prefix("except* ")?;
    let body = rest.strip_suffix(':')?.trim();
    if body.starts_with('(') || !body.contains(',') {
        return None;
    }
    if let Some((types, alias)) = body.rsplit_once(" as ") {
        Some(format!("except* ({}) as {}:", types.trim(), alias.trim()))
    } else {
        Some(format!("except* ({body}):"))
    }
}

fn try_fix_for_of(code: &str) -> Option<String> {
    let prefix = if code.starts_with("async for ") {
        "async for "
    } else if code.starts_with("for ") {
        "for "
    } else {
        return None;
    };
    let rest = &code[prefix.len()..];
    if rest.contains(" in ") {
        return None;
    }
    let tokens = tokenize(rest);
    let mut depth = 0i32;
    for tok in &tokens {
        match tok.kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => depth -= 1,
            TokenKind::Ident if depth == 0 && tok.text(rest) == "of" => {
                let lhs = rest[..tok.start].trim_end();
                let rhs = rest[tok.end..].trim_start();
                if !lhs.is_empty() && !rhs.is_empty() {
                    return Some(format!("{prefix}{lhs} in {rhs}"));
                }
            }
            _ => {}
        }
    }
    None
}

fn diagnose_grammar_deep(src: &str, records: &mut Vec<FixRecord>) {
    for (idx, raw) in src.split('\n').enumerate() {
        let line_no = idx + 1;
        let (code, _) = split_code_and_comment(raw);
        let trimmed = code.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with("from ") && trimmed.contains(" import * as ") {
            records.push(FixRecord {
                line: line_no,
                rule: "PYFIX_IMPORT_STAR_AS",
                message: "Wildcard 'import *' cannot be aliased with 'as'".to_string(),
                confidence: Confidence::Suggested,
            });
        }
        if trimmed == "yield from" {
            records.push(FixRecord {
                line: line_no,
                rule: "PYFIX_EMPTY_YIELD_FROM",
                message: "'yield from' requires an iterable expression".to_string(),
                confidence: Confidence::Suggested,
            });
        }
        if trimmed.starts_with("raise from ") {
            records.push(FixRecord {
                line: line_no,
                rule: "PYFIX_RAISE_MISSING_EXC",
                message: "'raise from' requires an exception before 'from'".to_string(),
                confidence: Confidence::Suggested,
            });
        }
    }
}
