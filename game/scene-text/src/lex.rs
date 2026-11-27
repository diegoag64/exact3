//! Tokens of K2's grammar (LLP 1183.004): words, strings and punctuation, with
//! indentation as `Indent` and `Dedent`. Inside brackets, braces and parentheses a
//! value continues across lines, so no newline or indentation is read there.

use crate::{Fault, Pos, Seed, Seeds, WORD};

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    /// A run of letters, digits, `_` and `.`: a name, a key, a number, a duration
    /// (`5s`) or hex digits; the parser and the checker read which.
    Word(String),
    Str(String),
    Punct(char),
    Nl,
    Indent,
    Dedent,
    End,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub at: Pos,
    /// Its bytes in the file, from the first to past the last.
    pub span: (usize, usize),
}

/// The tokens of one file, and each fault its text has.
pub fn lex(text: &str, faults: &mut Vec<(Pos, Fault)>, seeds: Seeds) -> Vec<Token> {
    let mut l = Lexer {
        chars: text.chars().collect(),
        i: 0,
        byte: 0,
        line: 1,
        col: 1,
        out: Vec::new(),
        levels: vec![0],
        depth: 0,
        seeds,
    };
    l.run(faults);
    l.out
}

/// A character as a refusal names it: in backticks, or by its code point where
/// it has no glyph.
fn shown(c: char) -> String {
    match c.is_control() {
        true => format!("U+{:04X}", c as u32),
        false => format!("`{c}`"),
    }
}

struct Lexer {
    chars: Vec<char>,
    i: usize,
    byte: usize,
    line: u32,
    col: u32,
    out: Vec<Token>,
    levels: Vec<usize>,
    depth: i32,
    seeds: Seeds,
}

impl Lexer {
    /// The character `n` ahead, or `None` at the end of the input. A NUL in the
    /// text is a character like any other, and refused where it stands.
    fn ahead(&self, n: usize) -> Option<char> {
        self.chars.get(self.i + n).copied()
    }

    /// [`Lexer::ahead`], with the end of the input read as a newline.
    fn peek(&self, n: usize) -> char {
        self.ahead(n).unwrap_or('\n')
    }

    /// Passes over the rest of a line, leaving its newline.
    fn rest_of_line(&mut self) {
        while self.ahead(0).is_some_and(|c| c != '\n') {
            self.bump();
        }
    }

    /// Takes the next character; past the end, a NUL that moves nothing.
    fn bump(&mut self) -> char {
        let Some(c) = self.ahead(0) else {
            return '\0';
        };
        self.i += 1;
        self.byte += c.len_utf8();
        if c == '\n' {
            (self.line, self.col) = (self.line + 1, 1);
        } else {
            self.col += 1;
        }
        c
    }

    fn at(&self) -> Pos {
        Pos {
            line: self.line,
            col: self.col,
        }
    }

    /// Pushes a token begun at `at` and byte `from` and ending here.
    fn push(&mut self, tok: Tok, at: Pos, from: usize) {
        let span = (from, self.byte);
        self.out.push(Token { tok, at, span });
    }

    fn run(&mut self, faults: &mut Vec<(Pos, Fault)>) {
        let mut line_start = true;
        while self.i < self.chars.len() {
            if line_start && self.depth <= 0 {
                if !self.indent(faults) {
                    continue;
                }
                line_start = false;
            }
            let (at, c, from) = (self.at(), self.peek(0), self.byte);
            match c {
                '\n' => {
                    self.bump();
                    if self.depth <= 0 {
                        self.push(Tok::Nl, at, from);
                        line_start = true;
                    }
                }
                ' ' | '\r' => {
                    self.bump();
                }
                '\t' => {
                    self.bump();
                    faults.push((
                        at,
                        Fault::syntax("a tab", "indent and separate with spaces"),
                    ));
                }
                '/' if self.peek(1) == '/' => self.rest_of_line(),
                '"' => self.string(faults),
                c if c.is_ascii_alphanumeric() || c == '_' => self.word(faults),
                '{' | '[' | '(' | '}' | ']' | ')' | ',' | ':' | '@' | '$' | '#' | '/' | '-' => {
                    self.depth += matches!(c, '{' | '[' | '(') as i32;
                    self.depth -= matches!(c, '}' | ']' | ')') as i32;
                    self.bump();
                    self.push(Tok::Punct(c), at, from);
                }
                '\0' if self.seeds.has(Seed::NulIgnored) => {
                    self.bump();
                }
                c => {
                    self.bump();
                    faults.push((at, Fault::syntax(&shown(c), "remove it")));
                }
            }
        }
        let (at, end) = (self.at(), self.byte);
        if !matches!(self.out.last().map(|t| &t.tok), None | Some(Tok::Nl)) {
            self.push(Tok::Nl, at, end);
        }
        while self.levels.len() > 1 {
            self.levels.pop();
            self.push(Tok::Dedent, at, end);
        }
        self.push(Tok::End, at, end);
    }

