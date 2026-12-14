//! Pass 2: Delimiter repairs inverting CPython `tokenizer.c` & `pegen_errors.c` bracket errors.
//!
//! - Mismatched closing bracket (`[1, 2)` -> `[1, 2]`)
//! - Unclosed `(`, `[`, `{` before indented or top-level statement boundary, or EOF
//! - Stray unmatched closing bracket (`x = 1)` -> `x = 1`)

use crate::lexer::{Token, TokenKind, tokenize};
use crate::{Confidence, FixRecord};

#[derive(Debug, Clone, Copy)]
struct OpenDelim {
    closer: char,
    line: usize,
    line_indent: usize,
}

#[derive(Debug, Clone)]
enum EditOp {
    Replace(usize, usize, String, usize, &'static str, String),
    Insert(usize, String, usize, &'static str, String),
}

pub fn run(input: &str, records: &mut Vec<FixRecord>) -> String {
    let tokens = tokenize(input);
    let mut stack: Vec<OpenDelim> = Vec::new();
    let mut edits: Vec<EditOp> = Vec::new();

    for (idx, tok) in tokens.iter().enumerate() {
        match tok.kind {
            TokenKind::LParen => stack.push(OpenDelim {
                closer: ')',
                line: tok.line,
                line_indent: line_indent_at(input, tok.start),
            }),
            TokenKind::LBracket => stack.push(OpenDelim {
                closer: ']',
                line: tok.line,
                line_indent: line_indent_at(input, tok.start),
            }),
            TokenKind::LBrace => stack.push(OpenDelim {
                closer: '}',
                line: tok.line,
                line_indent: line_indent_at(input, tok.start),
            }),
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                let actual = matching_char(tok.kind);
                if let Some(top) = stack.pop() {
                    if top.closer != actual {
                        edits.push(EditOp::Replace(
                            tok.start,
                            tok.end,
                            top.closer.to_string(),
                            tok.line,
                            "PYFIX_MISMATCHED_BRACKET",
                            format!("Replaced mismatched '{actual}' with '{}'", top.closer),
                        ));
                    }
                } else {
                    edits.push(EditOp::Replace(
                        tok.start,
                        tok.end,
                        String::new(),
                        tok.line,
                        "PYFIX_UNMATCHED_BRACKET",
                        format!("Removed stray unmatched '{actual}'"),
                    ));
                }
            }
            TokenKind::Newline => {
                if let Some(open_indent) = stack.first().map(|d| d.line_indent) {
                    if should_close_before_next_line(input, &tokens, idx, open_indent, stack.len())
                    {
                        let insert_pos = prev_code_end(&tokens, idx);
                        let mut closers = String::new();
                        let first_line = stack.last().map(|d| d.line).unwrap_or(tok.line);
                        while let Some(open) = stack.pop() {
                            closers.push(open.closer);
                        }
                        edits.push(EditOp::Insert(
                            insert_pos,
                            closers.clone(),
                            first_line,
                            "PYFIX_UNCLOSED_BRACKET",
                            format!("Closed unclosed delimiter with '{closers}'"),
                        ));
                    }
                }
            }
            _ => {}
        }
    }

    if !stack.is_empty() {
        let insert_pos = prev_code_end(&tokens, tokens.len());
        let first_line = stack.last().map(|d| d.line).unwrap_or(1);
        let mut closers = String::new();
        while let Some(open) = stack.pop() {
            closers.push(open.closer);
        }
        edits.push(EditOp::Insert(
            insert_pos,
            closers.clone(),
            first_line,
            "PYFIX_UNCLOSED_BRACKET",
            format!("Closed unclosed delimiter with '{closers}'"),
        ));
    }

    apply_edits(input, edits, records)
}

fn line_indent_at(src: &str, byte_pos: usize) -> usize {
    let line_start = src[..byte_pos].rfind('\n').map(|p| p + 1).unwrap_or(0);
    src[line_start..].bytes().take_while(|&b| b == b' ').count()
}

fn matching_char(kind: TokenKind) -> char {
    match kind {
        TokenKind::RParen => ')',
        TokenKind::RBracket => ']',
        TokenKind::RBrace => '}',
        _ => ')',
    }
}

fn prev_code_token(tokens: &[Token], before_idx: usize) -> Option<&Token> {
    tokens[..before_idx]
        .iter()
        .rev()
        .find(|t| t.kind != TokenKind::Comment && t.kind != TokenKind::Newline)
}

fn prev_code_end(tokens: &[Token], before_idx: usize) -> usize {
    prev_code_token(tokens, before_idx).map(|t| t.end).unwrap_or(0)
}

fn is_statement_keyword(word: &str) -> bool {
    matches!(
        word,
        "def" | "class" | "if" | "elif" | "else" | "for" | "while" | "try" | "except"
            | "finally" | "with" | "return" | "import" | "from" | "async" | "match"
            | "break" | "continue" | "pass" | "raise" | "del" | "assert" | "global"
            | "nonlocal"
    )
}

fn is_continuation_keyword(word: &str) -> bool {
    matches!(
        word,
        "and" | "or" | "in" | "is" | "not" | "if" | "else" | "for" | "lambda" | "await"
            | "yield" | "as"
    )
}

fn prev_token_is_continuation(src: &str, tokens: &[Token], newline_idx: usize) -> bool {
    let Some(prev) = prev_code_token(tokens, newline_idx) else {
        return true;
    };
    match prev.kind {
        TokenKind::LParen
        | TokenKind::LBracket
        | TokenKind::LBrace
        | TokenKind::Comma
        | TokenKind::Colon
        | TokenKind::Assign
        | TokenKind::Op => true,
        TokenKind::Ident => is_continuation_keyword(prev.text(src)),
        _ => false,
    }
}

fn looks_like_sibling_statement(src: &str, tokens: &[Token], i: usize) -> bool {
    let Some(first) = tokens.get(i) else {
        return false;
    };
    let Some(next) = tokens.get(i + 1) else {
        return false;
    };
    if next.line != first.line {
        return false;
    }
    match next.kind {
        TokenKind::LParen | TokenKind::Assign | TokenKind::Colon | TokenKind::LBracket => true,
        TokenKind::Op | TokenKind::Other => matches!(
            next.text(src),
            "." | "+=" | "-=" | "*=" | "/=" | "//=" | "%=" | "**=" | "&=" | "|=" | "^="
                | ">>=" | "<<=" | "@="
        ),
        _ => false,
    }
}

fn closes_stack_ahead(
    src: &str,
    tokens: &[Token],
    start_idx: usize,
    open_indent: usize,
    stack_len: usize,
) -> bool {
    let mut depth = stack_len;
    let mut at_line_start = true;
    for tok in &tokens[start_idx..] {
        match tok.kind {
            TokenKind::Newline => at_line_start = true,
            TokenKind::Comment => {}
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => {
                depth += 1;
                at_line_start = false;
            }
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return true;
                }
                at_line_start = false;
            }
            TokenKind::Ident if at_line_start => {
                if line_indent_at(src, tok.start) <= open_indent
                    && matches!(tok.text(src), "def" | "class" | "async")
                {
                    return false;
                }
                at_line_start = false;
            }
            _ => at_line_start = false,
        }
    }
    false
}

