//! A second reading of a C# file, by its lexical rules alone: where comments,
//! texts, characters and directives are. The parser passes over every branch of
//! an `#if` but the first without saying so, so what the screen shows is not
//! left to it. Anything that is not sure is `None`: then no code is shown.

use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    LineComment,
    BlockComment,
    Text,
    Char,
}

#[derive(Default)]
pub(crate) struct Reading {
    /// Comments, texts and characters, in order, none inside another.
    pub(crate) quoted: Vec<(Range<usize>, Kind)>,
    /// Directive lines, from the `#`.
    pub(crate) directives: Vec<Range<usize>>,
    /// Lines (from 0) from an `#if` to its `#endif`, with both.
    pub(crate) branches: Vec<Range<usize>>,
}

pub(crate) fn read(code: &str) -> Option<Reading> {
    // A line that ends in another way could start a directive unseen.
    if code
        .replace("\r\n", "\n")
        .contains(['\r', '\u{85}', '\u{2028}', '\u{2029}'])
    {
        return None;
    }
    let mut lexer = Lexer {
        code,
        bytes: code.as_bytes(),
        at: if code.starts_with('\u{feff}') { 3 } else { 0 },
        line: 0,
        counted: 0,
        open: Vec::new(),
        line_start: true,
        found: Reading::default(),
    };
    lexer.code(0)?;
    lexer.open.is_empty().then_some(lexer.found)
}

struct Lexer<'a> {
    code: &'a str,
    bytes: &'a [u8],
    at: usize,
    /// The line of the byte `counted`.
    line: usize,
    counted: usize,
    /// The first line of every `#if` not closed yet.
    open: Vec<usize>,
    line_start: bool,
    found: Reading,
}

impl Lexer<'_> {
    fn peek(&self, ahead: usize) -> u8 {
        self.bytes.get(self.at + ahead).copied().unwrap_or(0)
    }

    fn line_end(&self) -> usize {
        self.code[self.at..]
            .find('\n')
            .map_or(self.bytes.len(), |end| self.at + end)
    }

    fn line_of(&mut self, at: usize) -> usize {
        self.line += self.bytes[self.counted..at]
            .iter()
            .filter(|b| **b == b'\n')
            .count();
        self.counted = at;
        self.line
    }

    /// Takes `start..self.at` as a comment, text or character. In a branch one
    /// over several lines could swallow the `#endif`.
    fn quoted(&mut self, start: usize, kind: Kind) -> Option<()> {
        let range = start..self.at.min(self.bytes.len());
        if !self.open.is_empty() && self.code.get(range.clone())?.contains('\n') {
            return None;
        }
        self.found.quoted.push((range, kind));
        Some(())
    }

    fn directive(&mut self) -> Option<()> {
        let start = self.at;
        self.at = self.line_end();
        let line = self.line_of(start);
        let word: String = self.code[start + 1..self.at]
            .trim_start()
            .chars()
            .take_while(char::is_ascii_alphabetic)
            .collect();
        match word.as_str() {
            "if" => self.open.push(line),
            "endif" => {
                let from = self.open.pop()?;
                if self.open.is_empty() {
                    self.found.branches.push(from..line + 1);
                }
            }
            _ => {}
        }
        self.found.directives.push(start..self.at);
        Some(())
    }

    /// Code to the end of the file, or, in a hole of a text (`depth` > 0), to
    /// its closing brace.
    fn code(&mut self, depth: usize) -> Option<()> {
        if depth > 32 {
            return None;
        }
        let mut braces = 0usize;
        while let Some(c) = self.code.get(self.at..)?.chars().next() {
            let start = self.at;
            if c == '\n' {
                self.line_start = true;
                self.at += 1;
                continue;
            }
            if c.is_whitespace() {
                self.at += c.len_utf8();
                continue;
            }
            if c == '#' {
                if !self.line_start || depth > 0 {
                    return None;
                }
                self.directive()?;
                continue;
            }
            self.line_start = false;
            match c {
                '/' if self.peek(1) == b'/' => {
                    self.at = self.line_end();
                    self.quoted(start, Kind::LineComment)?;
                }
                '/' if self.peek(1) == b'*' => {
                    self.at += 4 + self.code[self.at + 2..].find("*/")?;
                    self.quoted(start, Kind::BlockComment)?;
                }
                '\'' => {
                    self.at += 1;
                    loop {
                        match self.peek(0) {
                            0 | b'\n' => return None,
                            b'\\' => self.at += 2,
                            b'\'' => break,
                            _ => self.at += 1,
                        }
                    }
                    self.at += 1;
                    self.quoted(start, Kind::Char)?;
                }
                '"' | '$' | '@' => {
                    let prefix = self.bytes[start..]
                        .iter()
                        .take_while(|b| matches!(b, b'$' | b'@'))
                        .count();
                    if self.bytes.get(start + prefix) != Some(&b'"') {
                        self.at += 1;
                        continue;
                    }
                    self.text(prefix, depth)?;
                    self.line_start = false;
                    // A text in a hole is part of the text around it.
                    if depth == 0 {
                        self.quoted(start, Kind::Text)?;
                    }
                }
                '{' => {
                    braces += 1;
                    self.at += 1;
                }
                '}' => {
                    if braces == 0 && depth > 0 {
                        return Some(());
                    }
                    braces = braces.saturating_sub(1);
                    self.at += 1;
                }
                _ => self.at += c.len_utf8(),
            }
        }
        (depth == 0).then_some(())
    }

    /// Past the text that starts here, with `prefix` signs before its quote.
    fn text(&mut self, prefix: usize, depth: usize) -> Option<()> {
        let signs = &self.bytes[self.at..self.at + prefix];
        let verbatim = signs.contains(&b'@');
        let dollars = signs.iter().filter(|b| **b == b'$').count();
        self.at += prefix;
        let quotes = self.bytes[self.at..]
            .iter()
            .take_while(|b| **b == b'"')
            .count();
        if !verbatim && quotes >= 3 {
            self.at += quotes;
            let found = self.code[self.at..].find(&"\"".repeat(quotes))?;
            if dollars > 0 {
                plain_holes(&self.code[self.at..self.at + found])?;
            }
            self.at += found + quotes;
        } else {
            self.at += 1;
            loop {
                match self.peek(0) {
                    0 => return None,
                    b'\n' if !verbatim => return None,
                    b'\\' if !verbatim => self.at += 2,
                    b'"' if verbatim && self.peek(1) == b'"' => self.at += 2,
                    b'"' => break,
                    b'{' if dollars > 0 && self.peek(1) == b'{' => self.at += 2,
                    b'{' if dollars > 0 => {
                        self.at += 1;
                        self.line_start = false;
                        self.code(depth + 1)?;
                        self.at += 1;
                    }
                    _ => self.at += 1,
                }
            }
            self.at += 1;
        }
        // `"x"u8`.
        if matches!(self.peek(0), b'u' | b'U') && self.peek(1) == b'8' {
            self.at += 2;
        }
        Some(())
    }
}

/// A hole of a raw text with quotes of its own can end the text early.
fn plain_holes(inner: &str) -> Option<()> {
    let mut depth = 0usize;
    for c in inner.chars() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            '"' if depth > 0 => return None,
            _ => {}
        }
    }
    (depth == 0).then_some(())
}
