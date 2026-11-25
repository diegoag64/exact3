//! Plain-data bindings table by player, with validation and a canonical text form.
use crate::control::{is_known_key_code, AxisSource, CompositeKeys, Control, DeviceKind};
#[cfg(not(any(
    exact_delivery_refusals,
    exact_input_delivery_refusals,
    all(target_arch = "wasm32", not(debug_assertions))
)))]
use crate::control::{nearest_controls, MAX_CONTROL_NAME};
use exact_game_core::data::shared_sort_by;
use exact_game_core::Player;
use std::fmt::{self, Write as _};
/// Dead zone and scale for an axis binding.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AxisConfig {
    pub dead_zone: f32,
    /// Nonzero, finite, in [-1024, 1024].
    pub scale: f32,
}
impl Default for AxisConfig {
    fn default() -> Self {
        Self::new(0.0, 1.0).expect("default axis config is valid")
    }
}
impl AxisConfig {
    pub fn new(dead_zone: f32, scale: f32) -> Result<Self, BindingError> {
        let dead_zone = dead_zone + 0.0;
        let c = Self { dead_zone, scale };
        c.validate()?;
        Ok(c)
    }
    pub(crate) fn validate(&self) -> Result<(), BindingError> {
        self.validate_limit(1024.0)
    }
    pub(crate) fn validate_limit(&self, limit: f32) -> Result<(), BindingError> {
        let (dz, sc) = (self.dead_zone, self.scale);
        if !dz.is_finite() || !(0.0..1.0).contains(&dz) {
            return Err(BindingError::InvalidAxis(format!(
                "dead_zone {dz}; use a finite value in [0, 1)"
            )));
        }
        if !sc.is_finite() || sc == 0.0 || sc.abs() > limit {
            return Err(BindingError::InvalidAxis(format!(
                "scale {sc}; use a nonzero finite scale in [-1024, 1024]"
            )));
        }
        Ok(())
    }
}
/// Why a bindings table or text form was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BindingError {
    UnknownControl(String),
    Ambiguous(Player, String, String),
    InvalidAxis(String),
    InvalidTarget(String),
    Parse(usize, String),
}
impl fmt::Display for BindingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownControl(c) => format_unknown_control(f, c, false),
            Self::Ambiguous(p, a, b) => write!(f, "ambiguous binding for p{}: {a} vs {b}; remove one overlapping binding", p.0),
            Self::InvalidAxis(why) => write!(f, "invalid axis: {why}"),
            Self::InvalidTarget(t) => write!(f, "invalid target `{t}`; use nonempty ASCII graphic characters except #, with no spaces or newlines"),
            Self::Parse(line, why) => write!(f, "bindings line {line}: {why}"),
        }
    }
}
impl std::error::Error for BindingError {}

#[cfg(all(test, debug_assertions))]
pub(crate) struct SeededUnknownControl(String);

#[cfg(all(test, debug_assertions))]
impl BindingError {
    pub(crate) fn seeded_without_suggestion(self) -> SeededUnknownControl {
        let Self::UnknownControl(name) = self else {
            panic!("seed only applies to an unknown control")
        };
        SeededUnknownControl(name)
    }
}

#[cfg(all(test, debug_assertions))]
impl fmt::Display for SeededUnknownControl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        format_unknown_control(f, &self.0, true)
    }
}

