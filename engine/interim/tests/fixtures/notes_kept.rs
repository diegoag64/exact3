use exact_engine_interim::{Interim, KeptDeclared, ReplyEntry, SelectedLinks};

type Kept = Interim<KeptDeclared<(), false, true>>;

/// Boot with the image the second argument names, drive, and write the image `take_kept`
/// gives after the URL line.
fn kept(mut engine: Kept) {
    let image = input(2);
    engine.open_kept("/", &image).unwrap();
    let mut shown = Snapshot::default();
    drive(&mut engine, &mut shown, !image.is_empty());
    if let Some(kept) = engine.take_kept() {
        std::io::Write::write_all(&mut std::io::stdout(), &kept).unwrap();
    }
}

/// Notes' registry selection: requests and their reply entry, and no list entry.
fn selected() -> SelectedLinks<KeptDeclared<(), false, true>> {
    SelectedLinks::from_registry(links().into(), Some(ReplyEntry::LINKED), None, None)
}
