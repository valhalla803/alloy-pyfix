//! Pass 2: Delimiter repairs inverting CPython `tokenizer.c` & `pegen_errors.c` bracket errors.
//!
//! - Mismatched closing bracket (`[1, 2)` -> `[1, 2]`)
//! - Unclosed `(`, `[`, `{` before indented or top-level statement boundary, or EOF
//! - Stray unmatched closing bracket (`x = 1)` -> `x = 1`)

use crate::lexer::{TokenKind, tokenize};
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
                    if next_line_starts_statement(input, &tokens, idx + 1, open_indent) {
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

fn prev_code_end(tokens: &[crate::lexer::Token], before_idx: usize) -> usize {
    for tok in tokens[..before_idx].iter().rev() {
        if tok.kind != TokenKind::Comment && tok.kind != TokenKind::Newline {
            return tok.end;
        }
    }
    0
}

fn next_line_starts_statement(
    src: &str,
    tokens: &[crate::lexer::Token],
    mut i: usize,
    open_indent: usize,
) -> bool {
    while i < tokens.len() && matches!(tokens[i].kind, TokenKind::Newline | TokenKind::Comment) {
        i += 1;
    }
    let Some(tok) = tokens.get(i) else {
        return false;
    };
    if tok.kind != TokenKind::Ident {
        return false;
    }
    let word = tok.text(src);
    if !matches!(
        word,
        "def" | "class" | "if" | "elif" | "else" | "for" | "while" | "try" | "except"
            | "finally" | "with" | "return" | "import" | "from" | "async" | "match"
            | "break" | "continue" | "pass" | "raise"
    ) {
        return false;
    }
    let line_start = src[..tok.start].rfind('\n').map(|p| p + 1).unwrap_or(0);
    let next_indent = tok.start - line_start;
    // Close before a statement at the same or outer indentation level (not indented continuation).
    next_indent <= open_indent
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
