use std::ops::Range;

pub const GLOBAL: u8 = 1;
pub const IGNORE_CASE: u8 = 2;
pub const MULTILINE: u8 = 4;
pub const UNICODE: u8 = 8;
pub const DOT_ALL: u8 = 16;
pub const STICKY: u8 = 32;
pub const INDICES: u8 = 64;
pub const UNICODE_SETS: u8 = 128;
pub const FLAGS: [(u8, u8); 8] = [
    (b'd', INDICES),
    (b'g', GLOBAL),
    (b'i', IGNORE_CASE),
    (b'm', MULTILINE),
    (b's', DOT_ALL),
    (b'u', UNICODE),
    (b'v', UNICODE_SETS),
    (b'y', STICKY),
];

#[derive(Debug)]
pub enum Error {
    Syntax(&'static str),
    Unsupported(&'static str),
    Depth,
}

pub fn flags(input: &[u16]) -> Result<u8, Error> {
    let mut result = 0;
    for &unit in input {
        let bit = FLAGS
            .iter()
            .find(|&&(name, _)| u16::from(name) == unit)
            .map(|&(_, bit)| bit)
            .ok_or(Error::Syntax("invalid regular expression flag"))?;
        if result & bit != 0 {
            return Err(Error::Syntax("duplicate regular expression flag"));
        }
        result |= bit;
    }
    if result & UNICODE != 0 && result & UNICODE_SETS != 0 {
        return Err(Error::Syntax("incompatible Unicode flags"));
    }
    if result & UNICODE_SETS != 0 {
        return Err(Error::Unsupported("regexp.unicode-sets"));
    }
    Ok(result)
}

#[derive(Debug)]
pub enum ClassItem {
    Range(u32, u32),
    Digit(bool),
    Space(bool),
    Word(bool),
    Property(Vec<u8>, bool),
}
#[derive(Debug)]
pub enum Expr {
    Sequence(Vec<Expr>),
    Alternate(Vec<Expr>),
    Class(Vec<ClassItem>, bool),
    Literal(u32),
    Any,
    Start,
    End,
    Boundary(bool),
    Backref(u32),
    NamedRef(Vec<u16>),
    Modifiers(u8, u8, Box<Expr>),
    Capture(u32, Box<Expr>),
    Look {
        positive: bool,
        backward: bool,
        body: Box<Expr>,
    },
    Repeat {
        body: Box<Expr>,
        count: Range<u32>,
        greedy: bool,
        captures: Range<u32>,
    },
}

pub struct Pattern {
    pub expression: Expr,
    pub captures: u32,
    pub names: Vec<Name>,
    pub branches: Vec<Branch>,
}

pub struct Name {
    pub label: Vec<u16>,
    pub group: u32,
    pub branch: usize,
}

pub struct Branch {
    pub parent: usize,
    pub region: usize,
}

struct Parser<'a> {
    rest: &'a [u16],
    captures: u32,
    total: u32,
    unicode: bool,
    named: bool,
    names: Vec<Name>,
    branches: Vec<Branch>,
    branch: usize,
}

fn count_captures(source: &[u16]) -> (u32, bool) {
    let mut class = false;
    let mut escaped = false;
    let mut count = 0;
    let mut named = false;
    for (i, &ch) in source.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            92 => escaped = true,
            91 => class = true,
            93 => class = false,
            40 if !class && source.get(i + 1) != Some(&63) => count += 1,
            40 if !class
                && source.get(i + 1..i + 3) == Some(&[63, 60])
                && !matches!(source.get(i + 3), None | Some(61 | 33)) =>
            {
                count += 1;
                named = true;
            }

            _ => {}
        }
    }
    (count, named)
}

