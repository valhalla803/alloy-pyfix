//! Pass (v0.5.0): Function calls, arguments, slices, and duplicate commas.
//!
//! Inverts CPython `Grammar/python.gram` `invalid_arguments`, `invalid_kwarg`, and slice rules:
//! - Double commas `[1,, 2]` / `foo(a,, b)` -> `[1, 2]` / `foo(a, b)`
//! - Rust/Ruby range syntax inside subscript `arr[1..5]` -> `arr[1:5]`
//! - Colon instead of `=` in call keyword arguments `foo(a: 1, b: 2)` -> `foo(a=1, b=2)`
//! - Unparenthesized generator expression with other args `sum(x for x in xs, 0)` -> `sum((x for x in xs), 0)`
//! - Diagnostics (`Suggested`): positional argument after keyword argument, duplicate keyword arg

use std::collections::HashSet;

use crate::lexer::{Token, TokenKind, tokenize};
use crate::{Confidence, FixRecord};

#[derive(Debug, Clone)]
enum CallEdit {
    Replace(usize, usize, String, usize, &'static str, String),
}

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
    let mut current = fix_double_commas_and_ranges(input, records);
    current = fix_call_colon_kwargs(&current, records);
    current = fix_unparenthesized_genexpr(&current, records);
    diagnose_call_arguments(&current, records);
    current
}

fn fix_double_commas_and_ranges(src: &str, records: &mut Vec<FixRecord>) -> String {
    let tokens = tokenize(src);
    let mut edits: Vec<CallEdit> = Vec::new();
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
            TokenKind::Comma => {
                if i + 1 < tokens.len()
                    && tokens[i + 1].kind == TokenKind::Comma
                    && tokens[i].line == tokens[i + 1].line
                {
                    edits.push(CallEdit::Replace(
                        tokens[i].start,
                        tokens[i + 1].end,
                        ",".to_string(),
                        tokens[i].line,
                        "PYFIX_DOUBLE_COMMA",
                        "Removed duplicate ','".to_string(),
                    ));
                    i += 2;
                    continue;
                }
            }
            TokenKind::Op if stack.last() == Some(&TokenKind::LBracket) => {
                // `arr[1..5]` -> `arr[1:5]` (two adjacent `.` tokens inside `[...]`)
                if tokens[i].text(src) == "."
                    && i + 1 < tokens.len()
                    && tokens[i + 1].text(src) == "."
                    && tokens[i].end == tokens[i + 1].start
                    && !(i + 2 < tokens.len()
                        && tokens[i + 2].text(src) == "."
                        && tokens[i + 1].end == tokens[i + 2].start)
                {
                    edits.push(CallEdit::Replace(
                        tokens[i].start,
                        tokens[i + 1].end,
                        ":".to_string(),
                        tokens[i].line,
                        "PYFIX_SLICE_DOTDOT",
                        "Replaced '..' range with Python ':' slice".to_string(),
                    ));
                    i += 2;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }

    apply_call_edits(src, edits, records)
}

/// Fixes `foo(a: 1, b: 2)` -> `foo(a=1, b=2)` inside function calls, never touching `def` or `lambda`.
fn fix_call_colon_kwargs(src: &str, records: &mut Vec<FixRecord>) -> String {
    let tokens = tokenize(src);
    let mut edits: Vec<CallEdit> = Vec::new();
    let mut stack: Vec<(TokenKind, bool)> = Vec::new(); // (kind, is_call_paren)

    for i in 0..tokens.len() {
        match tokens[i].kind {
            TokenKind::LParen => {
                let is_call = is_function_call_paren(src, &tokens, i);
                stack.push((TokenKind::LParen, is_call));
            }
            TokenKind::LBracket | TokenKind::LBrace => stack.push((tokens[i].kind, false)),
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                stack.pop();
            }
            TokenKind::Colon => {
                if stack.last() == Some(&(TokenKind::LParen, true)) && i >= 2 {
                    let prev = &tokens[i - 1];
                    let before_prev = &tokens[i - 2];
                    let in_lambda = line_has_lambda_before(src, &tokens, i);
                    if !in_lambda
                        && prev.kind == TokenKind::Ident
                        && matches!(before_prev.kind, TokenKind::LParen | TokenKind::Comma)
                    {
                        let end = if src.as_bytes().get(tokens[i].end) == Some(&b' ') {
                            tokens[i].end + 1
                        } else {
                            tokens[i].end
                        };
                        edits.push(CallEdit::Replace(
                            tokens[i].start,
                            end,
                            "=".to_string(),
                            tokens[i].line,
                            "PYFIX_CALL_COLON_KWARG",
                            "Replaced ':' with '=' in keyword argument".to_string(),
                        ));
                    }
                }
            }
            _ => {}
        }
    }

    apply_call_edits(src, edits, records)
}

fn is_function_call_paren(src: &str, tokens: &[Token], lparen_idx: usize) -> bool {
    if lparen_idx == 0 {
        return false;
    }
    let prev = &tokens[lparen_idx - 1];
    if prev.kind != TokenKind::Ident {
        return false;
    }
    let name = prev.text(src);
    if matches!(name, "if" | "elif" | "while" | "for" | "return" | "yield" | "assert" | "del") {
        return false;
    }
    // Check if this line starts with `def`, `async def`, or `class`.
    let line = prev.line;
    for tok in tokens[..lparen_idx].iter().rev() {
        if tok.line != line {
            break;
        }
        if tok.kind == TokenKind::Ident && matches!(tok.text(src), "def" | "class") {
            return false;
        }
    }
    true
}

