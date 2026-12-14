//! Pass: Deep CPython `Grammar/python.gram` & `compile.c` `invalid_*` inversions.
//!
//! Covers:
//! - `invalid_comprehension`: `[x, y for x, y in pairs]` -> `[(x, y) for x, y in pairs]`
//! - `invalid_lambda_def`: `lambda (x, y): ...` -> `lambda x, y: ...` and `lambda x => ...` -> `lambda x: ...`
//! - `invalid_print` (`exec`): `exec "x = 1"` -> `exec("x = 1")`
//! - `invalid_import_from_targets`: `from os import path sep` -> `from os import path, sep`, `import os sys` -> `import os, sys`
//! - `invalid_global_stmt` / `nonlocal` / `del`: `global a b` -> `global a, b`
//! - `invalid_assignment`: bare top-level walrus `x := 1` -> `x = 1`
//! - `invalid_match_stmt`: `switch x:` -> `match x:`, `default:` -> `case _:`
//! - `invalid_kvpair`: missing dict value `{"a":, "b": 2}` -> `{"a": None, "b": 2}`
//! - Diagnostics (`Suggested`): `try:` without `except`/`finally`, `return`/`break`/`continue` at top level

use crate::lexer::{TokenKind, leading_spaces, split_code_and_comment, tokenize};
use crate::{Confidence, FixRecord};

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
    let mut current = fix_unparenthesized_comp_tuple(input, records);
    current = fix_missing_dict_values(&current, records);
    current = fix_line_cpython_rules(&current, records);
    diagnose_structural_errors(&current, records);
    current
}

/// Inverts CPython `invalid_comprehension`: `[x, y for x, y in pairs]` -> `[(x, y) for x, y in pairs]`.
fn fix_unparenthesized_comp_tuple(src: &str, records: &mut Vec<FixRecord>) -> String {
    let tokens = tokenize(src);
    let mut edits: Vec<(usize, usize, usize)> = Vec::new(); // (wrap_start, wrap_end, line)

    let mut i = 0usize;
    while i < tokens.len() {
        if matches!(tokens[i].kind, TokenKind::LBracket | TokenKind::LBrace) {
            let open_idx = i;
            let mut depth = 1i32;
            let mut comma_seen = false;
            let mut colon_seen = false;
            let mut for_idx = None;
            let mut j = i + 1;
            while j < tokens.len() && depth > 0 {
                match tokens[j].kind {
                    TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
                    TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => depth -= 1,
                    TokenKind::Comma if depth == 1 => comma_seen = true,
                    TokenKind::Colon if depth == 1 => colon_seen = true,
                    TokenKind::Ident if depth == 1 && tokens[j].text(src) == "for" => {
                        for_idx = Some(j);
                        break;
                    }
                    _ => {}
                }
                j += 1;
            }
            if let Some(f_idx) = for_idx {
                if comma_seen && !colon_seen && f_idx > open_idx + 1 {
                    let first_elem = tokens[open_idx + 1].start;
                    let last_elem = tokens[f_idx - 1].end;
                    edits.push((first_elem, last_elem, tokens[open_idx].line));
                }
            }
        }
        i += 1;
    }

    if edits.is_empty() {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len() + edits.len() * 2);
    let mut cursor = 0usize;
    for (start, end, line) in edits {
        if start < cursor || end > src.len() || start >= end {
            continue;
        }
        out.push_str(&src[cursor..start]);
        out.push('(');
        out.push_str(src[start..end].trim());
        out.push(')');
        cursor = end;
        push_fix(
            records,
            line,
            "PYFIX_COMP_TUPLE",
            "Wrapped unparenthesized tuple in comprehension target",
        );
    }
    out.push_str(&src[cursor..]);
    out
}

