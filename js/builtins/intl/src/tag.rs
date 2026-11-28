use crate::{range, Cx, Run};
use std::collections::{BTreeMap, BTreeSet};

/// The charge for one subtag's scan (at most nine bytes) and its share of the output, and for
/// one later step over it.
const SUBTAG_WORK: usize = 12;
const SUBTAG_BYTES: usize = 288;
const STEP_WORK: usize = 4;

pub(crate) fn alpha(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_alphabetic())
}

fn digits(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit())
}

pub(crate) fn language(s: &str) -> bool {
    matches!(s.len(), 2 | 3 | 5..=8) && alpha(s)
}

pub(crate) fn script(s: &str) -> bool {
    s.len() == 4 && alpha(s)
}

pub(crate) fn region(s: &str) -> bool {
    s.len() == 2 && alpha(s) || s.len() == 3 && digits(s)
}

fn variant(s: &str) -> bool {
    matches!(s.len(), 5..=8) || s.len() == 4 && s.as_bytes()[0].is_ascii_digit()
}

pub(crate) fn unicode_type(s: &str) -> bool {
    !s.is_empty()
        && s.split('-').all(|part| {
            (3..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
        })
}

fn alias(kind: &str, value: &str) -> Option<&'static str> {
    let key = format!("{kind}:{value}");
    crate::ALIASES.lookup(&key)
}

#[derive(Clone)]
pub(crate) struct Tag {
    pub language: String,
    pub script: Option<String>,
    pub region: Option<String>,
    pub variants: BTreeSet<String>,
    pub unicode: BTreeMap<String, String>,
    attributes: BTreeSet<String>,
    extensions: BTreeMap<String, String>,
    private: Option<String>,
}

impl Tag {
    pub fn parse(cx: &mut Cx<'_>, input: &str) -> Run<Self> {
        Self::parse_with(input, &mut |work, bytes| {
            if work == 0 && bytes == 0 {
                cx.step(1);
                return Ok(());
            }
            cx.pay(work)?;
            cx.reserve(bytes)
        })
    }

    /// Parses without a realm, for validating an image's state.
    pub fn check(input: &str) -> Option<Self> {
        Self::parse_with(input, &mut |_, _| Ok(())).ok()
    }

    /// `charge(work, bytes)` charges; `charge(0, 0)` counts one loop step for the work
    /// instrument and charges nothing.
    fn parse_with(input: &str, charge: &mut dyn FnMut(usize, usize) -> Run<()>) -> Run<Self> {
        let error = || range("locale identifier");
        // One scan splits and lowercases the subtags, charging each as it ends; a subtag is
        // at most eight characters, so no step runs far from a charge.
        let mut parts: Vec<String> = Vec::new();
        let mut current = String::new();
        for byte in input.bytes().chain([b'-']) {
            charge(0, 0)?;
            match byte {
                b'-' => {
                    charge(SUBTAG_WORK, SUBTAG_BYTES)?;
                    if current.is_empty() {
                        return Err(error());
                    }
                    parts.push(std::mem::take(&mut current));
                }
                b if b.is_ascii_alphanumeric() && current.len() < 8 => {
                    current.push(char::from(b.to_ascii_lowercase()))
                }
                _ => return Err(error()),
            }
        }
        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
        if !language(parts[0]) {
            return Err(error());
        }
        let mut tag = Self {
            language: parts[0].into(),
            script: None,
            region: None,
            variants: BTreeSet::new(),
            unicode: BTreeMap::new(),
            attributes: BTreeSet::new(),
            extensions: BTreeMap::new(),
            private: None,
        };
        let mut i = 1;
        if parts.get(i).is_some_and(|s| script(s)) {
            tag.script = Some(parts[i].into());
            i += 1;
        }
        if parts.get(i).is_some_and(|s| region(s)) {
            tag.region = Some(parts[i].into());
            i += 1;
        }
        while parts.get(i).is_some_and(|s| variant(s)) {
            charge(0, 0)?;
            charge(STEP_WORK, 0)?;
            if !tag.variants.insert(parts[i].into()) {
                return Err(error());
            }
            i += 1;
        }
        tag.apply_aliases(parts[..i].join("-"));
        // The variant `posix` is the keyword `va-posix`.
        if tag.variants.remove("posix") {
            tag.unicode.insert("va".into(), "posix".into());
        }
        let mut keys = BTreeSet::new();
        while let Some(&key) = parts.get(i) {
            charge(0, 0)?;
            charge(STEP_WORK, 0)?;
            if key.len() != 1 || !keys.insert(key) {
                return Err(error());
            }
            i += 1;
            let start = i;
            if key == "x" {
                if start == parts.len() {
                    return Err(error());
                }
                tag.private = Some(parts[start..].join("-"));
                break;
            }
            while parts.get(i).is_some_and(|s| s.len() >= 2) {
                charge(0, 0)?;
                charge(STEP_WORK, 0)?;
                i += 1;
            }
            if start == i {
                return Err(error());
            }
            let extension = &parts[start..i];
            match key {
                "u" => tag.parse_unicode(extension)?,
                "t" => {
                    let value = transformed(charge, extension)?;
                    tag.extensions.insert(key.into(), value);
                }
                _ => {
                    tag.extensions.insert(key.into(), extension.join("-"));
                }
            }
        }
        Ok(tag)
    }

