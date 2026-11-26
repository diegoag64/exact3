//! The replay's refusals, E0900 to E0999 and from E0500: each a code and plain arguments, whose sentence a development
//! build formats and a delivery leaves to the table beside it. A refusal from beneath the
//! replay (the core's, the codec's) travels nested, as a refusal of its own (`cause.rs`).
#![allow(unexpected_cfgs)]
use crate::Error;
use exact_game_data::refusal::Fragment;

macro_rules! refusals {
    ($( $name:ident ($($arg:ident : $ty:ty),*) = $code:literal : $message:literal; )*) => {
        $( #[cold] #[inline(never)] #[allow(dead_code)] pub(crate) fn $name($($arg: $ty),*) -> Error {
            #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
            { Error(Fragment::new(format!($message), $code, vec![$($arg.into()),*])) }
            #[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
            { Error(Fragment::delivery($code, vec![$($arg.into()),*])) }
        } )*
    };
}

// The web build reads this declaration to emit the same templates and argument names.
refusals! {
    capsule_size(len: usize, limit: usize) = "E0900": "a capsule of {len} bytes is over the limit of {limit}; record or export a shorter span, or keep fewer saved checkpoints";
    malformed(cause: Fragment) = "E0901": "{cause}";
    format() = "E0902": "unknown capsule format; use a reader for this version";
    suffix() = "E0903": "bytes after the end record; remove the suffix";
    end_digest() = "E0904": "capsule end digest differs; repair its bytes";
    missing_end() = "E0905": "missing end record";
    header_fact() = "E0906": "duplicate or optional header fact";
    frame_first() = "E0907": "a frame needs its tick first";
    tick_fact() = "E0908": "duplicate tick fact";
    checkpoint(cause: Fragment) = "E0909": "{cause}";
    duplicate_checkpoint() = "E0910": "duplicate saved checkpoint";
    unknown_part(tag: u16) = "E0911": "unknown required or misplaced part {tag}; use the matching reader";
    missing_header(tag: u16) = "E0912": "missing header part {tag}";
    empty_frame(frame: Fragment) = "E0913": "empty {frame} frame; omit it until it contains admitted events";
    invalid_frame(frame: Fragment, tick: u64) = "E0914": "invalid {frame} frame at tick {tick}; correct its kind, player and target tick";
    tick_range() = "E0915": "invalid tick range or interval; supply confirmed ticks";
    hash_ceiling() = "E0916": "hash interval is above the ceiling of 64 ticks; record with `hash_every` at most 64";
    tick_order() = "E0917": "tick records must be unique and ordered";
    frame_order() = "E0918": "tick frames must be unique, in range and ordered";
    frame_tick() = "E0919": "frame enqueue tick differs from its record";
    interval_facts() = "E0920": "missing or misplaced interval facts or empty tick record";
    missing_boundary() = "E0921": "missing interval boundary";
    fold_stopped() = "E0922": "validation fold counter stopped the check";
    chain_differs() = "E0923": "boundary chain differs; repair the recorded frames and checks";
    frame_arguments() = "E0925": "arguments";
    frame_messages() = "E0926": "messages";
    frame_player(player: u8) = "E0927": "player {player}";
    shape_record() = "E0930": "input shape needs a record";
    kind_shape() = "E0931": "missing input kind shape";
    name_conflict() = "E0932": "conflicting input name";
    event_field() = "E0933": "missing event field";
    event_number() = "E0934": "invalid event number";
    payload_prefix() = "E0935": "payload needs 0x";
    event_count() = "E0936": "invalid event count";
    option_word() = "E0937": "option needs some or none";
    text_names() = "E0938": "the text form needs the input's declared names, which a delivery build and the capsules it records do not hold; use a development or native build, or the binary form";
    missing_event_name() = "E0939": "missing event name in input shapes";
    event_tag() = "E0940": "unknown event tag";
    event_stamp() = "E0941": "event needs @target:player";
    extra_fields() = "E0942": "extra event fields";
    half_byte() = "E0943": "hex payload has a half byte";
    name_escape() = "E0944": "incomplete name escape";
    text_field() = "E0945": "missing text field";
    text_number() = "E0946": "invalid text number";
    text_version() = "E0947": "unknown capsule text version";
    text_tick_first() = "E0948": "text frame needs its tick line first";
    identity_field() = "E0949": "extra identity field";
    optional_payload() = "E0950": "missing optional payload";
    text_part() = "E0951": "unknown text part";
    text_cause(cause: Fragment) = "E0952": "{cause}";
    int_digit() = "E0953": "invalid digit found in string";
    utf8_invalid(len: usize, at: usize) = "E0954": "invalid utf-8 sequence of {len} bytes from index {at}";
    utf8_incomplete(at: usize) = "E0955": "incomplete utf-8 byte sequence from index {at}";
    recorder_history() = "E0960": "recorder belongs to another history; start a new recorder";
    observe_unconfirmed() = "E0961": "observe requires confirmation; use the rollback recorder";
    cursor(why: &'static str) = "E0962": "{why}";
    skipped_tick() = "E0963": "observe each confirmed tick; an enqueue tick was skipped";
    one_tick() = "E0964": "record one confirmed tick at a time";
    content_edit() = "E0965": "this build records no content edit; record with a build that has the capsule's content parts";
    refused(cause: Fragment) = "E0966": "{cause}";
    identity() = "E0967": "capsule identity differs from the running build; use the recorded build";
    schema() = "E0968": "capsule schema differs; use the recorded schema";
    chance() = "E0969": "capsule chance id differs; use the recorded mix";
    rate() = "E0970": "capsule rate differs; use the recorded registration";
    load(cause: Fragment) = "E0971": "{cause}";
    checkpoint_identity() = "E0972": "saved checkpoint identity differs from the running build";
    checkpoint_schema() = "E0973": "saved checkpoint schema or rate differs";
    starting_arguments() = "E0974": "starting arguments differ from the header; use the matching starting save";
    checkpoint_seed() = "E0975": "saved checkpoint seed or tick differs";
    registration(cause: Fragment) = "E0976": "{cause}";
    starting_tick() = "E0977": "starting save tick differs";
    frame_input(frame: Fragment, tick: u64, cause: Fragment) = "E0978": "{frame} at tick {tick}: {cause}";
    outside(tick: u64) = "E0979": "tick {tick} is outside this capsule; choose a recorded boundary";
    callback_panicked(tick: u64) = "E0980": "playback callback panicked at tick {tick}; seek to a validated checkpoint as a new history";
    before_playback() = "E0981": "target is before playback; use seek";
    hash_differs(tick: u64) = "E0982": "replay hash or emitted digest differs at tick {tick}; use the recorded build and inputs";
    checkpoint_hash() = "E0983": "checkpoint hash differs; seek to an earlier validated checkpoint";
    shapes_malformed(cause: Fragment) = "E0984": "capsule input shapes do not decode ({cause}); use the recorded build";
    shape_changed(id: u64, name: String) = "E0985": "capsule input shape changes `{name}` (input {id:#018x}); use the recorded build";
    shape_variant(id: u64, name: String) = "E0986": "capsule input shape has variant {name} (input {id:#018x}) this build lacks; use the recorded build";
    probe_boundary() = "E0987": "probe chain needs an interval boundary";
    search_range() = "E0988": "search needs equal tick ranges; select the same recorded span";
    search_interval() = "E0989": "chain hash interval differs; record both runs at the same interval";
    search_version() = "E0990": "chain version differs; use comparable chain versions";
    frontier_tick(tick: u64) = "E0991": "frontier frames must name the frontier tick {tick}; stamp the frame there";
    frame_conflict(frame: Fragment, tick: u64) = "E0992": "conflicting {frame} frame at tick {tick}; resend the original frame";
    stalled(tick: u64, end: u64) = "E0993": "playback stalled at tick {tick} before end {end}; record a resume at the stalled tick or end the capsule there";
    window_full() = "E0994": "rollback window is full; resume the stalled tick or confirm retained ticks before advancing";
    confirmed(tick: u64) = "E0995": "tick {tick} is confirmed; send an unconfirmed frame";
    future(tick: u64, now: u64) = "E0996": "tick {tick} is in the future at {now}; send a past or present frame";
    outside_window(tick: u64, window: u64, now: u64) = "E0997": "tick {tick} is outside the {window}-tick window at {now}; increase the window";
    unrun() = "E0998": "cannot confirm an unrun tick; advance first";
    released() = "E0999": "recording checkpoint was released; confirm within the window";
    not_recording() = "E0924": "start with Rollback::recording";
    count(count: usize, at: usize, left: usize) = "E0929": "a count of {count} at offset {at} is more than the {left} bytes left can hold";
    nothing_held(count: usize, at: usize) = "E0956": "a count of {count} at offset {at} is of values that hold nothing; a list's values each hold a byte at least";
    unconfirmed() = "E0928": "confirm all ticks before finishing the capsule";
    recording_full(tick: u64, len: usize, limit: usize) = "E0957": "recording tick {tick} would make the capsule {len} bytes, over the limit of {limit}; finish it at the tick before, and record the rest in another capsule";
    starting_save_size(len: usize, limit: usize) = "E0958": "a capsule starting from this save is {len} bytes, over the limit of {limit}; start the recording from a smaller world";
    text_size(len: usize, limit: usize) = "E0959": "a capsule's text of {len} bytes is over the text limit of {limit}; read it in its binary form";
    int_empty() = "E0500": "cannot parse integer from empty string";
    int_over() = "E0501": "number too large to fit in target type";
    int_under() = "E0502": "number too small to fit in target type";
    int_zero() = "E0503": "number would be zero for non-zero type";
    int_other() = "E0504": "invalid integer";
    shape_changed_id(id: u64) = "E0505": "capsule input shape changes input {id:#018x}; use the recorded build";
    shape_variant_id(id: u64) = "E0506": "capsule input shape has input {id:#018x}, which this build lacks; use the recorded build";
    event_name(name: String) = "E0507": "unknown event name {name}";
    input_print(name: String, print: u64, tag: u32) = "E0508": "capsule input `{name}` ({print:#018x}) is not this build's input at tag {tag}: it was renamed, or exchanged with another of its shape; use the recorded build";
    input_print_id(print: u64, tag: u32) = "E0509": "capsule input {print:#018x} is not this build's input at tag {tag}: it was renamed, or exchanged with another of its shape; use the recorded build";
    unprinted() = "E0510": "the capsule's inputs carry no fingerprints of their names, being written before them, and it or this build holds no names to compare; open it in a native or development build, or record it again";
    claim_start() = "E0511": "a claim records a new world from tick zero, holding and queuing no input; start the recorder before the first tick";
    claim_content(tick: u64) = "E0512": "a claim's inputs are a player's alone: the content edit queued at tick {tick} is refused; record the claim with the content its build ships";
    claim_arguments(tick: u64) = "E0513": "a claim's inputs are a player's alone: the arguments queued at tick {tick} change more than its pause field; record it under `history` or `rolling`";
    detached() = "E0514": "this recorder was detached from its world and records no more; take its capsule, and start a new recorder to record";
    spill_none(bytes: usize) = "E0515": "the history's input archive is past {bytes} bytes and it has no sink to spill to; give it a sink, or record under `rolling`";
    spill_failed(at: u64) = "E0516": "the history's sink failed a write at offset {at}; what the history holds replays: take its capsule, and start a new history with a sink that writes";
    sink_read(at: u64) = "E0517": "the history's sink did not read back the bytes it wrote at offset {at}; give the history the sink it wrote to";
    supplied(at: u64) = "E0518": "a capsule supplies this world's inputs, so the live event for tick {at} is refused; take the capsule's supply away to play";

}
