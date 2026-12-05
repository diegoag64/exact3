//! Recursive-descent ES2024 RegExp parser and AST.

use crate::regexp::{
    CharClass, ClassSetExpr, FLAG_I, FLAG_M, FLAG_S, FLAG_U, FLAG_V, MAX_CAPTURES,
};
use crate::regexp_unicode::UnicodeProperty;

#[derive(Clone, Debug)]
pub(crate) enum Ast {
    Empty,
    Seq(Vec<Ast>),
    Alt(Vec<Ast>),
    Lit(u16),
    Dot,
    Class(CharClass),
    Digit(bool),
    Word(bool),
    Space(bool),
    AnchorStart,
    AnchorEnd,
    WordBoundary(bool),
    Backref(usize),
    NamedBackref(String),
    Group {
        index: Option<usize>,
        inner: Box<Ast>,
    },
    Repeat {
        inner: Box<Ast>,
        min: usize,
        max: Option<usize>,
        greedy: bool,
    },
    Lookaround {
        inner: Box<Ast>,
        positive: bool,
        behind: bool,
    },
    ModGroup {
        flags: u32,
        inner: Box<Ast>,
    },
}

pub(crate) struct Parser {
    pub(crate) units: Vec<u16>,
    pub(crate) pos: usize,
    flags: u32,
    pub(crate) has_modifiers: bool,
    pub(crate) num_captures: usize, // starts at 1 (group 0 is whole match)
    pub(crate) named_groups: Vec<(String, usize)>,
}

impl Parser {
    pub(crate) fn new(source: &str, flags: u32) -> Self {
        Self {
            units: source.encode_utf16().collect(),
            pos: 0,
            flags,
            has_modifiers: false,
            num_captures: 1,
            named_groups: Vec::new(),
        }
    }