    fn apply_aliases(&mut self, raw_base: String) {
        if let Some(replacement) = alias("language", &raw_base) {
            self.language.clear();
            self.script = None;
            self.region = None;
            self.variants.clear();
            self.replace_language(replacement);
        } else if let Some(replacement) = alias("language", &self.language) {
            self.replace_language(replacement);
        }
        if let Some(script) = &mut self.script {
            if let Some(replacement) = alias("script", script) {
                *script = replacement.into();
            }
            script[..1].make_ascii_uppercase();
        }
        if let Some(region) = &mut self.region {
            // A contextual replacement, for the language, precedes the alias's first one.
            let contextual = alias("territory", &format!("{region}:{}", self.language));
            if let Some(replacement) = contextual.or_else(|| alias("territory", region)) {
                *region = replacement.into();
            }
            region.make_ascii_uppercase();
        }
        self.variants = std::mem::take(&mut self.variants)
            .into_iter()
            .map(|v| alias("variant", &v).map_or(v, str::to_owned))
            .collect();
    }

    fn replace_language(&mut self, replacement: &str) {
        let mut parts = replacement.split('-');
        self.language = parts.next().unwrap().into();
        for part in parts {
            if script(part) {
                self.script.get_or_insert_with(|| part.into());
            } else if region(part) {
                self.region.get_or_insert_with(|| part.into());
            } else {
                self.variants.insert(part.into());
            }
        }
    }

    fn parse_unicode(&mut self, parts: &[&str]) -> Run<()> {
        let attributes = parts.iter().take_while(|part| part.len() >= 3).count();
        self.attributes
            .extend(parts[..attributes].iter().map(|part| (*part).into()));
        let mut i = attributes;
        while i < parts.len() {
            let key = parts[i];
            if !key.as_bytes()[1].is_ascii_alphabetic() {
                return Err(range("locale Unicode extension key"));
            }
            i += 1;
            let first = i;
            while parts.get(i).is_some_and(|part| part.len() >= 3) {
                i += 1;
            }
            let value = canonical_keyword(key, &parts[first..i].join("-"));
            self.unicode.entry(key.into()).or_insert(value);
        }
        Ok(())
    }

    pub fn base(&self) -> String {
        let mut out = self.language.clone();
        for part in self.script.iter().chain(&self.region).chain(&self.variants) {
            append(&mut out, part);
        }
        out
    }

    pub fn full(&self) -> String {
        let mut out = self.base();
        let mut extensions = self.extensions.clone();
        if !self.unicode.is_empty() || !self.attributes.is_empty() {
            let mut parts = self.attributes.iter().cloned().collect::<Vec<_>>();
            for (key, value) in &self.unicode {
                parts.push(key.clone());
                if !value.is_empty() {
                    parts.push(value.clone());
                }
            }
            extensions.insert("u".into(), parts.join("-"));
        }
        for (key, value) in extensions {
            append(&mut out, &key);
            append(&mut out, &value);
        }
        if let Some(private) = &self.private {
            out.push_str("-x-");
            out.push_str(private);
        }
        out
    }
}

fn append(out: &mut String, part: &str) {
    out.push('-');
    out.push_str(part);
}

fn transformed(charge: &mut dyn FnMut(usize, usize) -> Run<()>, parts: &[&str]) -> Run<String> {
    let key = |s: &str| {
        s.len() == 2 && s.as_bytes()[0].is_ascii_alphabetic() && s.as_bytes()[1].is_ascii_digit()
    };
    let mut i = parts.iter().take_while(|s| !key(s)).count();
    let mut result = Vec::new();
    if i != 0 {
        // A transformed language has no extensions.
        if parts[..i].iter().any(|part| part.len() == 1) {
            return Err(range("transformed locale language"));
        }
        result.push(
            Tag::parse_with(&parts[..i].join("-"), charge)?
                .base()
                .to_ascii_lowercase(),
        );
    }
    let mut fields = BTreeMap::new();
    while i < parts.len() {
        let name = parts[i];
        i += 1;
        let first = i;
        while parts.get(i).is_some_and(|s| !key(s)) {
            if parts[i].len() < 3 {
                return Err(range("transformed locale value"));
            }
            i += 1;
        }
        if i == first || fields.insert(name, parts[first..i].join("-")).is_some() {
            return Err(range("transformed locale field"));
        }
    }
    for (name, value) in fields {
        result.extend([name.into(), value]);
    }
    Ok(result.join("-"))
}

pub(crate) fn canonical_keyword(key: &str, value: &str) -> String {
    match (key, value) {
        (_, "true") | ("kn" | "kb" | "kc" | "kh" | "kk", "yes") => String::new(),
        ("ca", "islamicc") => "islamic-civil".into(),
        ("ks", "primary") => "level1".into(),
        ("ks", "tertiary") => "level3".into(),
        ("ms", "imperial") => "uksystem".into(),
        ("sd", s) => alias("subdivision", s).unwrap_or(s).into(),
        _ => value.into(),
    }
}