pub fn parse(source: &[u16], flags: u8) -> Result<Pattern, Error> {
    let (total, named) = count_captures(source);
    let mut parser = Parser {
        rest: source,
        captures: 0,
        total,
        named,
        names: Vec::new(),
        branches: Vec::new(),
        branch: usize::MAX,
        unicode: flags & UNICODE != 0,
    };
    let expression = parser.disjunction(0)?;
    if !parser.rest.is_empty() {
        return Err(Error::Syntax("unmatched closing parenthesis"));
    }
    Ok(Pattern {
        expression,
        captures: parser.captures,
        names: parser.names,
        branches: parser.branches,
    })
}

impl Parser<'_> {
    fn take(&mut self) -> Option<u16> {
        let (&ch, rest) = self.rest.split_first()?;
        self.rest = rest;
        Some(ch)
    }

    fn eat(&mut self, ch: u8) -> bool {
        if self.rest.first() == Some(&u16::from(ch)) {
            self.take();
            true
        } else {
            false
        }
    }

    /// A pattern nests at most 128 groups (LLP 1189). The parser, the
    /// compiler and the tree's drop recurse once per level, so this bounds
    /// each of them.
    fn disjunction(&mut self, depth: usize) -> Result<Expr, Error> {
        if depth > 128 {
            return Err(Error::Depth);
        }
        let parent = self.branch;
        let region = self.branches.len();
        let mut alternatives = Vec::new();
        loop {
            self.branch = self.branches.len();
            self.branches.push(Branch { parent, region });
            alternatives.push(self.sequence(depth)?);
            if !self.eat(b'|') {
                self.branch = parent;
                return Ok(if alternatives.len() == 1 {
                    alternatives.pop().unwrap()
                } else {
                    Expr::Alternate(alternatives)
                });
            }
        }
    }

    fn sequence(&mut self, depth: usize) -> Result<Expr, Error> {
        let mut terms = Vec::new();
        while !matches!(self.rest.first(), None | Some(41 | 124)) {
            let first_capture = self.captures + 1;
            let ch = self.take().unwrap();
            let term = match ch {
                94 => Expr::Start,
                36 => Expr::End,
                46 => Expr::Any,
                40 => self.group(depth + 1)?,
                91 => self.class()?,
                92 => self.escape(false)?,
                42 | 43 | 63 => return Err(Error::Syntax("nothing to repeat")),
                123 => {
                    let tail = self.rest;
                    if self.braces().is_some() {
                        return Err(Error::Syntax("nothing to repeat"));
                    }
                    if self.unicode {
                        return Err(Error::Syntax("invalid quantifier"));
                    }
                    self.rest = tail;
                    Expr::Literal(123)
                }
                93 | 125 if self.unicode => {
                    return Err(Error::Syntax("unescaped syntax character"))
                }
                _ => Expr::Literal(self.code_point(ch)),
            };
            let assertion = matches!(term, Expr::Start | Expr::End | Expr::Boundary(_))
                || self.unicode && matches!(term, Expr::Look { .. });
            if let Some(count) = self.quantifier() {
                if assertion
                    || matches!(term, Expr::Look { backward: true, .. })
                    || count.start > count.end
                {
                    return Err(Error::Syntax("invalid quantifier"));
                }
                let greedy = !self.eat(b'?');
                terms.push(Expr::Repeat {
                    body: Box::new(term),
                    count,
                    greedy,
                    captures: first_capture..self.captures + 1,
                });
            } else {
                terms.push(term);
            }
        }
        Ok(if terms.len() == 1 {
            terms.pop().unwrap()
        } else {
            Expr::Sequence(terms)
        })
    }

    fn group(&mut self, depth: usize) -> Result<Expr, Error> {
        let mut capture = None;
        let mut look = None;
        let mut modifiers = None;
        if !self.eat(b'?') {
            capture = Some(self.next_capture());
        } else if self.eat(b':') {
        } else if self.eat(b'=') {
            look = Some((true, false));
        } else if self.eat(b'!') {
            look = Some((false, false));
        } else if self.eat(b'<') {
            if self.eat(b'=') {
                look = Some((true, true));
            } else if self.eat(b'!') {
                look = Some((false, true));
            } else {
                let label = self.identifier()?;
                let group = self.next_capture();
                self.names.push(Name {
                    label,
                    group,
                    branch: self.branch,
                });
                capture = Some(group);
            }
        } else if matches!(self.rest.first(), Some(105 | 109 | 115 | 45)) {
            modifiers = Some(self.modifier_prefix()?);
        } else {
            return Err(Error::Syntax("invalid regular expression group"));
        }
        let body = self.disjunction(depth)?;
        if !self.eat(b')') {
            return Err(Error::Syntax("unterminated group"));
        }
        Ok(match (capture, look, modifiers) {
            (Some(index), _, _) => Expr::Capture(index, Box::new(body)),
            (_, Some((positive, backward)), _) => Expr::Look {
                positive,
                backward,
                body: Box::new(body),
            },
            (_, _, Some((set, clear))) => Expr::Modifiers(set, clear, Box::new(body)),
            _ => body,
        })
    }

    fn modifier_prefix(&mut self) -> Result<(u8, u8), Error> {
        let mut set = 0;
        let mut clear = 0;
        let mut negative = false;
        loop {
            let bit = match self.take() {
                Some(105) => IGNORE_CASE,
                Some(109) => MULTILINE,
                Some(115) => DOT_ALL,
                Some(45) if !negative => {
                    negative = true;
                    continue;
                }
                Some(58) if (set | clear) != 0 => return Ok((set, clear)),
                _ => return Err(Error::Syntax("invalid regular expression modifiers")),
            };
            if (set | clear) & bit != 0 {
                return Err(Error::Syntax("duplicate regular expression modifier"));
            }
            if negative {
                clear |= bit;
            } else {
                set |= bit;
            }
        }
    }

    fn next_capture(&mut self) -> u32 {
        self.captures += 1;
        self.captures
    }

    fn identifier(&mut self) -> Result<Vec<u16>, Error> {
        let invalid = Error::Syntax("invalid regular expression group name");
        let mut name = Vec::new();
        while !self.eat(b'>') {
            let ch = match self.take() {
                Some(92) if self.eat(b'u') => self.unicode_escape(),
                Some(92) | None => None,
                Some(first) => Some(self.scalar(first)),
            }
            .ok_or(Error::Syntax("invalid regular expression group name"))?;
            if !crate::fold::identifier(ch, name.is_empty()) {
                return Err(invalid);
            }
            let scalar =
                char::from_u32(ch).ok_or(Error::Syntax("invalid regular expression group name"))?;
            name.extend_from_slice(scalar.encode_utf16(&mut [0; 2]));
        }
        if name.is_empty() {
            return Err(invalid);
        }
        Ok(name)
    }

    fn quantifier(&mut self) -> Option<Range<u32>> {
        Some(match self.rest.first()? {
            42 => {
                self.take();
                0..u32::MAX
            }
            43 => {
                self.take();
                1..u32::MAX
            }
            63 => {
                self.take();
                0..1
            }
            123 => {
                let rest = self.rest;
                self.take();
                if let Some(range) = self.braces() {
                    return Some(range);
                }
                self.rest = rest;
                return None;
            }
            _ => return None,
        })
    }

    fn braces(&mut self) -> Option<Range<u32>> {
        let min = self.decimal()?;
        let max = if self.eat(b',') {
            self.decimal().unwrap_or(u32::MAX)
        } else {
            min
        };
        self.eat(b'}').then_some(min..max)
    }

    fn decimal(&mut self) -> Option<u32> {
        let mut n = digit(*self.rest.first()?, 10)?;
        self.take();
        while let Some(d) = self.rest.first().and_then(|&ch| digit(ch, 10)) {
            self.take();
            n = n.saturating_mul(10).saturating_add(d).min(u32::MAX - 1);
        }
        Some(n)
    }

    fn escape(&mut self, class: bool) -> Result<Expr, Error> {
        let at = self.rest;
        let Some(ch) = self.take() else {
            return Err(Error::Syntax("unterminated escape"));
        };
        let expression = match ch {
            98 if !class => Expr::Boundary(true),
            66 if !class => Expr::Boundary(false),
            68 | 100 => Expr::Class(vec![ClassItem::Digit(ch == 100)], false),
            83 | 115 => Expr::Class(vec![ClassItem::Space(ch == 115)], false),
            87 | 119 => Expr::Class(vec![ClassItem::Word(ch == 119)], false),
            98 => Expr::Literal(8),
            102 => Expr::Literal(12),
            110 => Expr::Literal(10),
            114 => Expr::Literal(13),
            116 => Expr::Literal(9),
            118 => Expr::Literal(11),
            107 if !class && (self.named || self.unicode) => {
                if !self.eat(b'<') {
                    return Err(Error::Syntax("invalid named backreference"));
                }
                Expr::NamedRef(self.identifier()?)
            }
            107 if class && self.named => return Err(Error::Syntax("invalid class escape")),
            112 | 80 if self.unicode => {
                let invalid = || Error::Syntax("invalid Unicode property escape");
                if !self.eat(b'{') {
                    return Err(invalid());
                }
                let mut spelling = Vec::new();
                while let Some(&unit @ (48..=57 | 65..=90 | 97..=122 | 61 | 95)) = self.rest.first()
                {
                    self.take();
                    spelling.push(unit as u8);
                }
                if spelling.is_empty() || !self.eat(b'}') {
                    return Err(invalid());
                }
                Expr::Class(vec![ClassItem::Property(spelling, ch == 112)], false)
            }
            120 | 117 => {
                let hex = if ch == 117 && self.unicode {
                    self.unicode_escape()
                } else {
                    self.hex(if ch == 120 { 2 } else { 4 })
                };
                if self.unicode && hex.is_none() {
                    return Err(Error::Syntax("invalid Unicode or hexadecimal escape"));
                }
                Expr::Literal(hex.unwrap_or(u32::from(ch)))
            }
            99 => {
                // Digits and `_` are control letters only in a class
                // without `u` (ECMA-262 B.1.2, ClassControlLetter).
                let letter = self.rest.first().copied().filter(|&c| {
                    matches!(c, 65..=90 | 97..=122)
                        || class && !self.unicode && matches!(c, 48..=57 | 95)
                });
                if let Some(letter) = letter {
                    self.take();
                    Expr::Literal(u32::from(letter % 32))
                } else if self.unicode {
                    return Err(Error::Syntax("invalid control escape"));
                } else {
                    // `\` alone, with `c` left to begin the next term or
                    // class atom (ECMA-262 B.1.2, `\ [lookahead = c]`).
                    self.rest = at;
                    Expr::Literal(92)
                }
            }
            48..=57 => {
                let tail = self.rest;
                let first = u32::from(ch - 48);
                if first != 0 && !class {
                    let mut n = first;
                    while let Some(d) = self.rest.first().and_then(|&c| digit(c, 10)) {
                        self.take();
                        n = n.saturating_mul(10).saturating_add(d);
                    }
                    if n <= self.total {
                        return Ok(Expr::Backref(n));
                    }
                    self.rest = tail;
                }
                if self.unicode
                    && (first != 0 || self.rest.first().is_some_and(|&c| digit(c, 10).is_some()))
                {
                    return Err(Error::Syntax("invalid decimal escape"));
                }
                if first >= 8 {
                    return Ok(Expr::Literal(u32::from(ch)));
                }
                let mut n = first;
                for _ in 0..if first < 4 { 2 } else { 1 } {
                    let Some(d) = self.rest.first().and_then(|&c| digit(c, 8)) else {
                        break;
                    };
                    self.take();
                    n = 8 * n + d;
                }
                Expr::Literal(n)
            }
            _ if !self.unicode
                || matches!(ch, 36 | 40..=43 | 46 | 47 | 63 | 91..=94 | 123..=125)
                || class && ch == 45 =>
            {
                Expr::Literal(u32::from(ch))
            }
            _ => return Err(Error::Syntax("invalid identity escape")),
        };
        Ok(expression)
    }

    fn code_point(&mut self, first: u16) -> u32 {
        if self.unicode {
            self.scalar(first)
        } else {
            first.into()
        }
    }

    fn scalar(&mut self, first: u16) -> u32 {
        if let Some(point) = self.rest.first().and_then(|&next| decode_pair(first, next)) {
            self.take();
            point
        } else {
            first.into()
        }
    }

    fn hex(&mut self, count: usize) -> Option<u32> {
        let result = self
            .rest
            .get(..count)?
            .iter()
            .try_fold(0, |value, &ch| Some(value * 16 + digit(ch, 16)?))?;
        self.rest = &self.rest[count..];
        Some(result)
    }

    fn unicode_escape(&mut self) -> Option<u32> {
        if self.eat(b'{') {
            let mut point = digit(self.take()?, 16)?;
            while let Some(next) = self.rest.first().and_then(|&ch| digit(ch, 16)) {
                self.take();
                point = point.saturating_mul(16).saturating_add(next);
            }
            return (self.eat(b'}') && point <= 0x10ffff).then_some(point);
        }
        let first = self.hex(4)?;
        if (0xd800..=0xdbff).contains(&first) {
            let tail = self.rest;
            if self.eat(92) && self.eat(b'u') {
                if let Some(pair) = self
                    .hex(4)
                    .and_then(|n| decode_pair(first as u16, n as u16))
                {
                    return Some(pair);
                }
            }
            self.rest = tail;
        }
        Some(first)
    }

    fn class(&mut self) -> Result<Expr, Error> {
        let invert = self.eat(b'^');
        let mut items = Vec::new();
        while !self.eat(b']') {
            let first = self.class_item()?;
            if self.rest.first() == Some(&45) && !matches!(self.rest.get(1), None | Some(93)) {
                self.take();
                let second = self.class_item()?;
                match (first.as_slice(), second.as_slice()) {
                    ([ClassItem::Range(x, _)], [ClassItem::Range(y, _)]) => {
                        if x > y {
                            return Err(Error::Syntax("reversed character class range"));
                        }
                        items.push(ClassItem::Range(*x, *y));
                    }
                    _ if self.unicode => {
                        return Err(Error::Syntax("invalid character class endpoint"))
                    }
                    _ => {
                        items.extend(first);
                        items.push(ClassItem::Range(45, 45));
                        items.extend(second);
                    }
                }
            } else {
                items.extend(first);
            }
        }
        Ok(Expr::Class(items, invert))
    }

    fn class_item(&mut self) -> Result<Vec<ClassItem>, Error> {
        let ch = self
            .take()
            .ok_or(Error::Syntax("unterminated character class"))?;
        if ch != 92 {
            let ch = self.code_point(ch);
            return Ok(vec![ClassItem::Range(ch, ch)]);
        }
        Ok(match self.escape(true)? {
            Expr::Literal(x) => vec![ClassItem::Range(x, x)],
            Expr::Class(items, false) => items,
            _ => return Err(Error::Syntax("invalid class escape")),
        })
    }
}

fn digit(ch: u16, base: u32) -> Option<u32> {
    let digit = match ch {
        48..=57 => ch - 48,
        65..=70 => ch - 55,
        97..=102 => ch - 87,
        _ => return None,
    };
    (u32::from(digit) < base).then_some(digit.into())
}

pub fn decode_pair(high: u16, low: u16) -> Option<u32> {
    if !(0xd800..=0xdbff).contains(&high) || !(0xdc00..=0xdfff).contains(&low) {
        return None;
    }
    Some(0x10000 + (u32::from(high - 0xd800) << 10) + u32::from(low - 0xdc00))
}
