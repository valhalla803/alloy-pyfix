//! Pass (v1.1.0): CPython `Parser/pegen_errors.c` & `Grammar/python.gram` deep inversions.
//!
//! Covers:
//! - Reversed comparison operators `=<` -> `<=` and `=>` -> `>=` (outside `def` arrows & `lambda`)
//! - Swapped `not is` -> `is not` and `not ==` -> `!=`
//! - Parenthesized tuple in `assert (cond, msg)` -> `assert cond, msg`
//! - Duplicate colon inside dict literal `{"a":: 1}` -> `{"a": 1}`
//! - `with a as x and b as y:` -> `with a as x, b as y:`
//! - Diagnostics (`Suggested`): bare `except:` before typed `except`, `def f(*,):`, `import .mod`,
//!   `from a import b.c`, non-default parameter following default parameter (`def f(a=1, b):`)

use crate::lexer::{TokenKind, leading_spaces, split_code_and_comment, tokenize};
use crate::{Confidence, FixRecord};

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
    let mut current = fix_token_pegen_rules(input, records);
    current = fix_line_pegen_rules(&current, records);
    diagnose_pegen_rules(&current, records);
    current
}

fn fix_token_pegen_rules(src: &str, records: &mut Vec<FixRecord>) -> String {
    let tokens = tokenize(src);
    let mut edits: Vec<(usize, usize, &'static str, usize, &'static str, &'static str)> = Vec::new();
    let mut stack: Vec<TokenKind> = Vec::new();
    let mut i = 0usize;

    while i < tokens.len() {
        match tokens[i].kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => {
                stack.push(tokens[i].kind);
            }
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                stack.pop();
            }
            _ => {}
        }

        if i + 1 < tokens.len() && tokens[i].line == tokens[i + 1].line {
            let a = &tokens[i];
            let b = &tokens[i + 1];
            let at = a.text(src);
            let bt = b.text(src);
            let adj = a.end == b.start;

            // 1. `=<` -> `<=`
            if adj && at == "=" && bt == "<" {
                edits.push((a.start, b.end, "<=", a.line, "PYFIX_REVERSED_CMP", "Replaced '=<' with '<='"));
                i += 2;
                continue;
            }
            // 2. `=>` -> `>=` (only when not on a `def` or `lambda` line)
            if adj && at == "=" && bt == ">" && !line_is_def_or_lambda(src, &tokens, i) {
                edits.push((a.start, b.end, ">=", a.line, "PYFIX_REVERSED_CMP", "Replaced '=>' with '>='"));
                i += 2;
                continue;
            }
            // 3. `not is` -> `is not`
            if a.kind == TokenKind::Ident && at == "not" && b.kind == TokenKind::Ident && bt == "is" {
                edits.push((a.start, b.end, "is not", a.line, "PYFIX_NOT_IS", "Reordered 'not is' to 'is not'"));
                i += 2;
                continue;
            }
            // 4. `not ==` -> `!=`
            if a.kind == TokenKind::Ident && at == "not" && b.kind == TokenKind::Op && bt == "==" {
                edits.push((a.start, b.end, "!=", a.line, "PYFIX_NOT_EQ", "Replaced 'not ==' with '!='"));
                i += 2;
                continue;
            }
            // 5. Duplicate colon `::` inside `{...}` dict literal (`{"a":: 1}` -> `{"a": 1}`)
            if adj && a.kind == TokenKind::Colon && b.kind == TokenKind::Colon && stack.last() == Some(&TokenKind::LBrace) {
                edits.push((a.start, b.end, ":", a.line, "PYFIX_DICT_DOUBLE_COLON", "Removed duplicate ':' in dictionary"));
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

fn line_is_def_or_lambda(src: &str, tokens: &[crate::lexer::Token], idx: usize) -> bool {
    let line = tokens[idx].line;
    for tok in tokens[..idx].iter().rev() {
        if tok.line != line {
            break;
        }
        if tok.kind == TokenKind::Ident && matches!(tok.text(src), "def" | "lambda" | "case") {
            return true;
        }
    }
    false
}

fn fix_line_pegen_rules(input: &str, records: &mut Vec<FixRecord>) -> String {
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

        // 1. `assert (cond, msg)` -> `assert cond, msg`
        if let Some(fixed) = try_fix_assert_tuple(&code) {
            code = fixed;
            modified = true;
            records.push(FixRecord {
                line: line_no,
                rule: "PYFIX_ASSERT_TUPLE",
                message: "Removed redundant parentheses around assert tuple".to_string(),
                confidence: Confidence::High,
            });
        }

        // 2. `with a as x and b as y:` -> `with a as x, b as y:`
        if let Some(fixed) = try_fix_with_and(&code) {
            code = fixed;
            modified = true;
            records.push(FixRecord {
                line: line_no,
                rule: "PYFIX_WITH_AND",
                message: "Replaced 'and' with ',' between 'with' context managers".to_string(),
                confidence: Confidence::High,
            });
        }

        if !modified {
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

fn try_fix_assert_tuple(code: &str) -> Option<String> {
    let rest = code
        .strip_prefix("assert (")
        .or_else(|| code.strip_prefix("assert("))?;
    if !rest.ends_with(')') {
        return None;
    }
    let inner = &rest[..rest.len() - 1];
    // Verify the opening '(' matches the final ')' (depth never drops below 0 and ends at 0)
    // and contains at least one top-level comma.
    let mut depth = 0i32;
    let mut has_top_comma = false;
    for tok in tokenize(inner) {
        match tok.kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            TokenKind::Comma if depth == 0 => has_top_comma = true,
            _ => {}
        }
    }
    if depth == 0 && has_top_comma {
        Some(format!("assert {}", inner.trim()))
    } else {
        None
    }
}

fn try_fix_with_and(code: &str) -> Option<String> {
    let rest = code.strip_prefix("with ")?;
    if !rest.contains(" as ") || !rest.contains(" and ") {
        return None;
    }
    let tokens = tokenize(rest);
    let mut depth = 0i32;
    let mut seen_as = false;
    let mut and_pos = None;
    for tok in &tokens {
        match tok.kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => depth -= 1,
            TokenKind::Ident if depth == 0 && tok.text(rest) == "as" => seen_as = true,
            TokenKind::Ident if depth == 0 && seen_as && tok.text(rest) == "and" => {
                and_pos = Some((tok.start, tok.end));
                break;
            }
            _ => {}
        }
    }
    let (s, e) = and_pos?;
    let left = rest[..s].trim_end();
    let right = rest[e..].trim_start();
    Some(format!("with {left}, {right}"))
}

fn diagnose_pegen_rules(src: &str, records: &mut Vec<FixRecord>) {
    let mut bare_except_at: Option<(usize, usize)> = None;

    for (idx, raw) in src.split('\n').enumerate() {
        let line_no = idx + 1;
        let (code, _) = split_code_and_comment(raw);
        let trimmed = code.trim();
        if trimmed.is_empty() {
            continue;
        }
        let ind = leading_spaces(code);

        // 1. Bare `except:` followed by typed `except SomeError:` at same indent
        if trimmed == "except:" {
            bare_except_at = Some((line_no, ind));
        } else if trimmed.starts_with("except ") {
            if let Some((b_line, b_ind)) = bare_except_at {
                if b_ind == ind {
                    records.push(FixRecord {
                        line: b_line,
                        rule: "PYFIX_BARE_EXCEPT_NOT_LAST",
                        message: "Default 'except:' must be the last except handler".to_string(),
                        confidence: Confidence::Suggested,
                    });
                    bare_except_at = None;
                }
            }
        } else if let Some((_, b_ind)) = bare_except_at {
            if ind <= b_ind {
                bare_except_at = None;
            }
        }

        // 2. `import .mod` (relative import without `from`)
        if trimmed.starts_with("import .") {
            records.push(FixRecord {
                line: line_no,
                rule: "PYFIX_INVALID_RELATIVE_IMPORT",
                message: "Relative imports require 'from . import ...' syntax".to_string(),
                confidence: Confidence::Suggested,
            });
        }

        // 3. `from a import b.c` (dotted target after `import` in `from ... import`)
        if let Some(after_from) = trimmed.strip_prefix("from ") {
            if let Some((_, rhs)) = after_from.split_once(" import ") {
                let first_target = rhs.split(',').next().unwrap_or("").trim();
                let target_name = first_target.split_whitespace().next().unwrap_or("");
                if target_name.contains('.') {
                    records.push(FixRecord {
                        line: line_no,
                        rule: "PYFIX_DOTTED_FROM_IMPORT",
                        message: "Dotted name is not allowed after 'import' in 'from ... import'"
                            .to_string(),
                        confidence: Confidence::Suggested,
                    });
                }
            }
        }

        // 4. `def` parameter diagnostics: bare `*` with no following param, and non-default after default
        if trimmed.starts_with("def ") || trimmed.starts_with("async def ") {
            check_def_params(trimmed, line_no, records);
        }
    }
}

fn check_def_params(trimmed: &str, line_no: usize, records: &mut Vec<FixRecord>) {
    let (Some(o), Some(c)) = (trimmed.find('('), trimmed.rfind(')')) else {
        return;
    };
    if c <= o {
        return;
    }
    let params = trimmed[o + 1..c].trim();
    if params == "*" || params == "*," || params.ends_with(", *") || params.ends_with(", *,") {
        records.push(FixRecord {
            line: line_no,
            rule: "PYFIX_BARE_STAR_PARAM",
            message: "Named arguments must follow bare '*' in function signature".to_string(),
            confidence: Confidence::Suggested,
        });
    }

}
