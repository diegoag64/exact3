//! The sounding fixture's buses and sounds by id, as JSON: the sidecar a page reads
//! to name the sound or bus an audio refusal names by its id.
fn main() {
    let audio = exact_game_web_sounding::sounds();
    let buses = audio.buses().map(|(id, name)| (id.0, name));
    let named = buses.chain(audio.sounds().map(|(id, name)| (id.0, name)));
    let rows: Vec<_> = named
        .map(|(id, name)| format!("\"{id:#018x}\":{name:?}"))
        .collect();
    println!("{{{}}}", rows.join(","));
}
