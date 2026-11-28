use crate::{arg, getter, member, range, tag, type_error, Cx, IntlClass, Run, V};
use crate::{Internationalisation, LocaleData};
use std::collections::BTreeSet;
use tag::Tag;

pub(crate) const ID: u16 = 16;
pub(crate) const LAST: u16 = 31;
pub(crate) const CLASS: IntlClass = IntlClass {
    constructor: member(ID, b"Locale", 1),
    tag: b"Intl.Locale",
    statics: &[],
    methods: &[
        member(17, b"toString", 0),
        getter(18, b"baseName"),
        getter(19, b"language"),
        getter(20, b"script"),
        getter(21, b"region"),
        getter(22, b"calendar"),
        getter(23, b"collation"),
        getter(24, b"hourCycle"),
        getter(25, b"caseFirst"),
        getter(26, b"numeric"),
        getter(27, b"numberingSystem"),
        getter(28, b"firstDayOfWeek"),
        getter(29, b"variants"),
        member(30, b"maximize", 0),
        member(31, b"minimize", 0),
    ],
};

pub(crate) fn strings<'a>(cx: &mut Cx<'_>, values: impl Iterator<Item = &'a str>) -> Run<V> {
    let mut rows = Vec::new();
    for value in values {
        cx.reserve(2 * crate::SLOT_BYTES)?;
        rows.push(cx.text(value)?);
    }
    cx.array(&rows)
}

fn tag_value(cx: &mut Cx<'_>, value: V) -> Run<String> {
    let value = cx.optional_state(value, ID)?.unwrap_or(value);
    if !cx.is_string(value) && !value.is_object() {
        return Err(type_error("locale identifier must be a string or object"));
    }
    cx.string(value)
}

fn add_locale(
    cx: &mut Cx<'_>,
    value: V,
    seen: &mut BTreeSet<String>,
    result: &mut Vec<(String, Tag)>,
) -> Run<()> {
    let text = tag_value(cx, value)?;
    let tag = Tag::parse(cx, &text)?;
    let full = tag.full();
    cx.pay(
        full.len()
            .saturating_mul((seen.len() + 1).ilog2() as usize + 1),
    )?;
    if seen.insert(full.clone()) {
        cx.reserve(
            full.len()
                .saturating_mul(2)
                .saturating_add(4 * crate::SLOT_BYTES),
        )?;
        result.push((full, tag));
    }
    Ok(())
}

pub(crate) fn canonical_list(cx: &mut Cx<'_>, value: V) -> Run<Vec<(String, Tag)>> {
    let mut result = Vec::new();
    let mut seen = BTreeSet::new();
    if value == V::UNDEFINED {
        return Ok(result);
    }
    if cx.is_string(value) || cx.optional_state(value, ID)?.is_some() {
        add_locale(cx, value, &mut seen, &mut result)?;
        return Ok(result);
    }
    let object = cx.object(value)?;
    let len = cx.array_length(object)?;
    for index in 0..len {
        if let Some(entry) = cx.index_if_present(object, index)? {
            add_locale(cx, entry, &mut seen, &mut result)?;
        }
    }
    Ok(result)
}

pub(crate) fn option(cx: &mut Cx<'_>, object: V, key: &[u8]) -> Run<V> {
    if object == V::UNDEFINED {
        return Ok(V::UNDEFINED);
    }
    cx.get(object, key)
}

pub(crate) fn string_option(cx: &mut Cx<'_>, object: V, key: &'static str) -> Run<Option<String>> {
    let value = option(cx, object, key.as_bytes())?;
    if value == V::UNDEFINED {
        Ok(None)
    } else {
        cx.string(value).map(Some)
    }
}

pub(crate) fn enumeration(
    cx: &mut Cx<'_>,
    object: V,
    key: &'static str,
    allowed: &[&str],
) -> Run<Option<String>> {
    let value = string_option(cx, object, key)?;
    if !allowed.is_empty()
        && value
            .as_ref()
            .is_some_and(|name| !allowed.contains(&name.as_str()))
    {
        return Err(range(key));
    }
    Ok(value)
}

/// GetOptionsObject: undefined, or an object; anything else is a TypeError.
pub(crate) fn options_object(cx: &mut Cx<'_>, value: V) -> Run<V> {
    if value == V::UNDEFINED || value.is_object() {
        options(cx, value)
    } else {
        Err(type_error("options must be an object"))
    }
}

pub(crate) fn options(cx: &mut Cx<'_>, value: V) -> Run<V> {
    if value == V::UNDEFINED {
        Ok(value)
    } else {
        cx.object(value)
    }
}

