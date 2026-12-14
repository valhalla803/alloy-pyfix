//! Lightweight Python-aware lexer for `alloy-pyfix`.
//!
//! Preserves exact byte spans and distinguishes code tokens from strings and comments
//! so repair passes never corrupt string contents or `# comments`.

/// Coarse token kind tailored for syntax-error recovery passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Ident,
    Number,
    String,
    UnterminatedString,
    Comment,
    Newline,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Colon,
    Comma,
    Semicolon,
    Assign,
    Op,
    Other,
}

/// A single lexical token with 0-based byte range and 1-based line number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub start: usize,
    pub end: usize,
    pub line: usize,
}

impl Token {
    /// Extracts the token's slice from the original source safely.
    pub fn text<'a>(&self, src: &'a str) -> &'a str {
        src.get(self.start..self.end).unwrap_or("")
    }
}

/// Tokenizes Python source without aborting on unterminated strings or invalid characters.
pub fn tokenize(src: &str) -> Vec<Token> {
    let bytes = src.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut out = Vec::new();

    while i < len {
        let b = bytes[i];
        match b {
            b' ' | b'\t' => {
                i += 1;
            }
            b'\n' => {
                out.push(Token { kind: TokenKind::Newline, start: i, end: i + 1, line });
                i += 1;
                line += 1;
            }
            b'#' => {
                let start = i;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
                out.push(Token { kind: TokenKind::Comment, start, end: i, line });
            }
            b'\'' | b'"' => {
                let (end, closed, newlines) = scan_string(bytes, i);
                let kind = if closed { TokenKind::String } else { TokenKind::UnterminatedString };
                out.push(Token { kind, start: i, end, line });
                line += newlines;
                i = end;
            }
            b'(' => { out.push(Token { kind: TokenKind::LParen, start: i, end: i + 1, line }); i += 1; }
            b')' => { out.push(Token { kind: TokenKind::RParen, start: i, end: i + 1, line }); i += 1; }
            b'[' => { out.push(Token { kind: TokenKind::LBracket, start: i, end: i + 1, line }); i += 1; }
            b']' => { out.push(Token { kind: TokenKind::RBracket, start: i, end: i + 1, line }); i += 1; }
            b'{' => { out.push(Token { kind: TokenKind::LBrace, start: i, end: i + 1, line }); i += 1; }
            b'}' => { out.push(Token { kind: TokenKind::RBrace, start: i, end: i + 1, line }); i += 1; }
            b':' => {
                if i + 1 < len && bytes[i + 1] == b'=' {
                    out.push(Token { kind: TokenKind::Op, start: i, end: i + 2, line });
                    i += 2;
                } else {
                    out.push(Token { kind: TokenKind::Colon, start: i, end: i + 1, line });
                    i += 1;
                }
            }
            b',' => { out.push(Token { kind: TokenKind::Comma, start: i, end: i + 1, line }); i += 1; }
            b';' => { out.push(Token { kind: TokenKind::Semicolon, start: i, end: i + 1, line }); i += 1; }
            b'=' => {
                if i + 1 < len && bytes[i + 1] == b'=' {
                    out.push(Token { kind: TokenKind::Op, start: i, end: i + 2, line });
                    i += 2;
                } else {
                    out.push(Token { kind: TokenKind::Assign, start: i, end: i + 1, line });
                    i += 1;
                }
            }
            b'0'..=b'9' => {
                let start = i;
                while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'.') {
                    if bytes[i] == b'.' && i + 1 < len && bytes[i + 1] == b'.' {
                        break;
                    }
                    i += 1;
                }
                out.push(Token { kind: TokenKind::Number, start, end: i, line });
            }
            _ if is_ident_start(b) => {
                let start = i;
                if let Some((str_end, closed, newlines)) = try_prefixed_string(bytes, i) {
                    let kind = if closed { TokenKind::String } else { TokenKind::UnterminatedString };
                    out.push(Token { kind, start, end: str_end, line });
                    line += newlines;
                    i = str_end;
                } else {
                    while i < len && is_ident_continue(bytes[i]) {
                        i += 1;
                    }
                    out.push(Token { kind: TokenKind::Ident, start, end: i, line });
                }
            }
            _ => {
                let start = i;
                if let Some(op_len) = match_multi_op(bytes, i) {
                    i += op_len;
                    out.push(Token { kind: TokenKind::Op, start, end: i, line });
                } else if is_single_op(b) {
                    i += 1;
                    out.push(Token { kind: TokenKind::Op, start, end: i, line });
                } else {
                    i = next_utf8_boundary(src, i);
                    out.push(Token { kind: TokenKind::Other, start, end: i, line });
                }
            }
        }
    }
    out
}