    /// Reads a line's indentation and writes the change of level. False for a
    /// line that holds nothing, which changes no level.
    fn indent(&mut self, faults: &mut Vec<(Pos, Fault)>) -> bool {
        let mut n = 0;
        while self.peek(n) == ' ' {
            n += 1;
        }
        let rest = (self.peek(n), self.peek(n + 1));
        if matches!(rest, ('\n', _) | ('\r', _) | ('/', '/')) {
            self.rest_of_line();
            if self.ahead(0).is_some() {
                self.bump();
            }
            return false;
        }
        for _ in 0..n {
            self.bump();
        }
        let (at, from) = (self.at(), self.byte);
        let top = self.levels.last().copied().unwrap_or(0);
        if n % 2 == 1 || n > top + 2 || (n < top && !self.levels.contains(&n)) {
            let found = format!("an indentation of {n} spaces");
            faults.push((at, Fault::syntax(&found, "indent by two spaces a level")));
        } else if n == top + 2 {
            self.levels.push(n);
            self.push(Tok::Indent, at, from);
        } else {
            while self.levels.last().is_some_and(|l| *l > n) {
                self.levels.pop();
                self.push(Tok::Dedent, at, from);
            }
        }
        true
    }

    /// A word, or past [`WORD`] bytes a refusal and the rest of it passed over.
    fn word(&mut self, faults: &mut Vec<(Pos, Fault)>) {
        let (at, from) = (self.at(), self.byte);
        let mut word = String::new();
        let number = self.peek(0).is_ascii_digit();
        let bounded = !self.seeds.has(Seed::WordsUnbounded);
        loop {
            let c = self.peek(0);
            let exponent = number
                && matches!(c, '+' | '-')
                && matches!(word.chars().last(), Some('e' | 'E'))
                && !word.starts_with("0x")
                && self.peek(1).is_ascii_digit();
            if !(c.is_ascii_alphanumeric() || c == '_' || c == '.' || exponent) {
                break;
            }
            if bounded && word.len() == WORD {
                while self.peek(0).is_ascii_alphanumeric() || matches!(self.peek(0), '_' | '.') {
                    self.bump();
                }
                let message = format!("a word is longer than {WORD} bytes, the ceiling of a word");
                let fault = Fault::new("K-syntax", message, "shorten it".into());
                return faults.push((at, fault.expected(format!("at most {WORD} bytes"))));
            }
            word.push(self.bump());
        }
        self.push(Tok::Word(word), at, from);
    }

    fn string(&mut self, faults: &mut Vec<(Pos, Fault)>) {
        let (at, from) = (self.at(), self.byte);
        self.bump();
        let mut text = String::new();
        loop {
            let (here, c) = (self.at(), self.ahead(0));
            match c.unwrap_or('\n') {
                '"' => {
                    self.bump();
                    break;
                }
                '\0' => {
                    self.bump();
                    faults.push((here, Fault::syntax(&shown('\0'), "remove it")));
                }
                '\n' => {
                    faults.push((
                        here,
                        Fault::syntax("a string with no end", "close it with `\"`"),
                    ));
                    break;
                }
                '\\' => {
                    self.bump();
                    match self.bump() {
                        '"' => text.push('"'),
                        '\\' => text.push('\\'),
                        'n' => text.push('\n'),
                        'u' if self.peek(0) == '{' => {
                            self.bump();
                            let mut hex = String::new();
                            while self.peek(0).is_ascii_hexdigit() {
                                hex.push(self.bump());
                            }
                            let close = self.bump() == '}';
                            let c = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32);
                            match c.filter(|_| close) {
                                Some(c) => text.push(c),
                                None => faults.push((
                                    here,
                                    Fault::syntax(
                                        "an escape",
                                        "write `\\u{…}` with a scalar value in hex",
                                    ),
                                )),
                            }
                        }
                        _ => faults.push((
                            here,
                            Fault::syntax(
                                "an escape",
                                "escape with `\\\"`, `\\\\`, `\\n` or `\\u{…}`",
                            ),
                        )),
                    }
                }
                _ => text.push(self.bump()),
            }
        }
        self.push(Tok::Str(text), at, from);
    }
}