fn should_close_before_next_line(
    src: &str,
    tokens: &[Token],
    newline_idx: usize,
    open_indent: usize,
    stack_len: usize,
) -> bool {
    let mut i = newline_idx + 1;
    while i < tokens.len() && matches!(tokens[i].kind, TokenKind::Newline | TokenKind::Comment) {
        i += 1;
    }
    let Some(tok) = tokens.get(i) else {
        return false;
    };
    if tok.kind != TokenKind::Ident {
        return false;
    }
    let line_start = src[..tok.start].rfind('\n').map(|p| p + 1).unwrap_or(0);
    let next_indent = tok.start - line_start;
    if next_indent > open_indent {
        return false;
    }
    let word = tok.text(src);
    if is_statement_keyword(word) {
        return true;
    }
    if is_continuation_keyword(word)
        || prev_token_is_continuation(src, tokens, newline_idx)
        || !looks_like_sibling_statement(src, tokens, i)
    {
        return false;
    }
    !closes_stack_ahead(src, tokens, i, open_indent, stack_len)
}

fn apply_edits(src: &str, mut edits: Vec<EditOp>, records: &mut Vec<FixRecord>) -> String {
    if edits.is_empty() {
        return src.to_string();
    }
    edits.sort_by_key(|e| match e {
        EditOp::Replace(s, ..) => *s,
        EditOp::Insert(s, ..) => *s,
    });

    let mut out = String::with_capacity(src.len() + 16);
    let mut cursor = 0usize;
    for op in edits {
        match op {
            EditOp::Replace(start, end, repl, line, rule, msg) => {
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
            EditOp::Insert(pos, ins, line, rule, msg) => {
                if pos < cursor || pos > src.len() {
                    continue;
                }
                out.push_str(&src[cursor..pos]);
                out.push_str(&ins);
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