fn try_prefixed_string(bytes: &[u8], start: usize) -> Option<(usize, bool, usize)> {
    let mut j = start;
    let max_prefix = (start + 2).min(bytes.len());
    while j < max_prefix && matches!(bytes[j], b'r' | b'R' | b'b' | b'B' | b'f' | b'F' | b'u' | b'U') {
        j += 1;
    }
    if j > start && j < bytes.len() && (bytes[j] == b'\'' || bytes[j] == b'"') {
        Some(scan_string(bytes, j))
    } else {
        None
    }
}

/// Scans a single-quoted or triple-quoted string starting at quote byte `start`.
/// Returns `(end_index, is_closed, newline_count)`.
pub fn scan_string(bytes: &[u8], start: usize) -> (usize, bool, usize) {
    let quote = bytes[start];
    let len = bytes.len();
    let triple = start + 2 < len && bytes[start + 1] == quote && bytes[start + 2] == quote;
    let mut i = start + if triple { 3 } else { 1 };
    let mut newlines = 0usize;

    while i < len {
        let b = bytes[i];
        if b == b'\\' {
            if i + 1 < len {
                if bytes[i + 1] == b'\n' {
                    newlines += 1;
                }
                i += 2;
                continue;
            }
            return (len, false, newlines);
        }
        if !triple && b == b'\n' {
            return (i, false, newlines);
        }
        if b == b'\n' {
            newlines += 1;
            i += 1;
            continue;
        }
        if b == quote {
            if triple {
                if i + 2 < len && bytes[i + 1] == quote && bytes[i + 2] == quote {
                    return (i + 3, true, newlines);
                }
            } else {
                return (i + 1, true, newlines);
            }
        }
        i += 1;
    }
    (len, false, newlines)
}

fn match_multi_op(bytes: &[u8], i: usize) -> Option<usize> {
    let rem = &bytes[i..];
    for op in [b"...".as_slice(), b"**=", b"//=", b"<<=", b">>="] {
        if rem.starts_with(op) {
            return Some(3);
        }
    }
    for op in [
        b"!=".as_slice(), b"<=", b">=", b"<>", b"->", b"**", b"//", b"<<", b">>",
        b"+=", b"-=", b"*=", b"/=", b"%=", b"&=", b"|=", b"^=", b"@=", b"&&", b"||",
    ] {
        if rem.starts_with(op) {
            return Some(2);
        }
    }
    None
}

fn is_single_op(b: u8) -> bool {
    matches!(b, b'+' | b'-' | b'*' | b'/' | b'%' | b'<' | b'>' | b'&' | b'|' | b'^' | b'~' | b'@' | b'.' | b'!')
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b >= 0x80
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80
}

fn next_utf8_boundary(src: &str, i: usize) -> usize {
    let mut n = i + 1;
    while n < src.len() && !src.is_char_boundary(n) {
        n += 1;
    }
    n
}

/// Returns the leading space count of a single line (after tabs have been normalized).
pub fn leading_spaces(line: &str) -> usize {
    line.bytes().take_while(|&b| b == b' ').count()
}

/// Splits a line into `(code_part, comment_part)` respecting string literals.
pub fn split_code_and_comment(line: &str) -> (&str, &str) {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' | b'"' => {
                let (end, _, _) = scan_string(bytes, i);
                i = end;
            }
            b'#' => return (&line[..i], &line[i..]),
            _ => i += 1,
        }
    }
    (line, "")
}
