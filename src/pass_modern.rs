//! Pass (v0.6.0): Modern Python async, decorators, type annotations, and assignment checks.
//!
//! Covers:
//! - Swapped async keywords: `def async f():` -> `async def f():`, `for async` -> `async for`, `with async` -> `async with`
//! - Stray trailing `:` on decorator lines: `@staticmethod:` -> `@staticmethod`
//! - Return annotation arrow typos: `def f(x) => int:` -> `def f(x) -> int:`, `def f() - > int:` -> `def f() -> int:`
//! - Diagnostics (`Suggested`): `await` at top level, assigning to literal (`5 = x`), chained augmented assignment (`a += b += 1`)

use crate::lexer::{TokenKind, leading_spaces, split_code_and_comment, tokenize};
use crate::{Confidence, FixRecord};

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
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

        // 1. Swapped `def async` / `for async` / `with async`
        for (bad, good) in [
            ("def async ", "async def "),
            ("for async ", "async for "),
            ("with async ", "async with "),
        ] {
            if let Some(rest) = code.strip_prefix(bad) {
                code = format!("{good}{rest}");
                push_fix(
                    records,
                    line_no,
                    "PYFIX_ASYNC_ORDER",
                    &format!("Reordered '{}' to '{}'", bad.trim(), good.trim()),
                );
                break;
            }
        }

        // 2. Stray trailing `:` on decorator line (`@staticmethod:` -> `@staticmethod`)
        if code.starts_with('@') && code.ends_with(':') {
            code.pop();
            code = code.trim_end().to_string();
            push_fix(
                records,
                line_no,
                "PYFIX_DECORATOR_COLON",
                "Removed stray ':' at end of decorator",
            );
        }

        // 3. Return annotation arrow typos in `def` / `async def`: `=>` or `- >` -> `->`
        if code.starts_with("def ") || code.starts_with("async def ") {
            if let Some(fixed) = try_fix_return_arrow(&code) {
                code = fixed;
                push_fix(
                    records,
                    line_no,
                    "PYFIX_RETURN_ARROW",
                    "Fixed return type annotation arrow to '->'",
                );
            }
        }

        // 4. Suggested diagnostics for ambiguous / semantic-level syntax errors
        diagnose_line(&code, indent_len, line_no, records);

        if code == trimmed {
            out_lines.push(raw_line.to_string());
        } else if comment.is_empty() {
            out_lines.push(format!("{indent}{code}"));
        } else {
            let gap = if code_raw.ends_with(' ') { " " } else { "  " };
            out_lines.push(format!("{indent}{code}{gap}{comment}"));
        }
    }

    out_lines.join("\n")
}

fn try_fix_return_arrow(code: &str) -> Option<String> {
    let close_paren = code.rfind(')')?;
    let tail = &code[close_paren + 1..];
    if let Some(pos) = tail.find("=>") {
        let mut fixed = String::with_capacity(code.len());
        fixed.push_str(&code[..close_paren + 1 + pos]);
        fixed.push_str("->");
        fixed.push_str(&tail[pos + 2..]);
        return Some(fixed);
    }
    if let Some(pos) = tail.find("- >") {
        let mut fixed = String::with_capacity(code.len());
        fixed.push_str(&code[..close_paren + 1 + pos]);
        fixed.push_str("->");
        fixed.push_str(&tail[pos + 3..]);
        return Some(fixed);
    }
    None
}

fn diagnose_line(code: &str, indent_len: usize, line_no: usize, records: &mut Vec<FixRecord>) {
    let tokens = tokenize(code);
    if tokens.is_empty() {
        return;
    }

    // `await` used at top level (indent 0)
    if indent_len == 0
        && tokens
            .iter()
            .any(|t| t.kind == TokenKind::Ident && t.text(code) == "await")
    {
        records.push(FixRecord {
            line: line_no,
            rule: "PYFIX_AWAIT_OUTSIDE_ASYNC",
            message: "'await' used at top level outside async function".to_string(),
            confidence: Confidence::Suggested,
        });
    }

    // Assigning to a literal: `5 = x` or `"hi" = x`
    if tokens.len() >= 3
        && matches!(tokens[0].kind, TokenKind::Number | TokenKind::String)
        && tokens[1].kind == TokenKind::Assign
    {
        records.push(FixRecord {
            line: line_no,
            rule: "PYFIX_ASSIGN_TO_LITERAL",
            message: "Cannot assign to literal expression".to_string(),
            confidence: Confidence::Suggested,
        });
    }

    // Chained augmented assignment: `a += b += 1`
    let aug_count = tokens
        .iter()
        .filter(|t| {
            t.kind == TokenKind::Op
                && matches!(
                    t.text(code),
                    "+=" | "-=" | "*=" | "/=" | "//=" | "%=" | "**=" | "&=" | "|=" | "^="
                )
        })
        .count();
    if aug_count >= 2 {
        records.push(FixRecord {
            line: line_no,
            rule: "PYFIX_CHAINED_AUG_ASSIGN",
            message: "Augmented assignment cannot be chained".to_string(),
            confidence: Confidence::Suggested,
        });
    }
}

fn push_fix(records: &mut Vec<FixRecord>, line: usize, rule: &'static str, msg: &str) {
    records.push(FixRecord {
        line,
        rule,
        message: msg.to_string(),
        confidence: Confidence::High,
    });
}