    fn peek(&self) -> Option<u16> {
        self.units.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u16> {
        let u = self.units.get(self.pos).copied()?;
        self.pos += 1;
        Some(u)
    }

    fn icase(&self) -> bool {
        (self.flags & FLAG_I) != 0
    }

    fn unicode(&self) -> bool {
        (self.flags & (FLAG_U | FLAG_V)) != 0
    }

    fn unicode_sets(&self) -> bool {
        (self.flags & FLAG_V) != 0
    }

    fn parse_unicode_property(&mut self, negated: bool) -> Result<(UnicodeProperty, bool), String> {
        if !self.unicode() {
            return Err("Unicode property escapes require the 'u' flag in RegExp".into());
        }
        if self.bump() != Some(b'{' as u16) {
            return Err("Invalid Unicode property escape in RegExp: expected '{'".into());
        }
        let mut spec = String::new();
        while let Some(u) = self.bump() {
            if u == b'}' as u16 {
                if spec.is_empty() {
                    return Err("Empty Unicode property escape in RegExp".into());
                }
                let prop = UnicodeProperty::parse(&spec)?;
                return Ok((prop, negated));
            }
            if u > 0x7F {
                return Err("Invalid character in Unicode property escape".into());
            }
            spec.push(u as u8 as char);
        }
        Err("Unterminated Unicode property escape in RegExp".into())
    }

    pub(crate) fn parse_disjunction(&mut self) -> Result<Ast, String> {
        let mut alts = vec![self.parse_alternative()?];
        while self.peek() == Some(b'|' as u16) {
            self.pos += 1;
            alts.push(self.parse_alternative()?);
        }
        if alts.len() == 1 {
            Ok(alts.pop().unwrap())
        } else {
            Ok(Ast::Alt(alts))
        }
    }

    fn parse_alternative(&mut self) -> Result<Ast, String> {
        let mut seq = Vec::new();
        while let Some(u) = self.peek() {
            if u == b'|' as u16 || u == b')' as u16 {
                break;
            }
            let atom = self.parse_term()?;
            seq.push(atom);
        }
        match seq.len() {
            0 => Ok(Ast::Empty),
            1 => Ok(seq.pop().unwrap()),
            _ => Ok(Ast::Seq(seq)),
        }
    }

    fn parse_term(&mut self) -> Result<Ast, String> {
        let atom = match self.peek().unwrap() {
            0x5E => {
                self.pos += 1;
                return Ok(Ast::AnchorStart);
            }
            0x24 => {
                self.pos += 1;
                return Ok(Ast::AnchorEnd);
            }
            0x2E => {
                self.pos += 1;
                Ast::Dot
            }
            0x28 => self.parse_group()?,
            0x5B => self.parse_class()?,
            0x5C => self.parse_escape(false)?,
            0x2A | 0x2B | 0x3F => {
                return Err("Nothing to repeat in RegExp".into());
            }
            _ => {
                let u = self.bump().unwrap();
                Ast::Lit(u)
            }
        };
        if matches!(atom, Ast::WordBoundary(_)) {
            return Ok(atom);
        }
        if let Some((min, max, greedy)) = self.try_parse_quantifier() {
            Ok(Ast::Repeat {
                inner: Box::new(atom),
                min,
                max,
                greedy,
            })
        } else {
            Ok(atom)
        }
    }

    fn parse_group(&mut self) -> Result<Ast, String> {
        self.pos += 1; // '('
        if self.peek() == Some(b'?' as u16) {
            self.pos += 1;
            match self.peek() {
                Some(c) if c == b':' as u16 => {
                    self.pos += 1;
                    let inner = self.parse_disjunction()?;
                    self.expect(b')')?;
                    return Ok(Ast::Group {
                        index: None,
                        inner: Box::new(inner),
                    });
                }
                Some(c) if c == b'=' as u16 || c == b'!' as u16 => {
                    let positive = c == b'=' as u16;
                    self.pos += 1;
                    let inner = self.parse_disjunction()?;
                    self.expect(b')')?;
                    return Ok(Ast::Lookaround {
                        inner: Box::new(inner),
                        positive,
                        behind: false,
                    });
                }
                Some(c) if c == b'<' as u16 => {
                    self.pos += 1;
                    match self.peek() {
                        Some(c2) if c2 == b'=' as u16 || c2 == b'!' as u16 => {
                            let positive = c2 == b'=' as u16;
                            self.pos += 1;
                            let inner = self.parse_disjunction()?;
                            self.expect(b')')?;
                            return Ok(Ast::Lookaround {
                                inner: Box::new(inner),
                                positive,
                                behind: true,
                            });
                        }
                        _ => {
                            let name = self.parse_group_name()?;
                            if self.num_captures >= MAX_CAPTURES {
                                return Err("Too many RegExp capture groups".into());
                            }
                            let idx = self.num_captures;
                            self.num_captures += 1;
                            self.named_groups.push((name, idx));
                            let inner = self.parse_disjunction()?;
                            self.expect(b')')?;
                            return Ok(Ast::Group {
                                index: Some(idx),
                                inner: Box::new(inner),
                            });
                        }
                    }
                }
                Some(c)
                    if c == b'i' as u16
                        || c == b'm' as u16
                        || c == b's' as u16
                        || c == b'-' as u16 =>
                {
                    let mut add_mask = 0u32;
                    let mut rem_mask = 0u32;
                    let mut in_rem = false;
                    loop {
                        let Some(ch) = self.bump() else {
                            return Err("Unterminated RegExp modifier group".into());
                        };
                        if ch == b':' as u16 {
                            break;
                        }
                        if ch == b'-' as u16 {
                            if in_rem {
                                return Err("Duplicate '-' in RegExp modifier group".into());
                            }
                            in_rem = true;
                            continue;
                        }
                        let bit = match ch {
                            x if x == b'i' as u16 => FLAG_I,
                            x if x == b'm' as u16 => FLAG_M,
                            x if x == b's' as u16 => FLAG_S,
                            _ => return Err("Invalid RegExp modifier flag".into()),
                        };
                        if in_rem {
                            if (rem_mask & bit) != 0 || (add_mask & bit) != 0 {
                                return Err("Duplicate RegExp modifier flag".into());
                            }
                            rem_mask |= bit;
                        } else {
                            if (add_mask & bit) != 0 {
                                return Err("Duplicate RegExp modifier flag".into());
                            }
                            add_mask |= bit;
                        }
                    }
                    if add_mask == 0 && rem_mask == 0 {
                        return Err("Empty RegExp modifier group".into());
                    }
                    let prev = self.flags;
                    let new_flags = (prev | add_mask) & !rem_mask;
                    self.flags = new_flags;
                    self.has_modifiers = true;
                    let inner = self.parse_disjunction()?;
                    self.flags = prev;
                    self.expect(b')')?;
                    return Ok(Ast::ModGroup {
                        flags: new_flags,
                        inner: Box::new(inner),
                    });
                }
                _ => return Err("Invalid RegExp group specifier".into()),
            }
        }
        if self.num_captures >= MAX_CAPTURES {
            return Err("Too many RegExp capture groups".into());
        }
        let idx = self.num_captures;
        self.num_captures += 1;
        let inner = self.parse_disjunction()?;
        self.expect(b')')?;
        Ok(Ast::Group {
            index: Some(idx),
            inner: Box::new(inner),
        })
    }

    fn parse_group_name(&mut self) -> Result<String, String> {
        let mut out = String::new();
        while let Some(u) = self.bump() {
            if u == b'>' as u16 {
                if out.is_empty() {
                    return Err("Empty RegExp group name".into());
                }
                return Ok(out);
            }
            out.push(char::from_u32(u as u32).unwrap_or('\u{FFFD}'));
        }
        Err("Unterminated RegExp group name".into())
    }

    fn expect(&mut self, ch: u8) -> Result<(), String> {
        if self.bump() == Some(ch as u16) {
            Ok(())
        } else {
            Err(format!("Expected '{}' in RegExp", ch as char))
        }
    }

    fn parse_class(&mut self) -> Result<Ast, String> {
        if self.unicode_sets() {
            let (cc, strings) = self.parse_v_class()?;
            if strings.is_empty() {
                return Ok(Ast::Class(cc));
            }
            let mut alts = Vec::with_capacity(strings.len() + 1);
            let mut sorted = strings;
            sorted.sort_by_key(|s| std::cmp::Reverse(s.len()));
            for seq in sorted {
                let mut items = Vec::with_capacity(seq.len());
                for cp in seq {
                    push_cp_lits(&mut items, cp);
                }
                alts.push(if items.is_empty() {
                    Ast::Empty
                } else if items.len() == 1 {
                    items.pop().unwrap()
                } else {
                    Ast::Seq(items)
                });
            }
            alts.push(Ast::Class(cc));
            return Ok(Ast::Alt(alts));
        }
        self.pos += 1; // '['
        let negated = if self.peek() == Some(b'^' as u16) {
            self.pos += 1;
            true
        } else {
            false
        };
        let icase = self.icase();
        let mut cc = CharClass::new(negated, icase);
        let mut pending: Option<u32> = None;

        while let Some(u) = self.peek() {
            if u == b']' as u16 {
                self.pos += 1;
                if let Some(p) = pending {
                    cc.add_cp(p, icase);
                }
                return Ok(Ast::Class(cc));
            }
            if u == b'-' as u16
                && let Some(lo) = pending.take()
                && self.units.get(self.pos + 1).copied() != Some(b']' as u16)
            {
                self.pos += 1; // '-'
                if let Some(hi) = self.parse_class_atom(&mut cc, icase)? {
                    if lo > hi {
                        return Err("Range out of order in RegExp character class".into());
                    }
                    cc.add_cp_range(lo, hi, icase);
                } else {
                    cc.add_cp(lo, icase);
                    cc.add_unit(b'-' as u16, icase);
                }
                continue;
            }
            if let Some(p) = pending.take() {
                cc.add_cp(p, icase);
            }
            pending = self.parse_class_atom(&mut cc, icase)?;
        }
        Err("Unterminated RegExp character class".into())
    }

    /// ES2024 `/v` (`unicodeSets`) character class supporting nested `[...]`, `--`, `&&`, `\q{...}`, and properties of strings.
    fn parse_v_class(&mut self) -> Result<(CharClass, Vec<Vec<u32>>), String> {
        self.pos += 1; // '['
        let negated = if self.peek() == Some(b'^' as u16) {
            self.pos += 1;
            true
        } else {
            false
        };
        let icase = self.icase();
        let mut mode: u8 = 0; // 0=union, 1=intersect(&&), 2=diff(--)
        let mut items: Vec<CharClass> = Vec::new();
        let mut item_strs: Vec<Vec<Vec<u32>>> = Vec::new();
        let mut cur = CharClass::new(false, icase);
        let mut cur_strs: Vec<Vec<u32>> = Vec::new();
        let mut has_cur = false;
        let mut pending: Option<u32> = None;

        let flush_cur = |items: &mut Vec<CharClass>,
                         item_strs: &mut Vec<Vec<Vec<u32>>>,
                         cur: &mut CharClass,
                         cur_strs: &mut Vec<Vec<u32>>,
                         has_cur: &mut bool,
                         pending: &mut Option<u32>| {
            if let Some(p) = pending.take() {
                cur.add_cp(p, icase);
                *has_cur = true;
            }
            if *has_cur || !cur_strs.is_empty() {
                items.push(std::mem::replace(cur, CharClass::new(false, icase)));
                item_strs.push(std::mem::take(cur_strs));
                *has_cur = false;
            }
        };

        while let Some(u) = self.peek() {
            if u == b']' as u16 {
                self.pos += 1;
                flush_cur(
                    &mut items,
                    &mut item_strs,
                    &mut cur,
                    &mut cur_strs,
                    &mut has_cur,
                    &mut pending,
                );
                let strings: Vec<Vec<u32>> = match mode {
                    0 => {
                        let mut all = Vec::new();
                        for v in item_strs {
                            for s in v {
                                if !all.contains(&s) {
                                    all.push(s);
                                }
                            }
                        }
                        all
                    }
                    1 => {
                        if item_strs.is_empty() {
                            Vec::new()
                        } else {
                            let mut kept = Vec::new();
                            for s in &item_strs[0] {
                                if item_strs[1..].iter().all(|v| v.contains(s)) && !kept.contains(s)
                                {
                                    kept.push(s.clone());
                                }
                            }
                            kept
                        }
                    }
                    _ => {
                        if item_strs.is_empty() {
                            Vec::new()
                        } else {
                            let mut kept = Vec::new();
                            for s in &item_strs[0] {
                                if !item_strs[1..].iter().any(|v| v.contains(s))
                                    && !kept.contains(s)
                                {
                                    kept.push(s.clone());
                                }
                            }
                            kept
                        }
                    }
                };
                if negated && !strings.is_empty() {
                    return Err(
                        "Negated character class cannot contain strings in /v RegExp".into(),
                    );
                }
                let out = if mode == 0
                    && items.len() == 1
                    && !items[0].negated
                    && items[0].set_expr.is_none()
                {
                    let mut single = items.pop().unwrap();
                    single.negated = negated;
                    single
                } else {
                    let mut cc = CharClass::new(negated, icase);
                    cc.set_expr = Some(Box::new(match mode {
                        1 => ClassSetExpr::Intersect(items),
                        2 => ClassSetExpr::Diff(items),
                        _ => ClassSetExpr::Union(items),
                    }));
                    cc
                };
                return Ok((out, strings));
            }
            // Set operators: `&&` and `--`
            let next_u = self.units.get(self.pos + 1).copied();
            if u == b'&' as u16 && next_u == Some(b'&' as u16) {
                if mode == 2 {
                    return Err("Cannot mix '&&' and '--' in /v RegExp class".into());
                }
                flush_cur(
                    &mut items,
                    &mut item_strs,
                    &mut cur,
                    &mut cur_strs,
                    &mut has_cur,
                    &mut pending,
                );
                if items.is_empty() {
                    return Err("Missing left operand for '&&' in /v RegExp class".into());
                }
                mode = 1;
                self.pos += 2;
                continue;
            }
            if u == b'-' as u16 && next_u == Some(b'-' as u16) {
                if mode == 1 {
                    return Err("Cannot mix '--' and '&&' in /v RegExp class".into());
                }
                flush_cur(
                    &mut items,
                    &mut item_strs,
                    &mut cur,
                    &mut cur_strs,
                    &mut has_cur,
                    &mut pending,
                );
                if items.is_empty() {
                    return Err("Missing left operand for '--' in /v RegExp class".into());
                }
                mode = 2;
                self.pos += 2;
                continue;
            }
            // Reject reserved double punctuators in /v classes
            if next_u == Some(u)
                && matches!(
                    u as u8,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'*'
                        | b'+'
                        | b','
                        | b'.'
                        | b':'
                        | b';'
                        | b'<'
                        | b'='
                        | b'>'
                        | b'?'
                        | b'@'
                        | b'^'
                        | b'`'
                        | b'~'
                )
                && u < 128
            {
                return Err("Invalid reserved double punctuator in /v RegExp class".into());
            }
            // Nested `[...]`
            if u == b'[' as u16 {
                flush_cur(
                    &mut items,
                    &mut item_strs,
                    &mut cur,
                    &mut cur_strs,
                    &mut has_cur,
                    &mut pending,
                );
                let (sub_cc, sub_strs) = self.parse_v_class()?;
                items.push(sub_cc);
                item_strs.push(sub_strs);
                continue;
            }
            // Range `a-z`
            if u == b'-' as u16 {
                if let Some(lo) = pending.take() {
                    self.pos += 1;
                    let Some(hi) =
                        self.parse_v_class_atom(&mut cur, &mut has_cur, &mut cur_strs, icase)?
                    else {
                        return Err("Invalid character range in /v RegExp class".into());
                    };
                    if lo > hi {
                        return Err("Range out of order in RegExp character class".into());
                    }
                    cur.add_cp_range(lo, hi, icase);
                    has_cur = true;
                    continue;
                }
                return Err("Unescaped '-' in /v RegExp class".into());
            }
            // Unescaped single ClassSetSyntaxCharacter
            if u < 128 && matches!(u as u8, b'(' | b')' | b'{' | b'}' | b'/' | b'|') {
                return Err("Unescaped syntax character in /v RegExp class".into());
            }
            if let Some(p) = pending.take() {
                cur.add_cp(p, icase);
                has_cur = true;
            }
            if mode != 0 && u == b'\\' as u16 {
                flush_cur(
                    &mut items,
                    &mut item_strs,
                    &mut cur,
                    &mut cur_strs,
                    &mut has_cur,
                    &mut pending,
                );
                let mut atom_cc = CharClass::new(false, icase);
                let mut atom_strs = Vec::new();
                let mut atom_has = false;
                if let Some(cp) =
                    self.parse_v_class_atom(&mut atom_cc, &mut atom_has, &mut atom_strs, icase)?
                {
                    atom_cc.add_cp(cp, icase);
                    atom_has = true;
                }
                if atom_has || !atom_strs.is_empty() {
                    items.push(atom_cc);
                    item_strs.push(atom_strs);
                }
            } else {
                pending = self.parse_v_class_atom(&mut cur, &mut has_cur, &mut cur_strs, icase)?;
            }
        }
        Err("Unterminated RegExp character class".into())
    }

    fn parse_v_class_atom(
        &mut self,
        cc: &mut CharClass,
        has_cur: &mut bool,
        strings: &mut Vec<Vec<u32>>,
        icase: bool,
    ) -> Result<Option<u32>, String> {
        if self.peek() == Some(b'\\' as u16)
            && matches!(self.units.get(self.pos + 1).copied(), Some(c) if c == b'p' as u16 || c == b'P' as u16)
            && self.units.get(self.pos + 2).copied() == Some(b'{' as u16)
        {
            let neg = self.units[self.pos + 1] == b'P' as u16;
            let save = self.pos;
            self.pos += 3;
            let mut spec = String::new();
            while let Some(u) = self.peek() {
                self.pos += 1;
                if u == b'}' as u16 {
                    break;
                }
                spec.push(char::from_u32(u as u32).unwrap_or('\u{FFFD}'));
            }
            if let Some((single_cps, seqs)) = prop_of_strings(&spec) {
                if neg {
                    return Err(format!(
                        "Cannot negate property of strings \\P{{{spec}}} in RegExp"
                    ));
                }
                for cp in single_cps {
                    cc.add_cp(cp, icase);
                    *has_cur = true;
                }
                for seq in seqs {
                    strings.push(seq);
                }
                return Ok(None);
            }
            self.pos = save;
        }
        if self.peek() == Some(b'\\' as u16)
            && self.units.get(self.pos + 1).copied() == Some(b'q' as u16)
        {
            self.pos += 2;
            self.expect(b'{')?;
            let mut cur_str: Vec<u32> = Vec::new();
            while let Some(u) = self.peek() {
                if u == b'}' as u16 {
                    self.pos += 1;
                    if cur_str.len() == 1 {
                        cc.add_cp(cur_str[0], icase);
                        *has_cur = true;
                        cur_str.clear();
                    } else {
                        strings.push(cur_str);
                    }
                    return Ok(None);
                }
                if u == b'|' as u16 {
                    self.pos += 1;
                    if cur_str.len() == 1 {
                        cc.add_cp(cur_str[0], icase);
                        *has_cur = true;
                        cur_str.clear();
                    } else {
                        strings.push(std::mem::take(&mut cur_str));
                    }
                    continue;
                }
                if u == b'\\' as u16 {
                    self.pos += 1;
                    let esc = self
                        .bump()
                        .ok_or_else(|| "Trailing backslash in \\q{}".to_string())?;
                    cur_str.push(self.decode_char_escape_cp(esc)?);
                } else {
                    cur_str.push(self.bump_cp());
                }
            }
            return Err("Unterminated \\q{...} in /v RegExp".into());
        }
        let atom = self.parse_class_atom(cc, icase)?;
        if atom.is_none() {
            *has_cur = true;
        }
        Ok(atom)
    }

    fn bump_cp(&mut self) -> u32 {
        let u0 = self.bump().unwrap();
        if self.unicode()
            && (0xD800..=0xDBFF).contains(&u0)
            && let Some(u1) = self.peek()
            && (0xDC00..=0xDFFF).contains(&u1)
        {
            self.pos += 1;
            return 0x10000 + (((u0 as u32 - 0xD800) << 10) | (u1 as u32 - 0xDC00));
        }
        u0 as u32
    }

    fn parse_class_atom(
        &mut self,
        cc: &mut CharClass,
        _icase: bool,
    ) -> Result<Option<u32>, String> {
        let u = self
            .peek()
            .ok_or_else(|| "Unexpected end of character class".to_string())?;
        if u != b'\\' as u16 {
            return Ok(Some(self.bump_cp()));
        }
        self.pos += 1;
        let esc = self
            .bump()
            .ok_or_else(|| "Trailing backslash in RegExp".to_string())?;
        match esc {
            c if c == b'd' as u16 => {
                cc.specials |= 1;
                Ok(None)
            }
            c if c == b'D' as u16 => {
                cc.specials |= 2;
                Ok(None)
            }
            c if c == b'w' as u16 => {
                cc.specials |= 4;
                Ok(None)
            }
            c if c == b'W' as u16 => {
                cc.specials |= 8;
                Ok(None)
            }
            c if c == b's' as u16 => {
                cc.specials |= 16;
                Ok(None)
            }
            c if c == b'S' as u16 => {
                cc.specials |= 32;
                Ok(None)
            }
            c if c == b'p' as u16 || c == b'P' as u16 => {
                if self.unicode() || self.peek() == Some(b'{' as u16) {
                    let (prop, neg) = self.parse_unicode_property(c == b'P' as u16)?;
                    cc.unicode_props.push((prop, neg));
                    Ok(None)
                } else {
                    Ok(Some(c as u32))
                }
            }
            c if c == b'b' as u16 => Ok(Some(0x0008)),
            _ => Ok(Some(self.decode_char_escape_cp(esc)?)),
        }
    }

    fn parse_escape(&mut self, _in_class: bool) -> Result<Ast, String> {
        self.pos += 1; // '\\'
        let esc = self
            .bump()
            .ok_or_else(|| "Trailing backslash in RegExp".to_string())?;
        match esc {
            c if c == b'd' as u16 => Ok(Ast::Digit(false)),
            c if c == b'D' as u16 => Ok(Ast::Digit(true)),
            c if c == b'w' as u16 => Ok(Ast::Word(false)),
            c if c == b'W' as u16 => Ok(Ast::Word(true)),
            c if c == b's' as u16 => Ok(Ast::Space(false)),
            c if c == b'S' as u16 => Ok(Ast::Space(true)),
            c if c == b'b' as u16 => Ok(Ast::WordBoundary(false)),
            c if c == b'B' as u16 => Ok(Ast::WordBoundary(true)),
            c if c == b'p' as u16 || c == b'P' as u16 => {
                if self.unicode() || self.peek() == Some(b'{' as u16) {
                    if self.unicode_sets() && self.peek() == Some(b'{' as u16) {
                        let save = self.pos;
                        self.pos += 1;
                        let mut spec = String::new();
                        while let Some(u) = self.peek() {
                            self.pos += 1;
                            if u == b'}' as u16 {
                                break;
                            }
                            spec.push(char::from_u32(u as u32).unwrap_or('\u{FFFD}'));
                        }
                        if let Some((single_cps, seqs)) = prop_of_strings(&spec) {
                            if c == b'P' as u16 {
                                return Err(format!(
                                    "Cannot negate property of strings \\P{{{spec}}} in RegExp"
                                ));
                            }
                            let mut alts = Vec::with_capacity(seqs.len() + 1);
                            for seq in seqs {
                                let mut items = Vec::with_capacity(seq.len());
                                for cp in seq {
                                    push_cp_lits(&mut items, cp);
                                }
                                alts.push(Ast::Seq(items));
                            }
                            if !single_cps.is_empty() {
                                let mut cc = CharClass::new(false, self.icase());
                                for cp in single_cps {
                                    cc.add_cp(cp, self.icase());
                                }
                                alts.push(Ast::Class(cc));
                            }
                            return Ok(Ast::Alt(alts));
                        }
                        self.pos = save;
                    }
                    let (prop, neg) = self.parse_unicode_property(c == b'P' as u16)?;
                    let mut cc = CharClass::new(false, self.icase());
                    cc.unicode_props.push((prop, neg));
                    Ok(Ast::Class(cc))
                } else {
                    Ok(Ast::Lit(c))
                }
            }
            c if c == b'k' as u16 && self.peek() == Some(b'<' as u16) => {
                self.pos += 1;
                let name = self.parse_group_name()?;
                Ok(Ast::NamedBackref(name))
            }
            c if (b'1' as u16..=b'9' as u16).contains(&c) => {
                let mut n = (c - b'0' as u16) as usize;
                while let Some(d) = self.peek() {
                    if (b'0' as u16..=b'9' as u16).contains(&d) {
                        self.pos += 1;
                        n = n
                            .saturating_mul(10)
                            .saturating_add((d - b'0' as u16) as usize);
                    } else {
                        break;
                    }
                }
                Ok(Ast::Backref(n))
            }
            _ => {
                let cp = self.decode_char_escape_cp(esc)?;
                if cp <= 0xFFFF {
                    Ok(Ast::Lit(cp as u16))
                } else {
                    let mut seq = Vec::with_capacity(2);
                    push_cp_lits(&mut seq, cp);
                    Ok(Ast::Seq(seq))
                }
            }
        }
    }

    fn decode_char_escape_cp(&mut self, esc: u16) -> Result<u32, String> {
        match esc {
            c if c == b'n' as u16 => Ok(0x000A),
            c if c == b'r' as u16 => Ok(0x000D),
            c if c == b't' as u16 => Ok(0x0009),
            c if c == b'f' as u16 => Ok(0x000C),
            c if c == b'v' as u16 => Ok(0x000B),
            c if c == b'0' as u16 => Ok(0x0000),
            c if c == b'c' as u16 => {
                if let Some(ch) = self.peek()
                    && ((b'a' as u16..=b'z' as u16).contains(&ch)
                        || (b'A' as u16..=b'Z' as u16).contains(&ch))
                {
                    self.pos += 1;
                    Ok((ch % 32) as u32)
                } else {
                    Ok(b'c' as u32)
                }
            }
            c if c == b'x' as u16 => {
                if let Some(v) = self.read_hex(2) {
                    Ok(v)
                } else {
                    Ok(b'x' as u32)
                }
            }
            c if c == b'u' as u16 => {
                if self.peek() == Some(b'{' as u16) {
                    let save = self.pos;
                    self.pos += 1;
                    let mut v = 0u32;
                    let mut count = 0;
                    while let Some(d) = self.peek().and_then(hex_digit) {
                        self.pos += 1;
                        v = (v << 4) | d;
                        count += 1;
                        if v > 0x10FFFF {
                            break;
                        }
                    }
                    if count > 0 && self.peek() == Some(b'}' as u16) && v <= 0x10FFFF {
                        self.pos += 1;
                        return Ok(v);
                    }
                    self.pos = save;
                }
                if let Some(v) = self.read_hex(4) {
                    Ok(v)
                } else {
                    Ok(b'u' as u32)
                }
            }
            other => Ok(other as u32),
        }
    }

    fn read_hex(&mut self, n: usize) -> Option<u32> {
        if self.pos + n > self.units.len() {
            return None;
        }
        let mut v = 0u32;
        for i in 0..n {
            let d = hex_digit(self.units[self.pos + i])?;
            v = (v << 4) | d;
        }
        self.pos += n;
        Some(v)
    }

    fn try_parse_quantifier(&mut self) -> Option<(usize, Option<usize>, bool)> {
        let (min, max) = match self.peek()? {
            c if c == b'*' as u16 => {
                self.pos += 1;
                (0, None)
            }
            c if c == b'+' as u16 => {
                self.pos += 1;
                (1, None)
            }
            c if c == b'?' as u16 => {
                self.pos += 1;
                (0, Some(1))
            }
            c if c == b'{' as u16 => {
                let save = self.pos;
                self.pos += 1;
                let min = match self.read_dec() {
                    Some(v) => v,
                    None => {
                        self.pos = save;
                        return None;
                    }
                };
                let max = if self.peek() == Some(b',' as u16) {
                    self.pos += 1;
                    if self.peek() == Some(b'}' as u16) {
                        None
                    } else {
                        match self.read_dec() {
                            Some(v) => Some(v),
                            None => {
                                self.pos = save;
                                return None;
                            }
                        }
                    }
                } else {
                    Some(min)
                };
                if self.peek() != Some(b'}' as u16) {
                    self.pos = save;
                    return None;
                }
                self.pos += 1;
                (min, max)
            }
            _ => return None,
        };
        let greedy = if self.peek() == Some(b'?' as u16) {
            self.pos += 1;
            false
        } else {
            true
        };
        Some((min, max, greedy))
    }

    fn read_dec(&mut self) -> Option<usize> {
        let start = self.pos;
        let mut v = 0usize;
        while let Some(u) = self.peek() {
            if (b'0' as u16..=b'9' as u16).contains(&u) {
                self.pos += 1;
                v = v
                    .saturating_mul(10)
                    .saturating_add((u - b'0' as u16) as usize);
            } else {
                break;
            }
        }
        if self.pos == start { None } else { Some(v) }
    }
}

#[inline]
fn push_cp_lits(out: &mut Vec<Ast>, cp: u32) {
    if cp <= 0xFFFF {
        out.push(Ast::Lit(cp as u16));
    } else {
        let v = cp - 0x10000;
        out.push(Ast::Lit((0xD800 + (v >> 10)) as u16));
        out.push(Ast::Lit((0xDC00 + (v & 0x3FF)) as u16));
    }
}

/// ES2024 `/v` Unicode properties of strings.
fn prop_of_strings(spec: &str) -> Option<(Vec<u32>, Vec<Vec<u32>>)> {
    match spec {
        "Emoji_Keycap_Sequence" => {
            let mut seqs = Vec::with_capacity(12);
            seqs.push(vec![b'#' as u32, 0xFE0F, 0x20E3]);
            seqs.push(vec![b'*' as u32, 0xFE0F, 0x20E3]);
            for d in b'0'..=b'9' {
                seqs.push(vec![d as u32, 0xFE0F, 0x20E3]);
            }
            Some((Vec::new(), seqs))
        }
        _ => None,
    }
}

#[inline]
fn hex_digit(u: u16) -> Option<u32> {
    match u {
        c if (b'0' as u16..=b'9' as u16).contains(&c) => Some((c - b'0' as u16) as u32),
        c if (b'a' as u16..=b'f' as u16).contains(&c) => Some((c - b'a' as u16 + 10) as u32),
        c if (b'A' as u16..=b'F' as u16).contains(&c) => Some((c - b'A' as u16 + 10) as u32),
        _ => None,
    }
}