fn line_has_lambda_before(src: &str, tokens: &[Token], idx: usize) -> bool {
    let line = tokens[idx].line;
    for tok in tokens[..idx].iter().rev() {
        if tok.line != line {
            break;
        }
        if tok.kind == TokenKind::Ident && tok.text(src) == "lambda" {
            return true;
        }
    }
    false
}

/// Inverts CPython `invalid_arguments`: `sum(x for x in xs, 0)` -> `sum((x for x in xs), 0)`.
fn fix_unparenthesized_genexpr(src: &str, records: &mut Vec<FixRecord>) -> String {
    let tokens = tokenize(src);
    let mut edits: Vec<CallEdit> = Vec::new();

    for i in 0..tokens.len() {
        if tokens[i].kind != TokenKind::LParen || !is_function_call_paren(src, &tokens, i) {
            continue;
        }
        let mut depth = 1i32;
        let mut arg_start = i + 1;
        let mut has_for = false;
        let mut has_comma = false;
        let mut gen_range: Option<(usize, usize)> = None;
        let mut j = i + 1;

        while j < tokens.len() && depth > 0 {
            match tokens[j].kind {
                TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
                TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                    depth -= 1;
                    if depth == 0 && has_for && has_comma && j > arg_start && gen_range.is_none() {
                        gen_range = Some((tokens[arg_start].start, tokens[j - 1].end));
                    }
                }
                TokenKind::Ident if depth == 1 && tokens[j].text(src) == "for" => {
                    has_for = true;
                }
                TokenKind::Comma if depth == 1 => {
                    has_comma = true;
                    if has_for && j > arg_start && gen_range.is_none() {
                        gen_range = Some((tokens[arg_start].start, tokens[j - 1].end));
                    }
                    has_for = false;
                    arg_start = j + 1;
                }
                _ => {}
            }
            j += 1;
        }

        if let Some((start, end)) = gen_range {
            if start < end && end <= src.len() {
                let inner = src[start..end].trim();
                edits.push(CallEdit::Replace(
                    start,
                    end,
                    format!("({inner})"),
                    tokens[i].line,
                    "PYFIX_GENEXPR_PARENS",
                    "Parenthesized generator expression in function call".to_string(),
                ));
            }
        }
    }

    apply_call_edits(src, edits, records)
}

/// Diagnoses positional argument after keyword argument and duplicate keyword arguments.
fn diagnose_call_arguments(src: &str, records: &mut Vec<FixRecord>) {
    let tokens = tokenize(src);
    for i in 0..tokens.len() {
        if tokens[i].kind != TokenKind::LParen || !is_function_call_paren(src, &tokens, i) {
            continue;
        }
        let mut depth = 1i32;
        let mut seen_kw = false;
        let mut kw_names: HashSet<&str> = HashSet::new();
        let mut arg_tokens: Vec<&Token> = Vec::new();
        let mut j = i + 1;

        while j < tokens.len() && depth > 0 {
            let tok = &tokens[j];
            match tok.kind {
                TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => {
                    depth += 1;
                    if depth == 2 {
                        arg_tokens.push(tok);
                    }
                }
                TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        check_arg_slice(src, &arg_tokens, &mut seen_kw, &mut kw_names, records);
                    }
                }
                TokenKind::Comma if depth == 1 => {
                    check_arg_slice(src, &arg_tokens, &mut seen_kw, &mut kw_names, records);
                    arg_tokens.clear();
                }
                _ if depth == 1 && !matches!(tok.kind, TokenKind::Newline | TokenKind::Comment) => {
                    arg_tokens.push(tok);
                }
                _ => {}
            }
            j += 1;
        }
    }
}

fn check_arg_slice<'a>(
    src: &'a str,
    arg: &[&Token],
    seen_kw: &mut bool,
    kw_names: &mut HashSet<&'a str>,
    records: &mut Vec<FixRecord>,
) {
    if arg.is_empty() {
        return;
    }
    let is_kw = arg.len() >= 2 && arg[0].kind == TokenKind::Ident && arg[1].kind == TokenKind::Assign;
    let is_star = arg[0].kind == TokenKind::Op && matches!(arg[0].text(src), "*" | "**");
    if is_kw {
        *seen_kw = true;
        let name = arg[0].text(src);
        if !kw_names.insert(name) {
            records.push(FixRecord {
                line: arg[0].line,
                rule: "PYFIX_DUPLICATE_KWARG",
                message: format!("Duplicate keyword argument '{name}'"),
                confidence: Confidence::Suggested,
            });
        }
    } else if *seen_kw && !is_star {
        records.push(FixRecord {
            line: arg[0].line,
            rule: "PYFIX_POS_AFTER_KW",
            message: "Positional argument follows keyword argument".to_string(),
            confidence: Confidence::Suggested,
        });
    }
}

fn apply_call_edits(src: &str, mut edits: Vec<CallEdit>, records: &mut Vec<FixRecord>) -> String {
    if edits.is_empty() {
        return src.to_string();
    }
    edits.sort_by_key(|CallEdit::Replace(s, ..)| *s);
    let mut out = String::with_capacity(src.len() + 16);
    let mut cursor = 0usize;
    for CallEdit::Replace(start, end, repl, line, rule, msg) in edits {
        if start < cursor || end > src.len() {
            continue;
        }
        out.push_str(&src[cursor..start]);
        out.push_str(&repl);
        cursor = end;
        records.push(FixRecord {
            line,
            rule,
            message: msg,
            confidence: Confidence::High,
        });
    }
    out.push_str(&src[cursor..]);
    out
}
