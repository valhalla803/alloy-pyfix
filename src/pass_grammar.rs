//! Pass: Extended CPython `Grammar/python.gram` `invalid_*` productions.
//!
//! Covers:
//! - `invalid_try_stmt`: `catch` -> `except`, `except Exc e:` -> `except Exc as e:`
//! - `invalid_for_stmt`: `for x = iter:` -> `for x in iter:`, `for (x in iter):` -> `for x in iter:`
//! - `invalid_class_def_raw`: `class Dog extends Animal:` -> `class Dog(Animal):`
//! - `invalid_with_stmt`: `with open("a") f:` -> `with open("a") as f:`
//! - `invalid_kvpair`: `{"a" = 1}` -> `{"a": 1}` (assign `=` directly inside `{...}`)
//! - `invalid_def_raw` (diagnostic): non-default parameter follows default parameter
//! - `invalid_fstring` (diagnostic): empty `{}` inside an f-string

use crate::lexer::{TokenKind, leading_spaces, split_code_and_comment, tokenize};
use crate::{Confidence, FixRecord};

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
    let mut current = fix_dict_equals(input, records);
    current = fix_extended_statements(&current, records);
    diagnose_ambiguous_grammar(&current, records);
    current
}

/// Replaces `=` with `:` when directly inside a `{...}` dict literal (not nested in `()`/`[]`).
fn fix_dict_equals(src: &str, records: &mut Vec<FixRecord>) -> String {
    let tokens = tokenize(src);
    let mut stack: Vec<TokenKind> = Vec::new();
    let mut positions: Vec<(usize, usize)> = Vec::new();

    for tok in &tokens {
        match tok.kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => stack.push(tok.kind),
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                stack.pop();
            }
            TokenKind::Assign if stack.last() == Some(&TokenKind::LBrace) => {
                positions.push((tok.start, tok.line));
            }
            _ => {}
        }
    }

    if positions.is_empty() {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len());
    let mut cursor = 0usize;
    for (pos, line) in positions {
        if pos < cursor || pos >= src.len() {
            continue;
        }
        let before = src[cursor..pos].trim_end_matches(' ');
        out.push_str(before);
        out.push(':');
        cursor = pos + 1;
        records.push(FixRecord {
            line,
            rule: "PYFIX_DICT_ASSIGN",
            message: "Replaced '=' with ':' in dictionary literal".to_string(),
            confidence: Confidence::High,
        });
    }
    out.push_str(&src[cursor..]);
    out
}

