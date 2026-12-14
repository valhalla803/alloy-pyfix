//! Pass (v0.8.0): Control-flow clause & punctuation repairs inverting CPython
//! `invalid_else_block`, `invalid_elif_stmt`, and simple-statement colon errors.
//!
//! Covers:
//! - `else <cond>:` -> `elif <cond>:` (condition accidentally placed on `else`)
//! - `elif:` (with no condition) -> `else:`
//! - Semicolon `;` instead of `:` at end of compound statement header (`if x > 0;` -> `if x > 0:`)
//! - Stray trailing `:` on simple statements (`pass:`, `break:`, `continue:`, `return x:`)

use crate::lexer::{TokenKind, leading_spaces, split_code_and_comment, tokenize};
use crate::{Confidence, FixRecord};

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
    let mut out_lines = Vec::new();
    let mut bracket_depth = 0i32;

    for (idx, raw_line) in input.split('\n').enumerate() {
        let line_no = idx + 1;
        let line = if bracket_depth == 0 {
            fix_block_line(raw_line, line_no, records)
        } else {
            raw_line.to_string()
        };
        bracket_depth = (bracket_depth + net_bracket_delta(&line)).max(0);
        out_lines.push(line);
    }

    out_lines.join("\n")
}

fn fix_block_line(raw_line: &str, line_no: usize, records: &mut Vec<FixRecord>) -> String {
    let (code_raw, comment) = split_code_and_comment(raw_line);
    let indent_len = leading_spaces(code_raw);
    let indent = &code_raw[..indent_len];
    let trimmed = code_raw[indent_len..].trim_end();
    if trimmed.is_empty() {
        return raw_line.to_string();
    }

    let mut code = trimmed.to_string();

    // 1. Compound header ending with `;` instead of `:` (`if x > 0;` -> `if x > 0:`)
    if code.ends_with(';') && starts_compound_header(&code) && !has_top_level_colon(&code) {
        code.pop();
        code = format!("{}:", code.trim_end());
        push_fix(
            records,
            line_no,
            "PYFIX_SEMICOLON_HEADER",
            "Replaced ';' with ':' at end of compound statement",
        );
    }

    // 2. `else <condition>:` (where `<condition>` is not `if ...`, handled by pass_statements) -> `elif <condition>:`
    if let Some(rest) = code.strip_prefix("else ") {
        let rest_trim = rest.trim();
        if !rest_trim.is_empty()
            && !rest_trim.starts_with(':')
            && !rest_trim.starts_with("if ")
            && !rest_trim.starts_with("if(")
        {
            code = format!("elif {rest_trim}");
            push_fix(
                records,
                line_no,
                "PYFIX_ELSE_WITH_COND",
                "Replaced 'else <cond>' with 'elif <cond>'",
            );
        }
    }

    // 3. `elif:` with no condition -> `else:`
    if code == "elif:" || code == "elif" {
        code = if code.ends_with(':') {
            "else:".to_string()
        } else {
            "else".to_string()
        };
        push_fix(
            records,
            line_no,
            "PYFIX_ELIF_NO_COND",
            "Replaced conditionless 'elif:' with 'else:'",
        );
    }

    // 4. Stray trailing `:` on simple statements (`pass:`, `break:`, `continue:`, `return ...:`)
    if code.ends_with(':') && starts_simple_no_colon_stmt(&code) {
        code.pop();
        code = code.trim_end().to_string();
        push_fix(
            records,
            line_no,
            "PYFIX_STRAY_STMT_COLON",
            "Removed stray ':' at end of simple statement",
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

fn starts_compound_header(code: &str) -> bool {
    let tokens = tokenize(code);
    let Some(first) = tokens.first() else {
        return false;
    };
    if first.kind != TokenKind::Ident {
        return false;
    }
    matches!(
        first.text(code),
        "if" | "elif" | "else" | "for" | "while" | "def" | "class" | "try" | "except"
            | "finally" | "with" | "async" | "match" | "case"
    )
}

fn starts_simple_no_colon_stmt(code: &str) -> bool {
    let body = code.trim_end_matches(':').trim();
    if matches!(body, "pass" | "break" | "continue" | "return") {
        return true;
    }
    body.starts_with("return ") && !body.contains("lambda")
}

fn has_top_level_colon(code: &str) -> bool {
    let mut depth = 0i32;
    for tok in tokenize(code) {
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

fn push_fix(records: &mut Vec<FixRecord>, line: usize, rule: &'static str, msg: &str) {
    records.push(FixRecord {
        line,
        rule,
        message: msg.to_string(),
        confidence: Confidence::High,
    });
}
