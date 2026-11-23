//! Web boundary refusals: one declaration feeds development sentences and delivery data.
#[cfg(any(test, all(target_arch = "wasm32", not(debug_assertions))))]
use exact_game_core::data::refusal::{Argument, Refusal};
use exact_game_core::{data::DecodeError, LinkRule, LoadError, Refused, SimError};
const SAVE_VERSION: u32 = 5;
pub(crate) struct WebRefusal {
    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    pub sentence: String,
    #[cfg(any(test, all(target_arch = "wasm32", not(debug_assertions))))]
    pub data: Refusal,
}
#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
impl std::fmt::Display for WebRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.sentence)
    }
}
#[cfg(any(test, all(target_arch = "wasm32", not(debug_assertions))))]
impl From<WebRefusal> for Argument {
    fn from(r: WebRefusal) -> Self {
        Self::Nested(Box::new(r.data))
    }
}
#[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
impl WebRefusal {
    pub(crate) fn write_into(&self, out: &mut Vec<u8>) {
        out.clear();
        let _ = self.data.write::<()>(|b| {
            out.extend_from_slice(b);
            Ok(())
        });
    }
}
#[cfg(any(test, all(target_arch = "wasm32", not(debug_assertions))))]
#[inline(never)]
fn make_data(code: &'static str, args: &mut [Option<Argument>]) -> Refusal {
    let mut arguments = Vec::new();
    for arg in args {
        if let Some(arg) = arg.take() {
            arguments.push(arg);
        }
    }
    Refusal { code, arguments }
}
macro_rules! refusals {
    ($( $name:ident ($($arg:ident : $ty:ty),*) = $code:literal : $message:literal; )*) => {
        $( #[allow(dead_code)] pub(crate) fn $name($($arg: $ty),*) -> WebRefusal {
            let _ = ($(&$arg),*);
            WebRefusal {
                #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
                sentence: format!($message),
                #[cfg(any(test, all(target_arch = "wasm32", not(debug_assertions))))]
                data: make_data($code, &mut [$(Some($arg.into())),*]),
            }
        } )*
    };
}
// The web build reads these declarations for the sidecar so both profiles render the same sentence.
refusals! {
    panicked() = "E0001": "game panicked; fix: open a new session from a save";
    stopped() = "E0003": "the game stopped; run the development build to read why";
    receipt_overflow() = "E0002": "refusal receipt exceeded 1,024 bytes; fix: see the console or reproduce in a development build";
    world_absent() = "E0100": "world absent; fix: call make first";
    alloc_failed() = "E0101": "input allocation failed; fix: send fewer bytes";
    world_exists() = "E0102": "world exists; fix: use load or a new session";
    missing_seed() = "E0103": "missing seed; fix: append eight seed bytes";
    bad_args(error: WebRefusal) = "E0104": "{error}; fix: encode game arguments";
    invalid_size() = "E0106": "invalid size; fix: use finite positive dimensions within 8192 pixels";
    view_absent() = "E0107": "view absent; fix: attach this view";
    one_view() = "E0108": "one view supported; fix: detach view zero first";
    targets_exhausted() = "E0109": "target ids exhausted; fix: open a new session";
    bad_input(error: WebRefusal) = "E0110": "{error}; fix: encode one InputEvent";
    invalid_frame_phase() = "E0112": "invalid phase; fix: use 0 through 1";
    invalid_report_phase() = "E0113": "invalid phase; fix: use 0 through 1";
    load_failed(error: WebRefusal) = "E0114": "{error}; fix: load a compatible save";
    stale_generation() = "E0115": "stale generation; fix: recover the device first";
    reader_foreign() = "E0117": "the reader was made by another session; fix: take with a reader this session's `reader` made";
    decode_end(at: usize) = "E0120": "the bytes end at offset {at}, inside a value";
    decode_invalid(at: usize, what: &'static str) = "E0121": "offset {at} does not hold {what}";
    decode_unknown_field(ty: u64, tag: u32) = "E0122": "type {ty:#018x} was saved with field tag {tag}, which it no longer declares; keep the field or register a migration";
    decode_missing_field(ty: u64, tag: u32) = "E0123": "type {ty:#018x} was saved without field tag {tag}; mark the field `#[data(default)]` or register a migration";
    decode_unknown_variant(ty: u64, tag: u32) = "E0124": "enum {ty:#018x} was saved with variant tag {tag}, which it does not declare";
    decode_too_long(capacity: usize, len: usize) = "E0125": "{len} items do not fit a fixed capacity of {capacity}";
    decode_reshaped(ty: u64) = "E0126": "type {ty:#018x} was saved in a shape it no longer has; register a migration";
    sim_duplicate_id(name: &'static str, other: &'static str) = "E0130": "`{name}` and `{other}` have one id; give one a `#[data(name = \"…\")]` of its own";
    sim_duplicate_list(name: &'static str) = "E0131": "the list `{name}` is registered twice";
    sim_derived_reads_nothing(name: &'static str) = "E0132": "the derived component `{name}` names nothing it reads; list the saved components it is computed from in `Rebuild::READS`";
    sim_derived_reads_unknown(name: &'static str, id: u64) = "E0133": "the derived component `{name}` reads {id:#018x}, which is no saved component or resource of this game";
    sim_shape(what: &'static str) = "E0134": "the registration is refused: {what}";
    sim_pause(field: &'static str, why: &'static str) = "E0135": "pause field `{field}`: {why}";
    sim_duplicate_capability(name: &'static str, first: usize, second: usize) = "E0136": "capabilities {first} and {second} of the registration, counted from zero, are both named `{name}`; a save finds a capability's state by its name: give each a name of its own";
    sim_content(id: u64, why: &'static str) = "E0137": "content resource {id:#018x} {why}; register its list once, then call `Registration::content` once";
    link_dead(index: u32, generation: u32) = "E0140": "it names {index}v{generation}, which is not alive";
    link_not_reciprocal() = "E0141": "it and a sibling do not name each other";
    link_not_an_end() = "E0142": "its first or its last child is not an end of its list";
    link_not_in_parents_list() = "E0143": "it is not in its parent's list of children";
    link_cycle() = "E0144": "it is under itself";
    link_other() = "E0145": "it breaks a parent relation rule";
    load_not_a_save() = "E0150": "the bytes are not a save of this engine";
    load_version(saved: u32, current: u32) = "E0151": "the save's format is version {saved}; this build reads {current}";
    load_chance(saved: u64, current: u64) = "E0152": "the save was made under chance mix {saved:#018x}; this build's is {current:#018x}";
    load_unknown_component(id: u64) = "E0153": "the save holds component {id:#018x}, which this game does not register; register its list, or migrate the save";
    load_unknown_resource(id: u64) = "E0154": "the save holds resource {id:#018x}, which this game does not register";
    load_duplicate_resource(id: u64) = "E0167": "the save's header names resource {id:#018x} twice; write each resource once";
    load_content_section(id: u64) = "E0168": "the content resource {id:#018x} has a non-empty value section; write its digest in the header and leave its section empty";
    load_unknown_capability(name: String) = "E0155": "the save holds state of the capability `{name}`, which this game does not register";
    load_unknown_storage(id: u64, storage: u8) = "E0156": "{id:#018x} is stored in form {storage}, which this build does not read";
    load_mismatch(what: &'static str, saved: u32, current: u32) = "E0157": "the save's {what} is {saved}; the game registers {current}";
    load_links(index: u32, generation: u32, rule: WebRefusal) = "E0158": "the save's parent relation is broken at {index}v{generation}: {rule}; a save this engine wrote holds no such row";
    load_content(content_id: u64, content: &'static str, saved: u64, current: u64) = "E0159": "the content `{content}` has digest {current:#018x}, but the save names {saved:#018x}; use the content that wrote the save, or start a new game";
    load_saved_content(resource_id: u64, resource: &'static str) = "E0169": "the resource `{resource}` is content in the save and an ordinary resource in this build; register it as content in both builds, or migrate the save";
    load_saved_resource(resource_id: u64, resource: &'static str) = "E0170": "the resource `{resource}` is an ordinary resource in the save and content in this build; register it as content in both builds, or migrate the save";
    refused_press_limit(player: u8, action: String) = "E0160": "player {player} action `{action}` exceeds 256 buffered actions; consume presses or bind fewer actions";
    refused_input_before_now(at: u64, now: u64) = "E0161": "an input for tick {at} cannot be admitted at tick {now}: stamp it with a tick that has not run";
    refused_restore_confirmed(checkpoint: u64, confirmed: u64) = "E0162": "a checkpoint at tick {checkpoint} is at or before the confirmed tick {confirmed}: what left the world then cannot be taken back; open the checkpoint as a new history";
    refused_restore_other() = "E0163": "the checkpoint belongs to another history: `open` it, or restore the simulation it was taken from";
    refused_confirm_ahead(through: u64, now: u64) = "E0164": "tick {through} has not run (the next is {now}), so it cannot be confirmed";
    refused_delivery_other() = "E0165": "the delivery was made for another history: make one with `Delivery::new` for this simulation's lifetime";
    refused_arguments(error: WebRefusal) = "E0166": "an event of arguments does not decode as the game's `Args` ({error}): queue the bytes `data::encode` gives for a value of that type, or call `set_args`";
}

#[rustfmt::skip]
pub(crate) fn decode_error(error: DecodeError) -> WebRefusal { match error {
    DecodeError::End { at } => decode_end(at),
    DecodeError::Invalid { at, what } => decode_invalid(at, what),
    DecodeError::UnknownField { ty, tag } => decode_unknown_field(ty, tag),
    DecodeError::MissingField { ty, tag } => decode_missing_field(ty, tag),
    DecodeError::UnknownVariant { ty, tag } => decode_unknown_variant(ty, tag),
    DecodeError::TooLong { capacity, len } => decode_too_long(capacity, len),
    DecodeError::Reshaped { ty } => decode_reshaped(ty),
} }
#[rustfmt::skip]
pub(crate) fn sim_error(error: SimError) -> WebRefusal { match error {
    SimError::DuplicateId { name, other } => sim_duplicate_id(name, other),
    SimError::DuplicateList { name } => sim_duplicate_list(name),
    SimError::DerivedReadsNothing { name } => sim_derived_reads_nothing(name),
    SimError::DerivedReadsUnknown { name, id } => sim_derived_reads_unknown(name, id),
    SimError::Shape { what } => sim_shape(what),
    SimError::Pause { field, why } => sim_pause(field, why),
    SimError::DuplicateCapability { name, first, second } => sim_duplicate_capability(name, first, second),
    SimError::Content { id, why } => sim_content(id, why),
} }
#[rustfmt::skip]
pub(crate) fn link_rule(rule: LinkRule) -> WebRefusal { match rule {
    LinkRule::Dead(e) => link_dead(e.index, e.generation),
    LinkRule::NotReciprocal => link_not_reciprocal(),
    LinkRule::NotAnEnd => link_not_an_end(),
    LinkRule::NotInItsParentsList => link_not_in_parents_list(),
    LinkRule::Cycle => link_cycle(),
    _ => link_other(),
} }
#[rustfmt::skip]
pub(crate) fn load_error(error: LoadError) -> WebRefusal { match error {
    LoadError::NotASave => load_not_a_save(),
    LoadError::Version { saved } => load_version(saved, SAVE_VERSION),
    LoadError::Chance { saved, current } => load_chance(saved, current),
    LoadError::UnknownComponent { id } => load_unknown_component(id),
    LoadError::UnknownResource { id } => load_unknown_resource(id),
    LoadError::DuplicateResource { id } => load_duplicate_resource(id),
    LoadError::ContentSection { id } => load_content_section(id),
    LoadError::UnknownCapability { name } => load_unknown_capability(name),
    LoadError::UnknownStorage { id, storage } => load_unknown_storage(id, storage),
    LoadError::ResourceClass { id, name, saved_content } => match saved_content { true => load_saved_content(id, name), false => load_saved_resource(id, name) },
    LoadError::Mismatch { what, saved, current } => load_mismatch(what, saved, current),
    LoadError::ContentMismatch { id, name, saved, current } => load_content(id, name, saved, current),
    LoadError::Registration(e) => sim_error(e),
    LoadError::Decode(e) => decode_error(e),
    LoadError::Links { entity, rule } => load_links(entity.index, entity.generation, link_rule(rule)),
} }
#[rustfmt::skip]
pub(crate) fn refused_error(error: Refused) -> WebRefusal { match error {
    Refused::PressLimit { player, action } => refused_press_limit(player.0, action),
    Refused::InputBeforeNow { at, now } => refused_input_before_now(at.0, now.0),
    Refused::RestoreConfirmed { checkpoint, confirmed } => refused_restore_confirmed(checkpoint.0, confirmed.0),
    Refused::RestoreOtherHistory => refused_restore_other(),
    Refused::ConfirmAhead { through, now } => refused_confirm_ahead(through.0, now.0),
    Refused::DeliveryOtherHistory => refused_delivery_other(),
    Refused::Arguments(e) => refused_arguments(decode_error(e)),
} }

#[cfg(test)]
#[path = "../tests/unit/refusal.rs"]
mod tests;