impl Internationalisation {
    fn lookup(&self, base: &str) -> Option<&'static LocaleData> {
        let mut candidate = base;
        loop {
            if let Some(data) = self.locales.iter().find(|data| data.name == candidate) {
                return Some(data);
            }
            candidate = candidate.rsplit_once('-')?.0;
        }
    }

    pub(crate) fn data(&self, locale: &str) -> Run<&'static LocaleData> {
        // Resolved locale values can have a Unicode extension.
        self.lookup(locale.split("-u-").next().unwrap_or(locale))
            .ok_or_else(|| range("locale outside the build's slice"))
    }

    /// The implementation default: the session's locale when the slice holds it, else English.
    fn default_locale(&self, cx: &mut Cx<'_>) -> Run<&'static LocaleData> {
        let len = cx.inputs()?.locale.len();
        cx.pay(len)?;
        cx.reserve(len)?;
        let locale = cx.inputs()?.locale.clone();
        // A session locale that is not a well-formed tag still negotiates to the default.
        let base = match Tag::parse(cx, &locale) {
            Ok(tag) => tag.base(),
            Err(exact_js_vm_api::Failure::Thrown(_)) => String::new(),
            Err(other) => return Err(other),
        };
        Ok(self.lookup(&base).unwrap_or(&self.locales[0]))
    }

    /// ResolveLocale with the lookup matcher: the first requested locale the slice holds, by
    /// truncation, keeps its Unicode extension; otherwise the default locale, with none.
    pub(crate) fn resolve(
        &self,
        cx: &mut Cx<'_>,
        locales: &[(String, Tag)],
        options: V,
    ) -> Run<(&'static LocaleData, Option<Tag>)> {
        enumeration(cx, options, "localeMatcher", &["lookup", "best fit"])?;
        for (_, tag) in locales {
            cx.pay(1)?;
            if let Some(data) = self.lookup(&tag.base()) {
                return Ok((data, Some(tag.clone())));
            }
        }
        Ok((self.default_locale(cx)?, None))
    }

    pub(crate) fn supported(&self, cx: &mut Cx<'_>, args: &[V]) -> Run<V> {
        let locales = canonical_list(cx, arg(args, 0))?;
        let options = options(cx, arg(args, 1))?;
        enumeration(cx, options, "localeMatcher", &["lookup", "best fit"])?;
        strings(
            cx,
            locales
                .iter()
                .filter(|(_, tag)| self.lookup(&tag.base()).is_some())
                .map(|(name, _)| name.as_str()),
        )
    }
}

fn new_locale(cx: &mut Cx<'_>, mut tag: Tag, options: V) -> Run<V> {
    if let Some(value) = string_option(cx, options, "language")? {
        if !tag::language(&value) {
            return Err(range("language"));
        }
        tag.language = value.to_ascii_lowercase();
    }
    for (name, valid, slot) in [
        ("script", tag::script as fn(&str) -> bool, &mut tag.script),
        ("region", tag::region as fn(&str) -> bool, &mut tag.region),
    ] {
        if let Some(value) = string_option(cx, options, name)? {
            if !valid(&value) {
                return Err(range(name));
            }
            *slot = Some(value);
        }
    }
    if let Some(value) = string_option(cx, options, "variants")? {
        // Each subtag is a variant, compared without regard to case, and none repeats.
        let check = Tag::parse(cx, &format!("und-{value}"))?;
        let count = value.split('-').count();
        if check.variants.len() != count || check.script.is_some() || check.region.is_some() {
            return Err(range("variants"));
        }
        tag.variants = check.variants;
    }
    for (name, key, allowed) in [
        ("calendar", "ca", &[][..]),
        ("collation", "co", &[][..]),
        ("hourCycle", "hc", &["h11", "h12", "h23", "h24"]),
        ("caseFirst", "kf", &["upper", "lower", "false"]),
    ] {
        set_keyword(cx, options, &mut tag, name, key, allowed)?;
    }
    let numeric = option(cx, options, b"numeric")?;
    if numeric != V::UNDEFINED {
        tag.unicode.insert(
            "kn".into(),
            if cx.truth(numeric) { "" } else { "false" }.into(),
        );
    }
    set_keyword(cx, options, &mut tag, "numberingSystem", "nu", &[])?;
    set_keyword(cx, options, &mut tag, "firstDayOfWeek", "fw", &[])?;
    let tag = Tag::parse(cx, &tag.full())?;
    let state = cx.text(&tag.full())?;
    cx.instance(ID, state)
}