fn format_unknown_control(
    f: &mut fmt::Formatter<'_>,
    name: &str,
    _suppress_suggestion: bool,
) -> fmt::Result {
    #[cfg(any(
        exact_delivery_refusals,
        exact_input_delivery_refusals,
        all(target_arch = "wasm32", not(debug_assertions))
    ))]
    {
        let _ = f;
        crate::refusal::unknown_control(name.to_owned());
    }
    #[cfg(not(any(
        exact_delivery_refusals,
        exact_input_delivery_refusals,
        all(target_arch = "wasm32", not(debug_assertions))
    )))]
    {
        if name.is_empty() {
            return f.write_str("unknown physical control is empty; use a listed control name");
        }
        if name.len() > MAX_CONTROL_NAME {
            return write!(
                f,
                "unknown physical control name is {} bytes; use at most {MAX_CONTROL_NAME} bytes",
                name.len()
            );
        }
        if _suppress_suggestion {
            return write!(
                f,
                "unknown physical control `{name}`; use a listed control name"
            );
        }
        let nearest = nearest_controls(name);
        write!(
            f,
            "unknown physical control `{name}`; use one of `{}`, `{}`, `{}`",
            nearest[0], nearest[1], nearest[2]
        )
    }
}
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingsFault {
    AcceptUnknown,
    AcceptAmbiguous,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum EntryKind {
    Action(Control),
    Axis(AxisSource, AxisConfig),
    Composite(CompositeKeys, AxisConfig),
}
impl EntryKind {
    pub(crate) fn channels(&self) -> Vec<String> {
        match self {
            Self::Action(c) => vec![c.channel().into()],
            Self::Axis(s, _) => s.axes().iter().map(|a| a.as_str().into()).collect(),
            Self::Composite(k, _) => k.to_vec(),
        }
    }
    pub(crate) fn device_kind(&self) -> DeviceKind {
        match self {
            Self::Action(c) => c.kind(),
            Self::Axis(..) => DeviceKind::Gamepad,
            Self::Composite(..) => DeviceKind::Keyboard,
        }
    }
    pub(crate) fn label(&self) -> String {
        match self {
            Self::Action(c) => c.as_str().into(),
            Self::Axis(s, _) => s.as_str().into(),
            Self::Composite(k, _) => k.join("/"),
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Entry(pub Player, pub String, pub EntryKind);
impl Entry {
    fn desc(&self) -> String {
        format!("`{}` (`{}`)", self.2.label(), self.1)
    }
}
/// Plain-data table of physical-control bindings scoped by player.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bindings {
    pub(crate) entries: Vec<Entry>,
}
pub(crate) fn check_target(s: &str) -> Result<(), BindingError> {
    if s.is_empty() || s.bytes().any(|b| !b.is_ascii_graphic() || b == b'#') {
        return Err(BindingError::InvalidTarget(s.into()));
    }
    Ok(())
}
fn parse_keys(keys: [&str; 4], loose: bool) -> Result<CompositeKeys, BindingError> {
    if let Some(bad) = keys.into_iter().find(|k| !loose && !is_known_key_code(k)) {
        return Err(BindingError::UnknownControl(bad.into()));
    }
    Ok([
        keys[0].to_owned(),
        keys[1].to_owned(),
        keys[2].to_owned(),
        keys[3].to_owned(),
    ])
}
fn parse_opts(tokens: &[&str], line: usize) -> Result<AxisConfig, BindingError> {
    let pe = |m: String| BindingError::Parse(line, m);
    let mut c = AxisConfig::default();
    for tok in tokens {
        let (k, v) = tok.split_once('=').ok_or_else(|| pe((*tok).into()))?;
        let n: f32 = v.parse().map_err(|_| pe(format!("bad `{v}`")))?;
        match k {
            "dead_zone" => c.dead_zone = n + 0.0,
            "scale" => c.scale = n,
            _ => return Err(pe(format!("unknown `{k}`"))),
        }
    }
    c.validate()?;
    Ok(c)
}
impl Bindings {
    pub fn new() -> Self {
        Self::default()
    }
    /// Parses bindings from text; refuses unknown controls and ambiguous pairs.
    pub fn parse(text: &str) -> Result<Self, BindingError> {
        Self::parse_inner(text, None)
    }
    #[doc(hidden)]
    pub fn parse_seeded(text: &str, fault: BindingsFault) -> Result<Self, BindingError> {
        Self::parse_inner(text, Some(fault))
    }
    fn parse_inner(text: &str, _fault: Option<BindingsFault>) -> Result<Self, BindingError> {
        #[cfg(debug_assertions)]
        let loose = _fault == Some(BindingsFault::AcceptUnknown);
        #[cfg(not(debug_assertions))]
        let loose = false;
        let mut out = Self::new();
        for (i, raw) in text.lines().enumerate() {
            let (line, s) = (i + 1, raw.split('#').next().unwrap_or("").trim());
            let pe = |m: String| BindingError::Parse(line, m);
            if s.is_empty() {
                continue;
            }
            let t: Vec<&str> = s.split_whitespace().collect();
            if t.len() < 4 {
                return Err(pe("too few tokens".into()));
            }
            let p = t[0].strip_prefix('p').and_then(|x| x.parse().ok());
            let player = Player(p.ok_or_else(|| pe(format!("bad player `{}`", t[0])))?);
            check_target(t[2])?;
            let kind = match t[1] {
                "action" if t.len() == 4 => EntryKind::Action(
                    Control::parse(t[3])
                        .or_else(|e| loose.then(|| Control::Key(t[3].into())).ok_or(e))?,
                ),
                "axis" => {
                    let src = AxisSource::parse(t[3]).or(loose.then_some(AxisSource::LeftStick));
                    let src = src.ok_or_else(|| BindingError::UnknownControl(t[3].into()))?;
                    EntryKind::Axis(src, parse_opts(&t[4..], line)?)
                }
                "composite" if t.len() >= 7 => EntryKind::Composite(
                    parse_keys([t[3], t[4], t[5], t[6]], loose)?,
                    parse_opts(&t[7..], line)?,
                ),
                other => return Err(pe(format!("invalid `{other}`"))),
            };
            out.entries.push(Entry(player, t[2].into(), kind));
        }
        out.sort();
        #[cfg(debug_assertions)]
        let check = _fault != Some(BindingsFault::AcceptAmbiguous);
        #[cfg(not(debug_assertions))]
        let check = true;
        if check {
            out.validate()?;
        }
        Ok(out)
    }
    fn sort(&mut self) {
        let rank = |k: &EntryKind| {
            u8::from(!matches!(k, EntryKind::Action(_)))
                + u8::from(matches!(k, EntryKind::Composite(..)))
        };
        shared_sort_by(&mut self.entries, |a, b| {
            a.0.cmp(&b.0)
                .then_with(|| rank(&a.2).cmp(&rank(&b.2)))
                .then_with(|| a.2.label().cmp(&b.2.label()))
                .then_with(|| a.1.cmp(&b.1))
        });
    }
    fn insert(&mut self, e: Entry) -> Result<&mut Self, BindingError> {
        self.insert_checked(e, true)
    }
    pub(crate) fn insert_checked(
        &mut self,
        e: Entry,
        check: bool,
    ) -> Result<&mut Self, BindingError> {
        if check {
            check_target(&e.1)?;
        }
        let mut next = self.clone();
        next.entries.push(e);
        next.sort();
        next.validate()?;
        *self = next;
        Ok(self)
    }
    /// Serializes to the canonical text form accepted by [`Bindings::parse`].
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for Entry(p, n, kind) in &self.entries {
            let (tag, rhs, cfg) = match kind {
                EntryKind::Action(c) => ("action", c.as_str().into(), None),
                EntryKind::Axis(s, c) => ("axis", s.as_str().into(), Some(*c)),
                EntryKind::Composite(k, c) => ("composite", k.join(" "), Some(*c)),
            };
            let _ = write!(out, "p{} {tag} {n} {rhs}", p.0);
            if let Some(c) = cfg {
                if c.dead_zone != 0.0 {
                    let _ = write!(out, " dead_zone={}", c.dead_zone);
                }
                if c.scale != 1.0 {
                    let _ = write!(out, " scale={}", c.scale);
                }
            }
            out.push('\n');
        }
        out
    }
    /// Each binding in canonical order, as plain parts: its player, its target, the
    /// names of the controls it reads (an action's one, an axis's source, a
    /// composite's four keys), and an axis's shaping (none for an action).
    pub fn each(&self, mut f: impl FnMut(Player, &str, &[&str], Option<AxisConfig>)) {
        for Entry(player, target, kind) in &self.entries {
            match kind {
                EntryKind::Action(c) => f(*player, target, &[c.as_str()], None),
                EntryKind::Axis(s, c) => f(*player, target, &[s.as_str()], Some(*c)),
                EntryKind::Composite(k, c) => {
                    f(*player, target, &[&k[0], &k[1], &k[2], &k[3]], Some(*c))
                }
            }
        }
    }
    pub fn bind_action(&mut self, p: Player, a: &str, c: &str) -> Result<&mut Self, BindingError> {
        self.insert(Entry(p, a.into(), EntryKind::Action(Control::parse(c)?)))
    }
    pub fn bind_axis(
        &mut self,
        p: Player,
        a: &str,
        s: &str,
        cfg: AxisConfig,
    ) -> Result<&mut Self, BindingError> {
        let src = AxisSource::parse(s).ok_or_else(|| BindingError::UnknownControl(s.into()))?;
        self.insert(Entry(p, a.into(), EntryKind::Axis(src, cfg)))
    }
    pub fn bind_composite(
        &mut self,
        p: Player,
        a: &str,
        k: [&str; 4],
        cfg: AxisConfig,
    ) -> Result<&mut Self, BindingError> {
        let kind = EntryKind::Composite(parse_keys(k, false)?, cfg);
        self.insert(Entry(p, a.into(), kind))
    }
    pub fn unbind_player(&mut self, player: Player) {
        self.entries.retain(|e| e.0 != player);
    }
    /// Refuses overlapping physical channels or action/axis name collisions per player.
    pub fn validate(&self) -> Result<(), BindingError> {
        for rows in self.entries.chunk_by(|a, b| a.0 == b.0) {
            let (p, mut seen) = (rows[0].0, Vec::<(&str, String)>::new());
            let mut claim = |ch, d: String| -> Result<(), BindingError> {
                if let Some((_, a)) = seen.iter().find(|(c, _)| *c == ch) {
                    return Err(BindingError::Ambiguous(p, a.clone(), d));
                }
                seen.push((ch, d));
                Ok(())
            };
            for e in rows {
                match &e.2 {
                    EntryKind::Action(c) => claim(c.channel(), e.desc())?,
                    EntryKind::Axis(s, c) => {
                        c.validate()?;
                        for a in s.axes() {
                            claim(a.as_str(), e.desc())?;
                        }
                    }
                    EntryKind::Composite(k, c) => {
                        c.validate()?;
                        for x in k {
                            claim(x, format!("`{x}` (`{}`)", e.1))?;
                        }
                    }
                }
            }
            let is_act = |e: &Entry| matches!(e.2, EntryKind::Action(_));
            for a in rows {
                if let Some(x) = rows.iter().find(|e| is_act(a) && !is_act(e) && e.1 == a.1) {
                    return Err(BindingError::Ambiguous(p, a.desc(), x.desc()));
                }
            }
        }
        Ok(())
    }
}
impl fmt::Display for Bindings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_text())
    }
}
