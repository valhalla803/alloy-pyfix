//! Pass 3: Statement repairs inverting CPython `Grammar/python.gram` `invalid_*` rules.
//!
//! Covers:
//! - `else if` / `elseif` -> `elif`
//! - `invalid_def_raw`: `def foo:` -> `def foo():`
//! - `invalid_if_stmt` / `elif` / `while` / `for` / `def` / `class` / `try` / `except` /
//!   `finally` / `with` / `match` / `case`: missing trailing `:`
//! - `invalid_if_stmt` / `elif` / `while`: `=` instead of `==` in condition
//! - `invalid_import_from`: `import x from y` -> `from y import x`
//! - `invalid_print`: `print expr` -> `print(expr)`
//! - `invalid_except_block`: `except A, B:` -> `except (A, B):`

use crate::lexer::{TokenKind, leading_spaces, split_code_and_comment, tokenize};
use crate::{Confidence, FixRecord};

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
    let mut out_lines: Vec<String> = Vec::new();
    let mut bracket_depth: i32 = 0;

    for (idx, raw_line) in input.split('\n').enumerate() {
        let line_no = idx + 1;
        let line = if bracket_depth == 0 {
            fix_statement_line(raw_line, line_no, records)
        } else {
            raw_line.to_string()
        };
        bracket_depth = (bracket_depth + net_bracket_delta(&line)).max(0);
        out_lines.push(line);
    }

    out_lines.join("\n")
}

fn fix_statement_line(raw_line: &str, line_no: usize, records: &mut Vec<FixRecord>) -> String {
    let (code_raw, comment) = split_code_and_comment(raw_line);
    let indent_len = leading_spaces(code_raw);
    let indent = &code_raw[..indent_len];
    let trimmed = code_raw[indent_len..].trim_end();
    if trimmed.is_empty() {
        return raw_line.to_string();
    }

    let mut code = trimmed.to_string();

    // 1. `else if <cond>` or `elseif <cond>` -> `elif <cond>`
    if let Some(rest) = strip_prefix_word(&code, "else if") {
        code = format!("elif{rest}");
        push_fix(records, line_no, "PYFIX_ELSE_IF", "Replaced 'else if' with 'elif'");
    } else if let Some(rest) = strip_prefix_word(&code, "elseif") {
        code = format!("elif{rest}");
        push_fix(records, line_no, "PYFIX_ELSEIF", "Replaced 'elseif' with 'elif'");
    }

    // 2. `import a, b from mod` -> `from mod import a, b` (CPython invalid_import_from)
    if let Some(fixed_imp) = try_fix_reversed_import(&code) {
        code = fixed_imp;
        push_fix(
            records,
            line_no,
            "PYFIX_REVERSED_IMPORT",
            "Reordered 'import ... from ...' to 'from ... import ...'",
        );
    }

    // 3. Python 2 `print expr` -> `print(expr)` (CPython invalid_print)
    if let Some(fixed_print) = try_fix_print_stmt(&code) {
        code = fixed_print;
        push_fix(
            records,
            line_no,
            "PYFIX_PRINT_PARENS",
            "Added missing parentheses to print(...)",
        );
    }

    // 4. `def name:` or `async def name:` missing `()` (CPython invalid_def_raw)
    if let Some(fixed_def) = try_fix_def_missing_parens(&code) {
        code = fixed_def;
        push_fix(
            records,
            line_no,
            "PYFIX_DEF_PARENS",
            "Added missing '()' to function definition",
        );
    }

    // 5. `except ErrA, ErrB:` -> `except (ErrA, ErrB):` (CPython invalid_except_block)
    if let Some(fixed_exc) = try_fix_except_tuple(&code) {
        code = fixed_exc;
        push_fix(
            records,
            line_no,
            "PYFIX_EXCEPT_TUPLE",
            "Wrapped multiple exception types in parentheses",
        );
    }

    // 6. `=` instead of `==` in `if` / `elif` / `while` condition
    if starts_condition_header(&code) {
        if let Some(fixed_eq) = try_fix_assign_in_condition(&code) {
            code = fixed_eq;
            push_fix(
                records,
                line_no,
                "PYFIX_ASSIGN_IN_COND",
                "Replaced '=' with '==' in condition",
            );
        }
    }

    // 7. Missing trailing `:` on compound statement headers (when balanced on this line)
    if needs_trailing_colon(&code) {
        code.push(':');
        push_fix(
            records,
            line_no,
            "PYFIX_MISSING_COLON",
            "Added missing ':' at end of compound statement",
        );
    }

    if code == trimmed {
        raw_line.to_string()
    } else if comment.is_empty() {
        format!("{indent}{code}")
    } else {
        let gap = if code_raw.ends_with(' ') { " " } else { "  " };
        format!("{indent}{code}{gap}{comment}")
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

fn strip_prefix_word<'a>(code: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = code.strip_prefix(prefix)?;
    match rest.as_bytes().first() {
        Some(b' ') | Some(b'(') | Some(b':') => Some(rest),
        _ => None,
    }
}

fn try_fix_reversed_import(code: &str) -> Option<String> {
    let rest = code.strip_prefix("import ")?;
    let tokens = tokenize(rest);
    let from_tok = tokens
        .iter()
        .find(|t| t.kind == TokenKind::Ident && t.text(rest) == "from")?;
    let names = rest[..from_tok.start].trim();
    let module = rest[from_tok.end..].trim();
    if names.is_empty() || module.is_empty() {
        return None;
    }
    Some(format!("from {module} import {names}"))
}

fn try_fix_print_stmt(code: &str) -> Option<String> {
    let rest = code.strip_prefix("print ")?;
    let trimmed = rest.trim();
    if trimmed.is_empty() || trimmed.starts_with('(') || trimmed.starts_with('=') {
        return None;
    }
    // Avoid transforming expressions like `print + 1` or `print == x`.
    if let Some(first) = trimmed.as_bytes().first() {
        if matches!(first, b'+' | b'-' | b'*' | b'/' | b'=' | b'!' | b'<' | b'>' | b'.') {
            return None;
        }
    }
    let first_word = trimmed.split_whitespace().next().unwrap_or("");
    if matches!(first_word, "in" | "is" | "and" | "or" | "if" | "else" | "for") {
        return None;
    }
    Some(format!("print({trimmed})"))
}

fn try_fix_def_missing_parens(code: &str) -> Option<String> {
    let (prefix, rest) = if let Some(r) = code.strip_prefix("async def ") {
        ("async def ", r)
    } else if let Some(r) = code.strip_prefix("def ") {
        ("def ", r)
    } else {
        return None;
    };
    if rest.contains('(') {
        return None;
    }
    let has_colon = rest.ends_with(':');
    let name = rest.trim_end_matches(':').trim();
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return None;
    }
    if has_colon {
        Some(format!("{prefix}{name}():"))
    } else {
        Some(format!("{prefix}{name}()"))
    }
}