fn set_keyword(
    cx: &mut Cx<'_>,
    options: V,
    tag: &mut Tag,
    name: &'static str,
    key: &str,
    allowed: &[&str],
) -> Run<()> {
    if let Some(mut value) = enumeration(cx, options, name, allowed)? {
        if name == "firstDayOfWeek" {
            if let Ok(index) = value.parse::<usize>() {
                value = ["sun", "mon", "tue", "wed", "thu", "fri", "sat", "sun"]
                    .get(index)
                    .ok_or_else(|| range(name))?
                    .to_string();
            }
        }
        if !tag::unicode_type(&value) {
            return Err(range(name));
        }
        tag.unicode.insert(
            key.into(),
            tag::canonical_keyword(key, &value.to_ascii_lowercase()),
        );
    }
    Ok(())
}

#[inline(never)]
pub(crate) fn call(cx: &mut Cx<'_>, id: u16, receiver: V, args: &[V], construct: bool) -> Run<V> {
    if id == ID {
        if !construct {
            return Err(type_error("Locale requires new"));
        }
        let text = tag_value(cx, arg(args, 0))?;
        let tag = Tag::parse(cx, &text)?;
        let options = options(cx, arg(args, 1))?;
        return new_locale(cx, tag, options);
    }
    let value = cx.state(receiver, ID)?;
    if id == 17 {
        return Ok(value);
    }
    let text = cx.string(value)?;
    let mut tag = Tag::parse(cx, &text)?;
    let answer = match id {
        18 => Some(tag.base()),
        19 => Some(tag.language),
        20 => tag.script,
        21 => tag.region,
        22 => tag.unicode.remove("ca"),
        23 => tag.unicode.remove("co"),
        24 => tag.unicode.remove("hc"),
        25 => tag.unicode.remove("kf"),
        26 => {
            return Ok(V::bool(
                tag.unicode.get("kn").is_some_and(|value| value.is_empty()),
            ))
        }
        27 => tag.unicode.remove("nu"),
        28 => tag.unicode.remove("fw"),
        29 => (!tag.variants.is_empty())
            .then(|| tag.variants.into_iter().collect::<Vec<_>>().join("-")),
        30 | 31 => {
            // Add Likely Subtags over the slice's data: English is Latn and US, and `und`
            // with nothing but Latn or US is English. For a language the data does not hold,
            // the algorithm signals an error and the operation returns the tag unchanged.
            let english = tag.language == "en"
                || tag.language == "und"
                    && tag.script.as_deref().is_none_or(|s| s == "Latn")
                    && tag.region.as_deref().is_none_or(|r| r == "US");
            if english {
                tag.language = "en".into();
                if id == 30 {
                    tag.script.get_or_insert_with(|| "Latn".into());
                    tag.region.get_or_insert_with(|| "US".into());
                } else {
                    if tag.script.as_deref() == Some("Latn") {
                        tag.script = None;
                    }
                    if tag.region.as_deref() == Some("US") {
                        tag.region = None;
                    }
                }
            }
            let state = cx.text(&tag.full())?;
            return cx.instance(ID, state);
        }
        _ => return Err(type_error("Locale method")),
    };
    answer
        .as_deref()
        .map_or(Ok(V::UNDEFINED), |text| cx.text(text))
}

/// An option whose value must be a Unicode `type` (calendar, collation, numbering system).
/// A malformed value is a RangeError; a well-formed one is returned for negotiation.
pub(crate) fn type_option(cx: &mut Cx<'_>, options: V, name: &'static str) -> Run<Option<String>> {
    let value = string_option(cx, options, name)?;
    if value.as_deref().is_some_and(|v| !tag::unicode_type(v)) {
        return Err(range(name));
    }
    Ok(value.map(|v| v.to_ascii_lowercase()))
}

/// ResolveLocale for one relevant extension key. The tag's value is kept when the slice
/// supports it; an option the slice supports overrides it; an unsupported value from either
/// is dropped, as the specification drops it. Returns the value and whether the resolved
/// locale carries it as an extension.
pub(crate) fn keyword(
    tag: Option<&Tag>,
    key: &str,
    option: Option<&str>,
    supported: &[&str],
) -> (Option<String>, bool) {
    let mut value = None;
    let mut extension = false;
    if let Some(found) = tag.and_then(|t| t.unicode.get(key)) {
        let found = if found.is_empty() { "true" } else { found };
        if supported.contains(&found) {
            value = Some(found.to_owned());
            extension = true;
        }
    }
    if let Some(option) = option {
        if supported.contains(&option) && value.as_deref() != Some(option) {
            value = Some(option.to_owned());
            extension = false;
        }
    }
    (value, extension)
}
