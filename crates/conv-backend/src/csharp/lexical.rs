//! A second, simple reading of a source file: where its comments, literals and
//! directives are, by the lexical rules of C# alone (rule book 2.13). The parser
//! must agree with it about where code is.

/// The bytes that are comment or literal, and those of directive lines.
pub(super) struct Reading {
    pub(super) opaque: Vec<bool>,
    pub(super) directive: Vec<bool>,
}

#[cfg(test)]
thread_local! {
    /// How often a file was read here: a reading for each member of a type
    /// makes a run grow with the square of its size.
    pub(super) static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// `Err` is why the file is not read this way: a directive that is not a
/// harmless one, or a comment or literal without an end.
pub(super) fn read(text: &str) -> Result<Reading, String> {
    #[cfg(test)]
    READS.set(READS.get() + 1);
    let bytes = text.as_bytes();
    let mut lexer = Lexer {
        text,
        bytes,
        at: 0,
        reading: Reading {
            opaque: vec![false; bytes.len()],
            directive: vec![false; bytes.len()],
        },
        line_start: true,
    };
    lexer.code(0)?;
    Ok(lexer.reading)
}

struct Lexer<'a> {
    text: &'a str,
    bytes: &'a [u8],
    at: usize,
    reading: Reading,
    line_start: bool,
}

const OPEN_END: &str = "a comment or a literal has no end";

impl Lexer<'_> {
    fn peek(&self, ahead: usize) -> u8 {
        self.bytes.get(self.at + ahead).copied().unwrap_or(0)
    }

    fn run(&self, c: u8, from: usize) -> usize {
        self.bytes[from.min(self.bytes.len())..]
            .iter()
            .take_while(|b| **b == c)
            .count()
    }

    fn line_end(&self) -> usize {
        self.text[self.at..]
            .find('\n')
            .map_or(self.bytes.len(), |end| self.at + end)
    }

    fn opaque(&mut self, from: usize) {
        let to = self.at.min(self.bytes.len());
        self.reading.opaque[from..to].fill(true);
    }

    /// Code up to the end of the file, or, inside a hole of an interpolated
    /// string (`depth` > 0), up to its closing brace.
    fn code(&mut self, depth: usize) -> Result<(), String> {
        if depth > 32 {
            return Err("strings are nested too deeply".into());
        }
        let mut braces = 0usize;
        while self.at < self.bytes.len() {
            let start = self.at;
            let c = self.bytes[self.at];
            if c == b'\n' {
                self.line_start = true;
                self.at += 1;
                continue;
            }
            // Space of any kind, as before a directive.
            let space = self
                .text
                .get(self.at..)
                .and_then(|rest| rest.chars().next())
                .filter(|c| c.is_whitespace());
            if let Some(space) = space {
                self.at += space.len_utf8();
                continue;
            }
            if c == b'#' {
                if !self.line_start || depth > 0 {
                    return Err("a `#` stands where no directive can".into());
                }
                self.at = self.line_end();
                harmless(&self.text[start + 1..self.at])?;
                self.reading.directive[start..self.at].fill(true);
                continue;
            }
            self.line_start = false;
            match c {
                b'/' if self.peek(1) == b'/' => {
                    self.at = self.line_end();
                    self.opaque(start);
                }
                b'/' if self.peek(1) == b'*' => {
                    let end = self.text[self.at + 2..].find("*/").ok_or(OPEN_END)?;
                    self.at += 2 + end + 2;
                    self.opaque(start);
                }
                b'\'' => {
                    self.at += 1;
                    self.quoted(b'\'')?;
                    self.opaque(start);
                }
                b'"' | b'$' | b'@' => {
                    if !self.string(depth)? {
                        self.at += 1;
                    }
                }
                b'{' => {
                    braces += 1;
                    self.at += 1;
                }
                b'}' => {
                    if braces == 0 && depth > 0 {
                        return Ok(());
                    }
                    braces = braces.saturating_sub(1);
                    self.at += 1;
                }
                _ => self.at += 1,
            }
        }
        if depth > 0 {
            return Err(OPEN_END.into());
        }
        Ok(())
    }

    /// Past the closing quote of a literal with `\` escapes, on one line.
    fn quoted(&mut self, quote: u8) -> Result<(), String> {
        loop {
            match self.peek(0) {
                0 | b'\n' => return Err(OPEN_END.into()),
                b'\\' => self.at += 2,
                c if c == quote => {
                    self.at += 1;
                    return Ok(());
                }
                _ => self.at += 1,
            }
        }
    }

    /// The string that starts here, if one does; the whole of an interpolated
    /// one is literal, holes included.
    fn string(&mut self, depth: usize) -> Result<bool, String> {
        let start = self.at;
        let prefix = self.bytes[start..]
            .iter()
            .take_while(|b| matches!(b, b'$' | b'@'))
            .count();
        let quote = start + prefix;
        if self.bytes.get(quote) != Some(&b'"') {
            return Ok(false);
        }
        let verbatim = self.bytes[start..quote].contains(&b'@');
        let dollars = self.bytes[start..quote]
            .iter()
            .filter(|b| **b == b'$')
            .count();
        let quotes = self.run(b'"', quote);
        if !verbatim && quotes >= 3 {
            self.at = quote + quotes;
            let end = "\"".repeat(quotes);
            let found = self.text[self.at..].find(&end).ok_or(OPEN_END)?;
            self.at += found + quotes;
        } else {
            self.at = quote + 1;
            loop {
                match self.peek(0) {
                    0 => return Err(OPEN_END.into()),
                    b'\n' if !verbatim => return Err(OPEN_END.into()),
                    b'\\' if !verbatim => self.at += 2,
                    b'"' if verbatim && self.peek(1) == b'"' => self.at += 2,
                    b'"' => {
                        self.at += 1;
                        break;
                    }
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
        }
        // `"x"u8`.
        if matches!(self.peek(0), b'u' | b'U') && self.peek(1) == b'8' {
            self.at += 2;
        }
        self.line_start = false;
        self.opaque(start);
        Ok(true)
    }
}

/// The directives that leave every line of code as it is. `line` is what
/// follows the `#`.
fn harmless(line: &str) -> Result<(), String> {
    let line = line.trim();
    let word = line.split_whitespace().next().unwrap_or("");
    let closes = || {
        Err(format!(
            "the directive `#{word}` is not a known harmless one"
        ))
    };
    // A compiler and a parser may end a comment opened here at other places.
    if line.contains("/*") {
        return closes();
    }
    if matches!(word, "region" | "endregion") {
        return Ok(());
    }
    let code = line.split("//").next().unwrap_or("");
    let words: Vec<&str> = code
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
        .collect();
    let fine = match words.as_slice() {
        ["nullable", "enable" | "disable" | "restore", rest @ ..] => {
            matches!(rest, [] | ["warnings" | "annotations"])
        }
        ["pragma", "warning", "disable" | "restore", codes @ ..] => codes
            .iter()
            .all(|c| c.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')),
        _ => false,
    };
    if fine { Ok(()) } else { closes() }
}
