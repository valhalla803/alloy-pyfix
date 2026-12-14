//! Pass: Keyword, literal, and C/JS-ism repairs inverting CPython `pegen_errors.c`
//! and `tokenizer.c` diagnostics.
//!
//! Covers:
//! - Standalone `!` logical negation -> `not ` (CPython SyntaxError)
//! - Postfix `x++` / `x--` -> `x += 1` / `x -= 1`
//! - `function foo(...)` -> `def foo(...)` and `let`/`var`/`const` declaration prefixes
//! - Common statement keyword typos (`retrun`, `improt`, `whlie`, `clas`, `dfe`, `pirnt`)
//! - Safe `true`/`false`/`null` -> `True`/`False`/`None` when not defined as local variables

use std::collections::HashSet;

use crate::lexer::{TokenKind, leading_spaces, split_code_and_comment, tokenize};
use crate::{Confidence, FixRecord};

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
    let mut current = fix_line_level_keywords(input, records);
    current = fix_bang_negation(&current, records);
    current = fix_bool_null_literals(&current, records);
    current
}

fn fix_line_level_keywords(input: &str, records: &mut Vec<FixRecord>) -> String {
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

        // 1. `function name(...)` -> `def name(...)`
        if let Some(rest) = code.strip_prefix("function ") {
            code = format!("def {rest}");
            push_fix(records, line_no, "PYFIX_JS_FUNCTION", "Replaced 'function' with 'def'");
        }

        // 2. `let x = ...` / `var x = ...` / `const x = ...` -> `x = ...`
        for kw in ["let ", "var ", "const "] {
            if let Some(rest) = code.strip_prefix(kw) {
                if looks_like_assignment(rest) {
                    code = rest.to_string();
                    push_fix(
                        records,
                        line_no,
                        "PYFIX_JS_DECL",
                        &format!("Removed '{}' keyword before assignment", kw.trim()),
                    );
                    break;
                }
            }
        }

        // 3. Common statement keyword typos
        if let Some((fixed, typo, target)) = try_fix_keyword_typo(&code) {
            code = fixed;
            push_fix(
                records,
                line_no,
                "PYFIX_KEYWORD_TYPO",
                &format!("Corrected keyword typo '{typo}' to '{target}'"),
            );
        }

        // 4. Postfix `ident++` / `ident--`
        if let Some((fixed, op)) = try_fix_inc_dec(&code) {
            code = fixed;
            push_fix(
                records,
                line_no,
                "PYFIX_INC_DEC",
                &format!("Replaced '{op}' with Python augmented assignment"),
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

fn looks_like_assignment(rest: &str) -> bool {
    let tokens = tokenize(rest);
    tokens.len() >= 2
        && tokens[0].kind == TokenKind::Ident
        && tokens[1].kind == TokenKind::Assign
}

fn try_fix_keyword_typo(code: &str) -> Option<(String, &'static str, &'static str)> {
    const PREFIX_TYPOS: &[(&str, &str)] = &[
        ("retrun ", "return "),
        ("reutrn ", "return "),
        ("improt ", "import "),
        ("imoprt ", "import "),
        ("fomr ", "from "),
        ("whlie ", "while "),
        ("whiel ", "while "),
        ("clas ", "class "),
        ("dfe ", "def "),
        ("pirnt(", "print("),
        ("prnit(", "print("),
        ("pirnt ", "print "),
    ];
    for &(typo, target) in PREFIX_TYPOS {
        if let Some(rest) = code.strip_prefix(typo) {
            return Some((format!("{target}{rest}"), typo.trim(), target.trim()));
        }
    }
    const EXACT_TYPOS: &[(&str, &str)] = &[
        ("retrun", "return"),
        ("breka", "break"),
        ("contiune", "continue"),
        ("pasa", "pass"),
    ];
    for &(typo, target) in EXACT_TYPOS {
        if code == typo {
            return Some((target.to_string(), typo, target));
        }
    }
    None
}

fn try_fix_inc_dec(code: &str) -> Option<(String, &'static str)> {
    if let Some(target) = code.strip_suffix("++") {
        let t = target.trim();
        if is_simple_lvalue(t) {
            return Some((format!("{t} += 1"), "++"));
        }
    }
    if let Some(target) = code.strip_suffix("--") {
        let t = target.trim();
        if is_simple_lvalue(t) {
            return Some((format!("{t} -= 1"), "--"));
        }
    }
    None
}

fn is_simple_lvalue(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
        && s.as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
}

fn fix_bang_negation(src: &str, records: &mut Vec<FixRecord>) -> String {
    let tokens = tokenize(src);
    let mut positions = Vec::new();
    for tok in &tokens {
        if tok.kind == TokenKind::Op && tok.text(src) == "!" {
            positions.push((tok.start, tok.end, tok.line));
        }
    }
    if positions.is_empty() {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len() + positions.len() * 3);
    let mut cursor = 0usize;
    for (start, end, line) in positions {
        if start < cursor || end > src.len() {
            continue;
        }
        out.push_str(&src[cursor..start]);
        out.push_str("not ");
        let mut next = end;
        while next < src.len() && src.as_bytes()[next] == b' ' {
            next += 1;
        }
        cursor = next;
        push_fix(records, line, "PYFIX_BANG_NOT", "Replaced '!' with 'not'");
    }
    out.push_str(&src[cursor..]);
    out
}

fn fix_bool_null_literals(src: &str, records: &mut Vec<FixRecord>) -> String {
    let tokens = tokenize(src);
    let defined = collect_defined_names(src, &tokens);
    let mut replacements: Vec<(usize, usize, &'static str, usize)> = Vec::new();

    for (i, tok) in tokens.iter().enumerate() {
        if tok.kind != TokenKind::Ident {
            continue;
        }
        let word = tok.text(src);
        let target = match word {
            "true" => "True",
            "false" => "False",
            "null" => "None",
            _ => continue,
        };
        if defined.contains(word) {
            continue;
        }
        // Skip attribute access `.true` or keyword argument `foo(true=1)`.
        if i > 0 && tokens[i - 1].text(src) == "." {
            continue;
        }
        if i + 1 < tokens.len() && tokens[i + 1].kind == TokenKind::Assign {
            continue;
        }
        let valid_prev = i == 0
            || matches!(
                tokens[i - 1].kind,
                TokenKind::Assign
                    | TokenKind::LParen
                    | TokenKind::LBracket
                    | TokenKind::LBrace
                    | TokenKind::Comma
                    | TokenKind::Colon
                    | TokenKind::Op
            )
            || matches!(
                tokens[i - 1].text(src),
                "return" | "if" | "elif" | "while" | "and" | "or" | "not" | "is" | "in" | "yield"
            );
        if valid_prev {
            replacements.push((tok.start, tok.end, target, tok.line));
        }
    }

    if replacements.is_empty() {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len() + replacements.len());
    let mut cursor = 0usize;
    for (start, end, target, line) in replacements {
        if start < cursor || end > src.len() {
            continue;
        }
        out.push_str(&src[cursor..start]);
        out.push_str(target);
        cursor = end;
        push_fix(
            records,
            line,
            "PYFIX_BOOL_NULL",
            &format!("Replaced literal with Python '{target}'"),
        );
    }
    out.push_str(&src[cursor..]);
    out
}

fn collect_defined_names(src: &str, tokens: &[crate::lexer::Token]) -> HashSet<String> {
    let mut names = HashSet::new();
    for i in 0..tokens.len() {
        if tokens[i].kind == TokenKind::Ident {
            if i + 1 < tokens.len() && tokens[i + 1].kind == TokenKind::Assign {
                names.insert(tokens[i].text(src).to_string());
            }
            if i > 0 && matches!(tokens[i - 1].text(src), "def" | "class" | "for" | "as") {
                names.insert(tokens[i].text(src).to_string());
            }
        }
    }
    names
}

fn push_fix(records: &mut Vec<FixRecord>, line: usize, rule: &'static str, msg: &str) {
    records.push(FixRecord {
        line,
        rule,
        message: msg.to_string(),
        confidence: Confidence::High,
    });
}