fn try_fix_except_tuple(code: &str) -> Option<String> {
    let rest = code.strip_prefix("except ")?;
    let trimmed = rest.trim_end_matches(':').trim();
    if trimmed.is_empty() || trimmed.starts_with('(') || !trimmed.contains(',') {
        return None;
    }
    // Keep `as err` outside the tuple if present.
    let (types_part, as_part) = if let Some(pos) = trimmed.find(" as ") {
        (trimmed[..pos].trim(), &trimmed[pos..])
    } else {
        (trimmed, "")
    };
    let colon = if code.ends_with(':') { ":" } else { "" };
    Some(format!("except ({types_part}){as_part}{colon}"))
}

fn starts_condition_header(code: &str) -> bool {
    strip_prefix_word(code, "if").is_some()
        || strip_prefix_word(code, "elif").is_some()
        || strip_prefix_word(code, "while").is_some()
}

fn try_fix_assign_in_condition(code: &str) -> Option<String> {
    let tokens = tokenize(code);
    let mut depth = 0i32;
    let mut fix_positions = Vec::new();
    for tok in &tokens {
        match tok.kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => depth -= 1,
            TokenKind::Colon if depth == 0 => break,
            TokenKind::Assign if depth == 0 => fix_positions.push(tok.start),
            _ => {}
        }
    }
    if fix_positions.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(code.len() + fix_positions.len());
    let mut cursor = 0usize;
    for pos in fix_positions {
        out.push_str(&code[cursor..pos]);
        out.push_str("==");
        cursor = pos + 1;
    }
    out.push_str(&code[cursor..]);
    Some(out)
}

fn needs_trailing_colon(code: &str) -> bool {
    if code.ends_with(':') || code.ends_with('\\') || net_bracket_delta(code) != 0 {
        return false;
    }
    let tokens = tokenize(code);
    let Some(first) = tokens.first() else {
        return false;
    };
    if first.kind != TokenKind::Ident {
        return false;
    }
    let word = first.text(code);
    match word {
        "else" | "try" | "finally" => tokens.len() == 1,
        "if" | "elif" | "while" | "for" | "def" | "class" | "except" | "with" | "match" | "case" => {
            // Do not treat inline ternary `x if y else z` (starts with x, not if) or
            // single-line header that already has a colon followed by body (`if x: pass`).
            !has_top_level_colon(&tokens)
        }
        "async" => {
            let second = tokens.get(1).map(|t| t.text(code)).unwrap_or("");
            matches!(second, "def" | "for" | "with") && !has_top_level_colon(&tokens)
        }
        _ => false,
    }
}

fn has_top_level_colon(tokens: &[crate::lexer::Token]) -> bool {
    let mut depth = 0i32;
    for tok in tokens {
        match tok.kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => depth -= 1,
            TokenKind::Colon if depth == 0 => return true,
            _ => {}
        }
    }
    false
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
