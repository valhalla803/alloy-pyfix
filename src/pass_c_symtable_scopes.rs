//! Pass (v3.0.0): CPython `Python/symtable.c` function-scope analyzer inversions.
//!
//! Emits exact `Suggested` diagnostics without mutating code for:
//! - `GLOBAL_PARAM` / `NONLOCAL_PARAM`: name is both a function parameter and `global`/`nonlocal`
//! - `name 'x' is nonlocal and global` in the same function scope
//! - `GLOBAL_AFTER_ASSIGN` / `NONLOCAL_AFTER_ASSIGN`: name assigned before `global`/`nonlocal`
//! - `GLOBAL_ANNOT` / `NONLOCAL_ANNOT`: annotated name declared `global`/`nonlocal`
//! - `IMPORT_STAR_WARNING`: `from ... import *` inside a function or class (`indent > 0`)

use std::collections::HashSet;

use crate::lexer::{TokenKind, leading_spaces, split_code_and_comment, tokenize};
use crate::{Confidence, FixRecord};

struct FuncScope {
    indent: usize,
    params: HashSet<String>,
    assigned: HashSet<String>,
    annotated: HashSet<String>,
    globals: HashSet<String>,
    nonlocals: HashSet<String>,
}

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
    let mut stack: Vec<FuncScope> = Vec::new();

    for (idx, raw) in input.split('\n').enumerate() {
        let line_no = idx + 1;
        let (code, _) = split_code_and_comment(raw);
        let trimmed = code.trim();
        if trimmed.is_empty() {
            continue;
        }
        let ind = leading_spaces(code);

        while let Some(top) = stack.last() {
            if ind <= top.indent {
                stack.pop();
            } else {
                break;
            }
        }

        // `from ... import *` inside any indented scope (function/class)
        if ind > 0 && trimmed.starts_with("from ") && trimmed.ends_with(" import *") {
            records.push(FixRecord {
                line: line_no,
                rule: "PYFIX_IMPORT_STAR_NOT_MODULE",
                message: "'import *' is only allowed at module level".to_string(),
                confidence: Confidence::Suggested,
            });
        }

        // New function scope
        if trimmed.starts_with("def ") || trimmed.starts_with("async def ") {
            stack.push(FuncScope {
                indent: ind,
                params: extract_param_names(trimmed),
                assigned: HashSet::new(),
                annotated: HashSet::new(),
                globals: HashSet::new(),
                nonlocals: HashSet::new(),
            });
            continue;
        }

        let Some(scope) = stack.last_mut() else {
            continue;
        };

        if let Some(rest) = trimmed.strip_prefix("global ") {
            for name in parse_decl_names(rest) {
                check_scope_decl(scope, &name, true, line_no, records);
                scope.globals.insert(name);
            }
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("nonlocal ") {
            for name in parse_decl_names(rest) {
                check_scope_decl(scope, &name, false, line_no, records);
                scope.nonlocals.insert(name);
            }
            continue;
        }

        record_local_binding(scope, trimmed);
    }

    input.to_string()
}

fn check_scope_decl(
    scope: &FuncScope,
    name: &str,
    is_global: bool,
    line_no: usize,
    records: &mut Vec<FixRecord>,
) {
    let kw = if is_global { "global" } else { "nonlocal" };
    let conflict_other = if is_global {
        scope.nonlocals.contains(name)
    } else {
        scope.globals.contains(name)
    };
    if conflict_other {
        records.push(FixRecord {
            line: line_no,
            rule: "PYFIX_GLOBAL_AND_NONLOCAL",
            message: format!("Name '{name}' is declared both nonlocal and global"),
            confidence: Confidence::Suggested,
        });
    }
    if scope.params.contains(name) {
        records.push(FixRecord {
            line: line_no,
            rule: if is_global {
                "PYFIX_PARAM_AND_GLOBAL"
            } else {
                "PYFIX_PARAM_AND_NONLOCAL"
            },
            message: format!("Name '{name}' is a parameter and {kw}"),
            confidence: Confidence::Suggested,
        });
    }
    if scope.annotated.contains(name) {
        records.push(FixRecord {
            line: line_no,
            rule: if is_global {
                "PYFIX_ANNOT_AND_GLOBAL"
            } else {
                "PYFIX_ANNOT_AND_NONLOCAL"
            },
            message: format!("Annotated name '{name}' cannot be {kw}"),
            confidence: Confidence::Suggested,
        });
    } else if scope.assigned.contains(name) {
        records.push(FixRecord {
            line: line_no,
            rule: if is_global {
                "PYFIX_ASSIGN_BEFORE_GLOBAL"
            } else {
                "PYFIX_ASSIGN_BEFORE_NONLOCAL"
            },
            message: format!("Name '{name}' is assigned to before {kw} declaration"),
            confidence: Confidence::Suggested,
        });
    }
}

fn record_local_binding(scope: &mut FuncScope, trimmed: &str) {
    let tokens = tokenize(trimmed);
    if tokens.len() < 2 || tokens[0].kind != TokenKind::Ident {
        return;
    }
    let name = tokens[0].text(trimmed);
    if matches!(
        name,
        "if" | "elif" | "else" | "for" | "while" | "with" | "return" | "yield" | "raise"
            | "assert" | "del" | "import" | "from" | "class" | "match" | "case" | "type"
    ) {
        return;
    }
    match tokens[1].kind {
        TokenKind::Assign => {
            scope.assigned.insert(name.to_string());
        }
        TokenKind::Colon => {
            scope.annotated.insert(name.to_string());
            scope.assigned.insert(name.to_string());
        }
        TokenKind::Op if tokens[1].text(trimmed).ends_with('=') && tokens[1].text(trimmed) != "==" => {
            scope.assigned.insert(name.to_string());
        }
        _ => {}
    }
}

fn parse_decl_names(rest: &str) -> Vec<String> {
    rest.split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .collect()
}

fn extract_param_names(trimmed: &str) -> HashSet<String> {
    let mut names = HashSet::new();
    let (Some(o), Some(c)) = (trimmed.find('('), trimmed.rfind(')')) else {
        return names;
    };
    if c <= o {
        return names;
    }
    let params = &trimmed[o + 1..c];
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
            let part = params[seg_start..i].trim().trim_start_matches('*');
            seg_start = i + 1;
            let name = part.split([':', '=']).next().unwrap_or("").trim();
            if !name.is_empty() && name != "/" {
                names.insert(name.to_string());
            }
        }
    }
    names
}
