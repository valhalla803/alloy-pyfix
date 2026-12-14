//! Pass: Advanced C/JS-to-Python & CPython 2->3 syntax repairs.
//!
//! Runs early (before delimiter matching) so C-style `{ ... }` blocks on compound
//! headers are converted to `:` before `{` is treated as a dict literal.
//!
//! Covers:
//! - Line-leading `// comment` -> `# comment` (unary `//` is always a SyntaxError in Python)
//! - JS strict equality `===` -> `==`, `!==` -> `!=`
//! - `!in` -> `not in`
//! - C/JS curly-brace compound blocks: `if x > 0 { ... }` -> `if x > 0: ...`
//! - Double trailing colon on compound headers: `if x::` -> `if x:`
//! - Python 2 `raise Exc, msg` -> `raise Exc(msg)`
//! - Trailing comma on `import os,` -> `import os`

use crate::lexer::{TokenKind, leading_spaces, split_code_and_comment, tokenize};
use crate::{Confidence, FixRecord};

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
    let mut current = fix_strict_ops_and_not_in(input, records);
    current = fix_line_constructs(&current, records);
    current
}

fn fix_strict_ops_and_not_in(src: &str, records: &mut Vec<FixRecord>) -> String {
    let tokens = tokenize(src);
    let mut edits: Vec<(usize, usize, &'static str, usize, &'static str, &'static str)> = Vec::new();
    let mut i = 0usize;

    while i < tokens.len() {
        if i + 1 < tokens.len() && tokens[i].line == tokens[i + 1].line {
            let a = tokens[i].text(src);
            let b = tokens[i + 1].text(src);
            let adjacent = tokens[i].end == tokens[i + 1].start;
            if adjacent && a == "==" && b == "=" {
                edits.push((
                    tokens[i].start,
                    tokens[i + 1].end,
                    "==",
                    tokens[i].line,
                    "PYFIX_STRICT_EQ",
                    "Replaced '===' with '=='",
                ));
                i += 2;
                continue;
            }
            if adjacent && a == "!=" && b == "=" {
                edits.push((
                    tokens[i].start,
                    tokens[i + 1].end,
                    "!=",
                    tokens[i].line,
                    "PYFIX_STRICT_NEQ",
                    "Replaced '!==' with '!='",
                ));
                i += 2;
                continue;
            }
            if a == "!" && b == "in" && tokens[i + 1].kind == TokenKind::Ident {
                edits.push((
                    tokens[i].start,
                    tokens[i + 1].end,
                    "not in",
                    tokens[i].line,
                    "PYFIX_BANG_IN",
                    "Replaced '!in' with 'not in'",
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

fn fix_line_constructs(input: &str, records: &mut Vec<FixRecord>) -> String {
    let mut out_lines: Vec<String> = Vec::new();
    let mut open_brace_blocks: usize = 0;

    for (idx, raw_line) in input.split('\n').enumerate() {
        let line_no = idx + 1;
        let indent_len = leading_spaces(raw_line);
        let indent = &raw_line[..indent_len];
        let after_indent = &raw_line[indent_len..];

        // 1. Line-leading `//` comment -> `#` comment
        if let Some(rest) = after_indent.strip_prefix("//") {
            let body = if rest.starts_with(' ') || rest.is_empty() {
                format!("#{rest}")
            } else {
                format!("# {rest}")
            };
            out_lines.push(format!("{indent}{body}"));
            push_fix(records, line_no, "PYFIX_C_COMMENT", "Converted '//' comment to '#'");
            continue;
        }

        let (code_raw, comment) = split_code_and_comment(raw_line);
        let trimmed = code_raw[indent_len..].trim_end();
        if trimmed.is_empty() {
            out_lines.push(raw_line.to_string());
            continue;
        }

        // 2. Standalone closing `}` for a converted C-style brace block
        if open_brace_blocks > 0 && trimmed == "}" {
            open_brace_blocks -= 1;
            push_fix(
                records,
                line_no,
                "PYFIX_BRACE_BLOCK",
                "Removed C-style closing '}' of compound block",
            );
            continue;
        }

        // Handle `} else {` or `} elif ... {` on the same line
        let mut code = trimmed.to_string();
        if open_brace_blocks > 0 && code.starts_with('}') {
            let rest = code[1..].trim_start();
            if starts_compound_keyword(rest) {
                open_brace_blocks -= 1;
                code = rest.to_string();
                push_fix(
                    records,
                    line_no,
                    "PYFIX_BRACE_BLOCK",
                    "Removed C-style '}' before compound clause",
                );
            }
        }

        // 3. Compound statement ending with `{` -> `:`
        if code.ends_with('{') && starts_compound_keyword(&code) {
            let head = code[..code.len() - 1].trim_end();
            code = format!("{head}:");
            open_brace_blocks += 1;
            push_fix(
                records,
                line_no,
                "PYFIX_BRACE_BLOCK",
                "Converted C-style '{' block header to ':'",
            );
        }

        // 4. Double trailing colon `if x == 1::` -> `if x == 1:`
        if code.ends_with("::") && starts_compound_keyword(&code) {
            code.pop();
            push_fix(records, line_no, "PYFIX_DOUBLE_COLON", "Removed duplicate trailing ':'");
        }

        // 5. Trailing comma on single-line `import os,`
        if (code.starts_with("import ") || code.starts_with("from ")) && code.ends_with(',') {
            code.pop();
            code = code.trim_end().to_string();
            push_fix(
                records,
                line_no,
                "PYFIX_IMPORT_TRAILING_COMMA",
                "Removed trailing comma in import statement",
            );
        }

        // 6. Python 2 `raise Exc, msg` -> `raise Exc(msg)`
        if let Some(fixed) = try_fix_py2_raise(&code) {
            code = fixed;
            push_fix(
                records,
                line_no,
                "PYFIX_PY2_RAISE",
                "Converted Python 2 'raise Exc, msg' to 'raise Exc(msg)'",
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

fn starts_compound_keyword(code: &str) -> bool {
    let tokens = tokenize(code);
    let Some(first) = tokens.first() else {
        return false;
    };
    if first.kind != TokenKind::Ident {
        return false;
    }
    matches!(
        first.text(code),
        "if" | "elif" | "else" | "elseif" | "for" | "while" | "def" | "function" | "class"
            | "try" | "except" | "catch" | "finally" | "with" | "async" | "match" | "case"
    )
}

fn try_fix_py2_raise(code: &str) -> Option<String> {
    let rest = code.strip_prefix("raise ")?;
    let tokens = tokenize(rest);
    if tokens.len() >= 3 && tokens[0].kind == TokenKind::Ident && tokens[1].kind == TokenKind::Comma {
        let exc = tokens[0].text(rest);
        let arg = rest[tokens[1].end..].trim();
        if !arg.is_empty() {
            return Some(format!("raise {exc}({arg})"));
        }
    }
    None
}

fn push_fix(records: &mut Vec<FixRecord>, line: usize, rule: &'static str, msg: &str) {
    records.push(FixRecord {
        line,
        rule,
        message: msg.to_string(),
        confidence: Confidence::High,
    });
}
