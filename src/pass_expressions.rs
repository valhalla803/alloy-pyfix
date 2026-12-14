//! Pass 4: Expression & container repairs inverting CPython `invalid_expression`,
//! `invalid_kvpair`, `invalid_comparison`, and `invalid_arguments` rules.
//!
//! Covers:
//! - Legacy/invalid `<>` comparison -> `!=`
//! - Accidental mobile spaces inside operators (`= =`, `! =`, `< =`, `> =`, `: =`)
//! - Missing comma between adjacent container elements (`[1 2 3]` -> `[1, 2, 3]`,
//!   `{"a": 1 "b": 2}` -> `{"a": 1, "b": 2}`) while preserving valid Python
//!   implicit string concatenation and comprehensions.

use crate::lexer::{Token, TokenKind, tokenize};
use crate::{Confidence, FixRecord};

#[derive(Debug, Clone)]
enum ExprEdit {
    Replace(usize, usize, &'static str, usize, &'static str, String),
    Insert(usize, &'static str, usize, &'static str, String),
}

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
    let mut current = fix_operators(input, records);
    current = fix_missing_commas(&current, records);
    current
}

fn fix_operators(src: &str, records: &mut Vec<FixRecord>) -> String {
    let tokens = tokenize(src);
    let mut edits: Vec<ExprEdit> = Vec::new();
    let mut i = 0usize;

    while i < tokens.len() {
        let tok = &tokens[i];
        if tok.kind == TokenKind::Op && tok.text(src) == "<>" {
            edits.push(ExprEdit::Replace(
                tok.start,
                tok.end,
                "!=",
                tok.line,
                "PYFIX_DIAMOND_OP",
                "Replaced '<>' with '!='".to_string(),
            ));
            i += 1;
            continue;
        }
        if i + 1 < tokens.len() {
            let next = &tokens[i + 1];
            if tok.line == next.line && only_spaces_between(src, tok.end, next.start) {
                if let Some(merged) = merge_split_operator(tok.text(src), next.text(src)) {
                    edits.push(ExprEdit::Replace(
                        tok.start,
                        next.end,
                        merged,
                        tok.line,
                        "PYFIX_SPLIT_OP",
                        format!("Merged split operator into '{merged}'"),
                    ));
                    i += 2;
                    continue;
                }
            }
        }
        i += 1;
    }

    apply_expr_edits(src, edits, records)
}

fn only_spaces_between(src: &str, end: usize, start: usize) -> bool {
    if start <= end || start > src.len() {
        return false;
    }
    src.as_bytes()[end..start].iter().all(|&b| b == b' ')
}

fn merge_split_operator(a: &str, b: &str) -> Option<&'static str> {
    match (a, b) {
        ("=", "=") => Some("=="),
        ("!", "=") => Some("!="),
        ("<", "=") => Some("<="),
        (">", "=") => Some(">="),
        (":", "=") => Some(":="),
        _ => None,
    }
}

fn fix_missing_commas(src: &str, records: &mut Vec<FixRecord>) -> String {
    let tokens = tokenize(src);
    let mut edits: Vec<ExprEdit> = Vec::new();
    let mut depth = 0i32;

    for i in 0..tokens.len() {
        match tokens[i].kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                depth = (depth - 1).max(0);
            }
            _ => {}
        }
        if depth <= 0 || i + 1 >= tokens.len() {
            continue;
        }
        let prev = &tokens[i];
        if matches!(prev.kind, TokenKind::Newline | TokenKind::Comment) {
            continue;
        }
        let mut j = i + 1;
        while j < tokens.len() && matches!(tokens[j].kind, TokenKind::Newline | TokenKind::Comment) {
            j += 1;
        }
        if j >= tokens.len() {
            continue;
        }
        let next = &tokens[j];
        if needs_comma_between(src, prev, next) {
            edits.push(ExprEdit::Insert(
                prev.end,
                ",",
                prev.line,
                "PYFIX_MISSING_COMMA",
                "Inserted missing ',' between items".to_string(),
            ));
        }
    }

    apply_expr_edits(src, edits, records)
}

fn needs_comma_between(src: &str, prev: &Token, next: &Token) -> bool {
    // Never touch valid implicit string concatenation (`"a" "b"`).
    if prev.kind == TokenKind::String && next.kind == TokenKind::String {
        return false;
    }
    // Never insert before a function call `foo(...)` or subscript `arr[...]`.
    if prev.kind == TokenKind::Ident && matches!(next.kind, TokenKind::LParen | TokenKind::LBracket) {
        return false;
    }
    // Never insert when either side is a Python keyword (e.g., comprehensions `x for x in xs`).
    if prev.kind == TokenKind::Ident && is_py_keyword(prev.text(src)) {
        return false;
    }
    if next.kind == TokenKind::Ident && is_py_keyword(next.text(src)) {
        return false;
    }

    let prev_is_value = matches!(
        prev.kind,
        TokenKind::Number
            | TokenKind::String
            | TokenKind::Ident
            | TokenKind::RParen
            | TokenKind::RBracket
            | TokenKind::RBrace
    );
    let next_is_value = matches!(
        next.kind,
        TokenKind::Number
            | TokenKind::String
            | TokenKind::Ident
            | TokenKind::LBracket
            | TokenKind::LBrace
    );
    prev_is_value && next_is_value
}

fn is_py_keyword(word: &str) -> bool {
    matches!(
        word,
        "and" | "as" | "assert" | "async" | "await" | "break" | "case" | "class"
            | "continue" | "def" | "del" | "elif" | "else" | "except" | "finally"
            | "for" | "from" | "global" | "if" | "import" | "in" | "is" | "lambda"
            | "match" | "nonlocal" | "not" | "or" | "pass" | "raise" | "return"
            | "try" | "while" | "with" | "yield"
    )
}

fn apply_expr_edits(src: &str, mut edits: Vec<ExprEdit>, records: &mut Vec<FixRecord>) -> String {
    if edits.is_empty() {
        return src.to_string();
    }
    edits.sort_by_key(|e| match e {
        ExprEdit::Replace(s, ..) => *s,
        ExprEdit::Insert(s, ..) => *s,
    });
    let mut out = String::with_capacity(src.len() + edits.len() * 2);
    let mut cursor = 0usize;
    for edit in edits {
        match edit {
            ExprEdit::Replace(start, end, repl, line, rule, msg) => {
                if start < cursor || end > src.len() {
                    continue;
                }
                out.push_str(&src[cursor..start]);
                out.push_str(repl);
                cursor = end;
                records.push(FixRecord {
                    line,
                    rule,
                    message: msg,
                    confidence: Confidence::High,
                });
            }
            ExprEdit::Insert(pos, ins, line, rule, msg) => {
                if pos < cursor || pos > src.len() {
                    continue;
                }
                out.push_str(&src[cursor..pos]);
                out.push_str(ins);
                cursor = pos;
                records.push(FixRecord {
                    line,
                    rule,
                    message: msg,
                    confidence: Confidence::High,
                });
            }
        }
    }
    out.push_str(&src[cursor..]);
    out
}