/// Inverts CPython `invalid_kvpair`: `{"a":, "b": 2}` -> `{"a": None, "b": 2}`.
fn fix_missing_dict_values(src: &str, records: &mut Vec<FixRecord>) -> String {
    let tokens = tokenize(src);
    let mut stack: Vec<TokenKind> = Vec::new();
    let mut inserts: Vec<(usize, usize)> = Vec::new();

    for i in 0..tokens.len() {
        match tokens[i].kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => {
                stack.push(tokens[i].kind);
            }
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                stack.pop();
            }
            TokenKind::Colon if stack.last() == Some(&TokenKind::LBrace) => {
                let mut j = i + 1;
                while j < tokens.len() && tokens[j].kind == TokenKind::Newline {
                    j += 1;
                }
                if let Some(next) = tokens.get(j) {
                    if matches!(next.kind, TokenKind::Comma | TokenKind::RBrace) {
                        inserts.push((tokens[i].end, tokens[i].line));
                    }
                }
            }
            _ => {}
        }
    }

    if inserts.is_empty() {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len() + inserts.len() * 5);
    let mut cursor = 0usize;
    for (pos, line) in inserts {
        if pos < cursor || pos > src.len() {
            continue;
        }
        out.push_str(&src[cursor..pos]);
        out.push_str(" None");
        cursor = pos;
        push_fix(
            records,
            line,
            "PYFIX_DICT_MISSING_VAL",
            "Inserted 'None' after dictionary key and ':'",
        );
    }
    out.push_str(&src[cursor..]);
    out
}
fn fix_line_cpython_rules(input: &str, records: &mut Vec<FixRecord>) -> String {
    let mut out_lines = Vec::new();
    let mut in_match_indent: Option<usize> = None;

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

        if let Some(m_ind) = in_match_indent {
            if indent_len <= m_ind {
                in_match_indent = None;
            }
        }

        let mut code = trimmed.to_string();

        // 1. `switch expr:` -> `match expr:` and `default:` -> `case _:`
        if let Some(rest) = code.strip_prefix("switch ") {
            code = format!("match {rest}");
            in_match_indent = Some(indent_len);
            push_fix(records, line_no, "PYFIX_SWITCH_MATCH", "Replaced 'switch' with 'match'");
        } else if code.starts_with("match ") {
            in_match_indent = Some(indent_len);
        } else if in_match_indent.is_some() && (code == "default:" || code == "default") {
            code = if code.ends_with(':') {
                "case _:".to_string()
            } else {
                "case _".to_string()
            };
            push_fix(records, line_no, "PYFIX_DEFAULT_CASE", "Replaced 'default' with 'case _'");
        }

        // 2. Python 2 `exec "code"` -> `exec("code")`
        if let Some(fixed) = try_fix_exec_stmt(&code) {
            code = fixed;
            push_fix(records, line_no, "PYFIX_EXEC_PARENS", "Added missing parentheses to exec(...)");
        }

        // 3. `lambda (x, y):` -> `lambda x, y:` and `lambda x => expr` -> `lambda x: expr`
        if let Some(fixed) = try_fix_lambda(&code) {
            code = fixed;
            push_fix(records, line_no, "PYFIX_LAMBDA_SYNTAX", "Repaired lambda parameter syntax");
        }

        // 4. Bare top-level walrus `x := 1` -> `x = 1`
        if let Some(fixed) = try_fix_bare_walrus(&code) {
            code = fixed;
            push_fix(
                records,
                line_no,
                "PYFIX_BARE_WALRUS",
                "Replaced top-level ':=' with '='",
            );
        }

        // 5. Missing commas in `import os sys`, `from os import a b`, `global a b`, `nonlocal a b`, `del a b`
        if let Some(fixed) = try_fix_missing_keyword_list_commas(&code) {
            code = fixed;
            push_fix(
                records,
                line_no,
                "PYFIX_LIST_STMT_COMMA",
                "Inserted missing ',' between names in statement",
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
fn try_fix_exec_stmt(code: &str) -> Option<String> {
    let rest = code.strip_prefix("exec ")?;
    let trimmed = rest.trim();
    if trimmed.is_empty() || trimmed.starts_with('(') || trimmed.starts_with('=') {
        return None;
    }
    let first_word = trimmed.split_whitespace().next().unwrap_or("");
    if matches!(first_word, "in" | "is" | "and" | "or" | "if" | "else" | "for") {
        return None;
    }
    Some(format!("exec({trimmed})"))
}

fn try_fix_lambda(code: &str) -> Option<String> {
    let idx = code.find("lambda ")?;
    let after = &code[idx + 7..];
    // `lambda (a, b): expr` -> `lambda a, b: expr`
    if let Some(rest) = after.strip_prefix('(') {
        if let Some(close) = rest.find("):") {
            let params = rest[..close].trim();
            let body = &rest[close + 1..];
            return Some(format!("{}lambda {params}{body}", &code[..idx]));
        }
    }
    // `lambda x => expr` -> `lambda x: expr`
    if let Some(arrow) = after.find("=>") {
        let params = after[..arrow].trim();
        let body = after[arrow + 2..].trim_start();
        if !params.contains(':') {
            return Some(format!("{}lambda {params}: {body}", &code[..idx]));
        }
    }
    None
}

fn try_fix_bare_walrus(code: &str) -> Option<String> {
    let tokens = tokenize(code);
    if tokens.len() >= 3
        && tokens[0].kind == TokenKind::Ident
        && tokens[1].kind == TokenKind::Op
        && tokens[1].text(code) == ":="
    {
        return Some(format!("{} = {}", tokens[0].text(code), code[tokens[1].end..].trim_start()));
    }
    None
}

fn try_fix_missing_keyword_list_commas(code: &str) -> Option<String> {
    let (prefix, rest) = if let Some(r) = code.strip_prefix("global ") {
        ("global ", r)
    } else if let Some(r) = code.strip_prefix("nonlocal ") {
        ("nonlocal ", r)
    } else if let Some(r) = code.strip_prefix("del ") {
        ("del ", r)
    } else if let Some(r) = code.strip_prefix("import ") {
        if r.contains(" from ") {
            return None;
        }
        ("import ", r)
    } else if code.starts_with("from ") {
        let imp_pos = code.find(" import ")?;
        (&code[..imp_pos + 8], &code[imp_pos + 8..])
    } else {
        return None;
    };

    let tokens = tokenize(rest);
    if tokens.len() < 2 {
        return None;
    }
    let mut inserts = Vec::new();
    let mut depth = 0i32;
    for i in 0..tokens.len() - 1 {
        match tokens[i].kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => depth -= 1,
            _ => {}
        }
        if depth != 0 {
            continue;
        }
        let a = &tokens[i];
        let b = &tokens[i + 1];
        if a.kind == TokenKind::Ident
            && b.kind == TokenKind::Ident
            && a.text(rest) != "as"
            && b.text(rest) != "as"
        {
            inserts.push(a.end);
        }
    }
    if inserts.is_empty() {
        return None;
    }
    let mut fixed = String::with_capacity(rest.len() + inserts.len());
    let mut cursor = 0usize;
    for pos in inserts {
        fixed.push_str(&rest[cursor..pos]);
        fixed.push(',');
        cursor = pos;
    }
    fixed.push_str(&rest[cursor..]);
    Some(format!("{prefix}{fixed}"))
}

fn diagnose_structural_errors(src: &str, records: &mut Vec<FixRecord>) {
    let lines: Vec<&str> = src.split('\n').collect();
    let mut pending_try: Vec<(usize, usize)> = Vec::new(); // (line_no, indent)

    for (idx, raw) in lines.iter().enumerate() {
        let line_no = idx + 1;
        let (code, _) = split_code_and_comment(raw);
        let trimmed = code.trim();
        if trimmed.is_empty() {
            continue;
        }
        let ind = leading_spaces(code);
        let first = tokenize(trimmed)
            .first()
            .map(|t| t.text(trimmed))
            .unwrap_or("");

        // Resolve any pending `try:` at same or deeper indent.
        if matches!(first, "except" | "finally") {
            if let Some(pos) = pending_try.iter().rposition(|&(_, ti)| ti == ind) {
                pending_try.remove(pos);
            }
        } else {
            pending_try.retain(|&(t_line, t_ind)| {
                if ind <= t_ind {
                    records.push(FixRecord {
                        line: t_line,
                        rule: "PYFIX_TRY_NO_HANDLER",
                        message: "'try:' block is missing an 'except' or 'finally' clause"
                            .to_string(),
                        confidence: Confidence::Suggested,
                    });
                    false
                } else {
                    true
                }
            });
        }

        if first == "try" && trimmed.ends_with(':') {
            pending_try.push((line_no, ind));
        }

        if ind == 0 && matches!(first, "return" | "yield" | "break" | "continue") {
            records.push(FixRecord {
                line: line_no,
                rule: "PYFIX_TOP_LEVEL_JUMP",
                message: format!("'{first}' statement used outside a function or loop"),
                confidence: Confidence::Suggested,
            });
        }
    }

    for (t_line, _) in pending_try {
        records.push(FixRecord {
            line: t_line,
            rule: "PYFIX_TRY_NO_HANDLER",
            message: "'try:' block is missing an 'except' or 'finally' clause".to_string(),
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
