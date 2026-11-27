use super::*;

fn arg(args: &[V], index: usize) -> V {
    args.get(index).copied().unwrap_or(V::UNDEFINED)
}

fn coercible(value: V) -> Result<()> {
    if matches!(value, V::NULL | V::UNDEFINED) {
        return Err(type_error());
    }
    Ok(())
}

fn flags_of(r: &mut Realm, value: V, host: &mut dyn Host) -> Result<V> {
    let flags = r.regexp_get(value, b"flags", host)?;
    r.regexp_to_string(flags, host)
}

fn flag(r: &mut Realm, text: V, ch: u8) -> Result<bool> {
    for i in 0..r.regexp_len(text)? {
        r.builtin_spend(1)?;
        if r.regexp_unit_at(text, i) == Some(ch.into()) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn global_unicode(r: &mut Realm, flags: V) -> Result<(bool, bool)> {
    let global = flag(r, flags, b'g')?;
    Ok((global, flag(r, flags, b'u')? || flag(r, flags, b'v')?))
}

fn get_index(r: &mut Realm, value: V, host: &mut dyn Host) -> Result<u64> {
    let index = r.regexp_get(value, b"lastIndex", host)?;
    length(r, index, host)
}

fn set_index(r: &mut Realm, value: V, index: u64, host: &mut dyn Host) -> Result<()> {
    r.regexp_set(value, b"lastIndex", V::number(index as f64), host)
}

fn advance(r: &mut Realm, input: V, index: u64, unicode: bool) -> Result<u64> {
    r.builtin_spend(1)?;
    if let Some(at) = usize::try_from(index).ok().filter(|_| unicode) {
        if matches!(r.regexp_unit_at(input, at), Some(0xd800..=0xdbff))
            && matches!(
                r.regexp_unit_at(input, at.saturating_add(1)),
                Some(0xdc00..=0xdfff)
            )
        {
            return Ok(index + 2);
        }
    }
    Ok(index + 1)
}

fn next_index(
    r: &mut Realm,
    input: V,
    object: V,
    unicode: bool,
    host: &mut dyn Host,
) -> Result<()> {
    let index = get_index(r, object, host)?;
    let next = advance(r, input, index, unicode)?;
    set_index(r, object, next, host)
}

fn species(r: &mut Realm, value: V, host: &mut dyn Host) -> Result<V> {
    let constructor = r.regexp_get(value, b"constructor", host)?;
    if constructor == V::UNDEFINED {
        return Ok(r.regexp_global()?.0);
    }
    if !r.regexp_is_object(constructor) {
        return Err(type_error());
    }
    r.builtin_root(constructor)?;
    let species = r.regexp_get_symbol(constructor, b"species", host)?;
    if matches!(species, V::NULL | V::UNDEFINED) {
        return Ok(r.regexp_global()?.0);
    }
    r.regexp_check_constructor(species)?;
    Ok(species)
}

fn indexed(r: &mut Realm, item: V, i: usize, host: &mut dyn Host) -> Result<V> {
    r.regexp_get(item, i.to_string().as_bytes(), host)
}

fn matched_text(r: &mut Realm, item: V, host: &mut dyn Host) -> Result<V> {
    let value = indexed(r, item, 0, host)?;
    r.regexp_to_string(value, host)
}

pub(super) fn string_method(
    r: &mut Realm,
    op: Op,
    receiver: V,
    args: &[V],
    host: &mut dyn Host,
) -> Result<Option<V>> {
    coercible(receiver)?;
    let pattern = arg(args, 0);
    let replacement = arg(args, 1);
    if matches!(op, Op::RegExpStringMatchAll | Op::ReplaceAll) && is_regexp(r, pattern, host)? {
        let flags = r.regexp_get(pattern, b"flags", host)?;
        coercible(flags)?;
        let flags = r.regexp_to_string(flags, host)?;
        if !flag(r, flags, b'g')? {
            return Err(type_error());
        }
    }
    let symbol: &[u8] = match op {
        Op::RegExpStringMatch => b"match",
        Op::RegExpStringMatchAll => b"matchAll",
        Op::RegExpStringSearch => b"search",
        Op::Replace | Op::ReplaceAll => b"replace",
        Op::Split => b"split",
        _ => return Err(type_error()),
    };
    let arguments = [receiver, replacement];
    let argv = if matches!(op, Op::Replace | Op::ReplaceAll | Op::Split) {
        &arguments[..]
    } else {
        &arguments[..1]
    };
    if r.regexp_is_object(pattern) {
        let method = r.regexp_get_symbol(pattern, symbol, host)?;
        if !matches!(method, V::NULL | V::UNDEFINED) {
            if !r.regexp_is_callable(method) {
                return Err(type_error());
            }
            return r.regexp_call(method, pattern, argv, host).map(Some);
        }
    }
    if matches!(op, Op::Replace | Op::ReplaceAll | Op::Split) {
        return Ok(None);
    }
    let input = r.regexp_to_string(receiver, host)?;
    r.builtin_root(input)?;
    let pattern = if pattern == V::UNDEFINED {
        r.regexp_string(&[])?
    } else {
        r.regexp_to_string(pattern, host)?
    };
    r.builtin_root(pattern)?;
    let flags = if op == Op::RegExpStringMatchAll {
        r.regexp_string(&[103])?
    } else {
        r.regexp_string(&[])?
    };
    r.builtin_root(flags)?;
    let regexp = RegExp.literal(r, pattern, flags)?;
    r.builtin_root(regexp)?;
    let method = r.regexp_get_symbol(regexp, symbol, host)?;
    r.regexp_call(method, regexp, &[input], host).map(Some)
}

pub(super) fn call(
    r: &mut Realm,
    base: usize,
    op: Op,
    object: V,
    args: &[V],
    host: &mut dyn Host,
) -> Result<V> {
    if matches!(
        op,
        Op::RegExpStringMatch | Op::RegExpStringMatchAll | Op::RegExpStringSearch
    ) {
        return string_method(r, op, object, args, host)?.ok_or_else(type_error);
    }
    if !r.regexp_is_object(object) {
        return Err(type_error());
    }
    if op == Op::RegExpIteratorNext {
        return iterator_next(r, base, object, host);
    }
    let input = r.regexp_to_string(arg(args, 0), host)?;
    r.builtin_root(input)?;
    match op {
        Op::RegExpMatch => matches(r, base, object, input, host),
        Op::RegExpSearch => search(r, base, object, input, host),
        Op::RegExpMatchAll => match_all(r, object, input, host),
        Op::RegExpSplit => split(r, base, object, input, arg(args, 1), host),
        Op::RegExpReplace => replace(r, base, object, input, arg(args, 1), host),
        _ => Err(type_error()),
    }
}

fn matches(r: &mut Realm, base: usize, object: V, input: V, host: &mut dyn Host) -> Result<V> {
    let flags = flags_of(r, object, host)?;
    r.builtin_root(flags)?;
    let (global, unicode) = global_unicode(r, flags)?;
    if !global {
        return exec(r, base, object, input, host);
    }
    set_index(r, object, 0, host)?;
    let mut output = Values::new(base);
    loop {
        let matched = r.regexp_scope(|r, base| {
            r.builtin_spend(1)?;
            let item = exec(r, base, object, input, host)?;
            if item == V::NULL {
                return Ok(None);
            }
            r.builtin_root(item)?;
            let matched = matched_text(r, item, host)?;
            r.builtin_root(matched)?;
            if r.regexp_len(matched)? == 0 {
                next_index(r, input, object, unicode, host)?;
            }
            Ok(Some(matched))
        })?;
        match matched {
            Some(value) => output.push(r, value)?,
            None if output.values.is_empty() => return Ok(V::NULL),
            None => return output.array(r),
        }
    }
}

fn search(r: &mut Realm, base: usize, object: V, input: V, host: &mut dyn Host) -> Result<V> {
    let previous = r.regexp_get(object, b"lastIndex", host)?;
    r.builtin_root(previous)?;
    if !r.regexp_same(previous, V::int(0))? {
        set_index(r, object, 0, host)?;
    }
    let result = exec(r, base, object, input, host)?;
    r.builtin_root(result)?;
    let current = r.regexp_get(object, b"lastIndex", host)?;
    if !r.regexp_same(current, previous)? {
        r.regexp_set(object, b"lastIndex", previous, host)?;
    }
    if result == V::NULL {
        Ok(V::int(-1))
    } else {
        r.regexp_get(result, b"index", host)
    }
}

fn match_all(r: &mut Realm, object: V, input: V, host: &mut dyn Host) -> Result<V> {
    let ctor = species(r, object, host)?;
    r.builtin_root(ctor)?;
    let flags = flags_of(r, object, host)?;
    r.builtin_root(flags)?;
    let matcher = r.regexp_construct(ctor, &[object, flags], host)?;
    r.builtin_root(matcher)?;
    let index = get_index(r, object, host)?;
    set_index(r, matcher, index, host)?;
    let (global, unicode) = global_unicode(r, flags)?;
    r.regexp_iterator(
        matcher,
        input,
        (u8::from(global) * GLOBAL) | (u8::from(unicode) * UNICODE),
    )
}

fn iterator_next(r: &mut Realm, base: usize, iterator: V, host: &mut dyn Host) -> Result<V> {
    let (bag, matcher, input, flags) = r.regexp_iterator_record(iterator)?;
    if matcher == V::UNDEFINED {
        return r.regexp_iterator_result(V::UNDEFINED, true);
    }
    let step = iterator_step(r, base, bag, matcher, input, flags, host);
    if let Err(Failure::Thrown(_)) = step {
        // A throw completes the iterator's closure, so later calls are done
        // (ECMA-262 CreateRegExpStringIterator, CreateIteratorFromClosure).
        r.regexp_data(bag, b"regexpIteratorMatcher", V::UNDEFINED)?;
    }
    step
}

fn iterator_step(
    r: &mut Realm,
    base: usize,
    bag: V,
    matcher: V,
    input: V,
    flags: u8,
    host: &mut dyn Host,
) -> Result<V> {
    let result = exec(r, base, matcher, input, host)?;
    r.builtin_root(result)?;
    let done = result == V::NULL;
    let result_object = r.regexp_iterator_result(if done { V::UNDEFINED } else { result }, done)?;
    r.builtin_root(result_object)?;
    if done || flags & GLOBAL == 0 {
        r.regexp_data(bag, b"regexpIteratorMatcher", V::UNDEFINED)?;
    } else {
        let matched = matched_text(r, result, host)?;
        if r.regexp_len(matched)? == 0 {
            next_index(r, input, matcher, flags & UNICODE != 0, host)?;
        }
    }
    Ok(result_object)
}

fn split(
    r: &mut Realm,
    base: usize,
    object: V,
    input: V,
    limit: V,
    host: &mut dyn Host,
) -> Result<V> {
    let size = r.regexp_len(input)?;
    let ctor = species(r, object, host)?;
    r.builtin_root(ctor)?;
    let mut flags = flags_of(r, object, host)?;
    r.builtin_root(flags)?;
    let (_, unicode) = global_unicode(r, flags)?;
    if !flag(r, flags, b'y')? {
        let mut units = r.regexp_units(flags)?;
        units.push(121);
        flags = r.regexp_string(&units)?;
        r.builtin_root(flags)?;
    }
    let splitter = r.regexp_construct(ctor, &[object, flags], host)?;
    r.builtin_root(splitter)?;
    let mut out = Values::new(base);
    let limit = if limit == V::UNDEFINED {
        u32::MAX
    } else {
        (r.builtin_number(limit, host)?.trunc() % 4294967296.) as i64 as u32
    } as usize;
    if limit == 0 {
        return out.array(r);
    }
    if size == 0 {
        if r.regexp_scope(|r, base| exec(r, base, splitter, input, host))? == V::NULL {
            out.push(r, input)?;
        }
        return out.array(r);
    }
    let mut previous = 0;
    let mut at = 0;
    while at < size {
        let (item, end) = r.regexp_scope(|r, base| {
            r.builtin_spend(1)?;
            set_index(r, splitter, at as u64, host)?;
            let item = exec(r, base, splitter, input, host)?;
            r.builtin_root(item)?;
            let end = if item == V::NULL {
                previous
            } else {
                get_index(r, splitter, host)?.min(size as u64) as usize
            };
            Ok((item, end))
        })?;
        if end == previous {
            at = advance(r, input, at as u64, unicode)? as usize;
            continue;
        }
        r.builtin_root(item)?;
        let segment = r.regexp_slice(input, previous, at)?;
        out.push(r, segment)?;
        if out.values.len() == limit {
            return out.array(r);
        }
        let len = r.regexp_get(item, b"length", host)?;
        let n = length(r, len, host)?.min((limit - out.values.len() + 1) as u64) as usize;
        for i in 1..n {
            r.builtin_spend(1)?;
            let capture = indexed(r, item, i, host)?;
            out.push(r, capture)?;
        }
        previous = end;
        at = end;
        if out.values.len() == limit {
            return out.array(r);
        }
    }
    let tail = r.regexp_slice(input, previous, size)?;
    out.push(r, tail)?;
    out.array(r)
}

fn replace(
    r: &mut Realm,
    base: usize,
    object: V,
    input: V,
    replacement: V,
    host: &mut dyn Host,
) -> Result<V> {
    let functional = r.regexp_is_callable(replacement);
    let replacement = if functional {
        replacement
    } else {
        r.regexp_to_string(replacement, host)?
    };
    r.builtin_root(replacement)?;
    let flags = flags_of(r, object, host)?;
    r.builtin_root(flags)?;
    let (global, unicode) = global_unicode(r, flags)?;
    if global {
        set_index(r, object, 0, host)?;
    }
    let mut results = Values::new(base);
    loop {
        let item = r.regexp_scope(|r, base| exec(r, base, object, input, host))?;
        if item == V::NULL {
            break;
        }
        results.push(r, item)?;
        if !global {
            break;
        }
        r.regexp_scope(|r, _| {
            let matched = matched_text(r, item, host)?;
            if r.regexp_len(matched)? == 0 {
                next_index(r, input, object, unicode, host)?;
            }
            Ok(())
        })?;
    }
    let base = results.held()?;
    r.regexp_memory(base)?;
    let size = r.regexp_len(input)?;
    let mut out = Vec::new();
    let mut next = 0;
    // The scratch held with the text built so far; past the cap it refuses.
    let text = |out: &[u16]| base.saturating_add(crate::requested(out.len()).saturating_mul(2));
    for item in results.values {
        let held = text(&out);
        r.regexp_scope(|r, _| {
            r.builtin_spend(1)?;
            let len = r.regexp_get(item, b"length", host)?;
            let captures = length(r, len, host)?.saturating_sub(1);
            let matched = matched_text(r, item, host)?;
            r.builtin_root(matched)?;
            let match_len = r.regexp_len(matched)?;
            let position = r.regexp_get(item, b"index", host)?;
            let position = (r.builtin_number(position, host)?.trunc().max(0.) as usize).min(size);
            let count = usize::try_from(captures).map_err(|_| heap())?;
            let room = (count + 4).checked_mul(8).ok_or_else(heap)?;
            r.regexp_memory(held.checked_add(room).ok_or_else(heap)?)?;
            let mut arguments = Vec::with_capacity(count + 4);
            arguments.push(matched);
            for i in 1..=count {
                r.builtin_spend(1)?;
                let value = indexed(r, item, i, host)?;
                let value = if value == V::UNDEFINED {
                    value
                } else {
                    r.regexp_to_string(value, host)?
                };
                r.builtin_root(value)?;
                arguments.push(value);
            }
            let groups = r.regexp_get(item, b"groups", host)?;
            r.builtin_root(groups)?;
            let scratch = base.checked_add(room).ok_or_else(heap)?;
            if functional {
                arguments.extend([V::number(position as f64), input]);
                if groups != V::UNDEFINED {
                    arguments.push(groups);
                }
                let fragment = r.regexp_call(replacement, V::UNDEFINED, &arguments, host)?;
                let fragment = r.regexp_to_string(fragment, host)?;
                r.builtin_root(fragment)?;
                if position >= next {
                    r.regexp_append_text(&mut out, input, next, position, scratch)?;
                    r.regexp_append_text(&mut out, fragment, 0, r.regexp_len(fragment)?, scratch)?;
                }
            } else {
                if groups == V::NULL {
                    return Err(type_error());
                }
                let mut substitution = Substitution {
                    input,
                    position,
                    end: position + match_len,
                    captures: &arguments,
                    groups,
                    template: replacement,
                };
                if position >= next {
                    r.regexp_append_text(&mut out, input, next, position, scratch)?;
                    substitution.write(r, &mut out, scratch, host)?;
                } else {
                    // GetSubstitution also performs named property reads for a skipped result.
                    let mut ignored = Vec::new();
                    substitution.write(r, &mut ignored, held + room, host)?;
                }
            }
            if position >= next {
                next = position + match_len;
            }
            Ok(())
        })?;
        r.regexp_memory(text(&out))?;
    }
    r.regexp_append_text(&mut out, input, next, size, base)?;
    r.regexp_string(&out)
}

struct Substitution<'a> {
    input: V,
    position: usize,
    end: usize,
    captures: &'a [V],
    groups: V,
    template: V,
}

impl Substitution<'_> {
    fn write(
        &mut self,
        r: &mut Realm,
        out: &mut Vec<u16>,
        base: usize,
        host: &mut dyn Host,
    ) -> Result<()> {
        let size = r.regexp_len(self.template)?;
        let mut start = 0;
        let mut at = 0;
        while at < size {
            r.builtin_spend(1)?;
            if r.regexp_unit_at(self.template, at) != Some(36) {
                at += 1;
                continue;
            }
            let point = at;
            let capture = |r: &Realm, i| {
                r.regexp_unit_at(self.template, i)
                    .filter(|&ch| (48..=57).contains(&ch))
                    .map(|ch| (ch - 48) as usize)
            };
            let (value, low, high, width) = match r.regexp_unit_at(self.template, at + 1) {
                Some(36) => (self.template, at, at + 1, 2),
                Some(38) => (self.captures[0], 0, self.end - self.position, 2),
                Some(96) => (self.input, 0, self.position, 2),
                Some(39) => (self.input, self.end, r.regexp_len(self.input)?, 2),
                Some(60) if self.groups != V::UNDEFINED => {
                    let mut close = at + 2;
                    while close < size && r.regexp_unit_at(self.template, close) != Some(62) {
                        r.builtin_spend(1)?;
                        close += 1;
                    }
                    if close == size {
                        at += 1;
                        continue;
                    }
                    let key = r.regexp_slice(self.template, at + 2, close)?;
                    let value = r.regexp_get_key(self.groups, key, host)?;
                    let value = if value == V::UNDEFINED {
                        value
                    } else {
                        r.regexp_to_string(value, host)?
                    };
                    r.builtin_root(value)?;
                    (
                        value,
                        0,
                        if value == V::UNDEFINED {
                            0
                        } else {
                            r.regexp_len(value)?
                        },
                        close + 1 - at,
                    )
                }
                Some(48..=57) => {
                    let first = capture(r, at + 1).unwrap();
                    let combined = capture(r, at + 2).map(|second| first * 10 + second);
                    let (n, width) = match combined {
                        Some(n) if n > 0 && n < self.captures.len() => (n, 3),
                        _ if first > 0 && first < self.captures.len() => (first, 2),
                        _ => {
                            at += 1;
                            continue;
                        }
                    };
                    let value = self.captures[n];
                    (
                        value,
                        0,
                        if value == V::UNDEFINED {
                            0
                        } else {
                            r.regexp_len(value)?
                        },
                        width,
                    )
                }
                _ => {
                    at += 1;
                    continue;
                }
            };
            r.regexp_append_text(out, self.template, start, point, base)?;
            if value != V::UNDEFINED {
                r.regexp_append_text(out, value, low, high, base)?;
            }
            at += width;
            start = at;
        }
        r.regexp_append_text(out, self.template, start, size, base)
    }
}