fn fix_extended_statements(input: &str, records: &mut Vec<FixRecord>) -> String {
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

        // 1. `catch ...` -> `except ...`
        if code == "catch" || code == "catch:" {
            code = code.replacen("catch", "except", 1);
            push_fix(records, line_no, "PYFIX_CATCH_EXCEPT", "Replaced 'catch' with 'except'");
        } else if let Some(rest) = code.strip_prefix("catch ") {
            code = format!("except {rest}");
            push_fix(records, line_no, "PYFIX_CATCH_EXCEPT", "Replaced 'catch' with 'except'");
        }

        // 2. `except ExcType err:` -> `except ExcType as err:`
        if let Some(fixed) = try_fix_except_missing_as(&code) {
            code = fixed;
            push_fix(
                records,
                line_no,
                "PYFIX_EXCEPT_AS",
                "Inserted missing 'as' in except clause",
            );
        }

        // 3. `class Sub extends Base:` -> `class Sub(Base):`
        if let Some(fixed) = try_fix_class_extends(&code) {
            code = fixed;
            push_fix(
                records,
                line_no,
                "PYFIX_CLASS_EXTENDS",
                "Converted 'class A extends B' to 'class A(B)'",
            );
        }

        // 4. `for (x in xs):` -> `for x in xs:` and `for x = xs:` -> `for x in xs:`
        if let Some(fixed) = try_fix_for_header(&code) {
            code = fixed;
            push_fix(records, line_no, "PYFIX_FOR_HEADER", "Repaired 'for' loop header");
        }

        // 5. `with expr() f:` -> `with expr() as f:`
        if let Some(fixed) = try_fix_with_missing_as(&code) {
            code = fixed;
            push_fix(
                records,
                line_no,
                "PYFIX_WITH_AS",
                "Inserted missing 'as' in 'with' statement",
            );
        }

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

fn try_fix_except_missing_as(code: &str) -> Option<String> {
    let rest = code.strip_prefix("except ")?;
    let has_colon = rest.ends_with(':');
    let body = rest.trim_end_matches(':').trim();
    let tokens = tokenize(body);
    if tokens.len() == 2
        && tokens[0].kind == TokenKind::Ident
        && tokens[1].kind == TokenKind::Ident
        && tokens[1].text(body) != "as"
    {
        let colon = if has_colon { ":" } else { "" };
        return Some(format!(
            "except {} as {}{}",
            tokens[0].text(body),
            tokens[1].text(body),
            colon
        ));
    }
    None
}

fn try_fix_class_extends(code: &str) -> Option<String> {
    let rest = code.strip_prefix("class ")?;
    let has_colon = rest.ends_with(':');
    let body = rest.trim_end_matches(':').trim();
    let tokens = tokenize(body);
    if tokens.len() == 3
        && tokens[0].kind == TokenKind::Ident
        && tokens[1].text(body) == "extends"
        && tokens[2].kind == TokenKind::Ident
    {
        let colon = if has_colon { ":" } else { "" };
        return Some(format!(
            "class {}({}){}",
            tokens[0].text(body),
            tokens[2].text(body),
            colon
        ));
    }
    None
}

fn try_fix_for_header(code: &str) -> Option<String> {
    let rest = code.strip_prefix("for ")?;
    let has_colon = rest.ends_with(':');
    let body = rest.trim_end_matches(':').trim();
    let colon = if has_colon { ":" } else { "" };

    // `for (x in items):` -> `for x in items:`
    if body.starts_with('(') && body.ends_with(')') && body.contains(" in ") {
        let inner = body[1..body.len() - 1].trim();
        return Some(format!("for {inner}{colon}"));
    }

    // `for x = range(10):` -> `for x in range(10):`
    let tokens = tokenize(body);
    if tokens.len() >= 3
        && tokens[0].kind == TokenKind::Ident
        && tokens[1].kind == TokenKind::Assign
    {
        let rhs = body[tokens[1].end..].trim();
        return Some(format!("for {} in {rhs}{colon}", tokens[0].text(body)));
    }
    None
}

fn try_fix_with_missing_as(code: &str) -> Option<String> {
    let rest = code.strip_prefix("with ")?;
    let has_colon = rest.ends_with(':');
    let body = rest.trim_end_matches(':').trim();
    let tokens = tokenize(body);
    if tokens.len() >= 2 {
        let last = &tokens[tokens.len() - 1];
        let prev = &tokens[tokens.len() - 2];
        if last.kind == TokenKind::Ident
            && prev.kind == TokenKind::RParen
            && last.text(body) != "as"
        {
            let expr = body[..prev.end].trim();
            let colon = if has_colon { ":" } else { "" };
            return Some(format!("with {expr} as {}{colon}", last.text(body)));
        }
    }
    None
}

/// Emits non-mutating `Suggested` diagnostics for ambiguous CPython syntax errors.
fn diagnose_ambiguous_grammar(src: &str, records: &mut Vec<FixRecord>) {
    for (idx, line) in src.split('\n').enumerate() {
        let line_no = idx + 1;
        let (code, _) = split_code_and_comment(line);
        let trimmed = code.trim();

        // Detect `def f(a=1, b):` (non-default parameter after default parameter).
        if let Some(params) = extract_def_params(trimmed) {
            if has_non_default_after_default(params) {
                records.push(FixRecord {
                    line: line_no,
                    rule: "PYFIX_DEFAULT_PARAM_ORDER",
                    message: "Parameter without default follows parameter with default".to_string(),
                    confidence: Confidence::Suggested,
                });
            }
        }

        // Detect empty `{}` inside f-string tokens.
        for tok in tokenize(code) {
            if tok.kind == TokenKind::String {
                let text = tok.text(code);
                let is_fstr = text.starts_with("f\"")
                    || text.starts_with("f'")
                    || text.starts_with("F\"")
                    || text.starts_with("F'")
                    || text.starts_with("rf\"")
                    || text.starts_with("fr\"");
                if is_fstr && text.contains("{}") {
                    records.push(FixRecord {
                        line: line_no,
                        rule: "PYFIX_EMPTY_FSTRING_EXPR",
                        message: "f-string contains an empty '{}' expression".to_string(),
                        confidence: Confidence::Suggested,
                    });
                }
            }
        }
    }
}

fn extract_def_params(trimmed: &str) -> Option<&str> {
    let rest = trimmed
        .strip_prefix("async def ")
        .or_else(|| trimmed.strip_prefix("def "))?;
    let open = rest.find('(')?;
    let close = rest.rfind(')')?;
    if close > open {
        Some(&rest[open + 1..close])
    } else {
        None
    }
}

fn has_non_default_after_default(params: &str) -> bool {
    let mut seen_default = false;
    let mut depth = 0i32;
    let mut seg_start = 0usize;
    let bytes = params.as_bytes();
    for i in 0..=bytes.len() {
        let at_end = i == bytes.len();
        if !at_end {
            match bytes[i] {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth -= 1,
                _ => {}
            }
        }
        if at_end || (depth == 0 && bytes[i] == b',') {
            let part = params[seg_start..i].trim();
            seg_start = i + 1;
            if part.is_empty() || part == "/" || part.starts_with('*') {
                if part.starts_with('*') {
                    seen_default = false;
                }
                continue;
            }
            if part.contains('=') {
                seen_default = true;
            } else if seen_default {
                return true;
            }
        }
    }
    false
}

fn push_fix(records: &mut Vec<FixRecord>, line: usize, rule: &'static str, msg: &str) {
    records.push(FixRecord {
        line,
        rule,
        message: msg.to_string(),
        confidence: Confidence::High,
    });
}
