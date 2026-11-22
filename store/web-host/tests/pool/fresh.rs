//! What an open says of the store it found (INTERFACE.md, "Whether the store is new"): new
//! exactly where no manifest named a log, and never again once an open was answered, until
//! a destroy is. Every raw file call is a crash point.
use super::{crash_images, put, rows, Rig, Seed, PIECE};
use exact_store_api::{Batch, Durability, Operation, Store};
use exact_store_faults::{Files, Image, Rows};

/// A new worker's open of an image: what it said, and the rows it found.
fn said(image: &Image, seed: Seed, epoch: u64) -> Result<(bool, Rows), String> {
    let rig = Rig::new(Files::from_image(image.clone()), PIECE, seed);
    let store = rig
        .open(epoch)
        .map_err(|failure| failure.refusal.to_string())?;
    Ok((store.fresh, rows(&store)))
}

/// What a worker over `image` leaves durable, and every crash image of the calls `act`
/// makes: one set at each raw file call, and one behind the last.
fn crashed(image: &Image, seed: Seed, act: impl FnOnce(&Rig)) -> (Image, Vec<Image>) {
    let rig = Rig::new(Files::from_image(image.clone()), PIECE, seed);
    rig.trace.borrow_mut().cuts = Some(Vec::new());
    act(&rig);
    let mut cuts = rig.trace.borrow_mut().cuts.take().unwrap();
    cuts.push(rig.disk.crash());
    let images = cuts.iter().flat_map(|cut| crash_images(cut, (96, 16)));
    (rig.disk.crash().resolve("-").unwrap(), images.collect())
}

/// The counts of opens that said new and that did not, in each part.
#[derive(Debug, Default, PartialEq)]
struct Told {
    first: [usize; 2],
    answered: [usize; 2],
    destroyed: [usize; 2],
    after: [usize; 2],
}

fn told(seed: Seed) -> Result<Told, String> {
    let mut told = Told::default();
    // A first open says new. Crashed at each of its calls, the next open says new until a
    // manifest names the log, and an open of what that open left never does.
    let (opened, first) = crashed(&Image::default(), seed, |rig| drop(rig.open(1).unwrap()));
    if !said(&Image::default(), seed, 1)?.0 {
        return Err("a first open did not say the store is new".into());
    }
    for image in &first {
        let (new, _) = said(image, seed, 1)?;
        told.first[usize::from(new)] += 1;
        let (left, _) = crashed(image, seed, |rig| drop(rig.open(1).unwrap()));
        if said(&left, seed, 1)?.0 {
            return Err("an open behind an answered open said the store is new".into());
        }
    }
    // A store that was opened, committed to and emptied is not new, at any crash.
    let (emptied, answered) = crashed(&opened, seed, |rig| {
        let mut store = rig.open(1).unwrap();
        store.commit(&put(1), Durability::Strict).unwrap();
        let delete = Batch::new([Operation::Delete(vec![1])]).unwrap();
        store.commit(&delete, Durability::Strict).unwrap();
        while store.maintain().unwrap() {}
    });
    for image in answered.iter().chain([&opened, &emptied]) {
        let (new, _) = said(image, seed, 1)?;
        told.answered[usize::from(new)] += 1;
        if new {
            return Err("an open of a store that was opened before said it is new".into());
        }
    }
    if !said(&emptied, seed, 1)?.1.is_empty() {
        return Err("the emptied store holds a row".into());
    }
    // A destroy of a store that holds a row, crashed at each call: the next open finds the
    // row and says nothing new, or finds none and says new. Behind it the store is new.
    let (held, _) = crashed(&emptied, seed, |rig| {
        let mut store = rig.open(1).unwrap();
        store.commit(&put(1), Durability::Strict).unwrap();
    });
    let (gone, destroyed) = crashed(&held, seed, |rig| rig.destroy().unwrap());
    for image in destroyed.iter().chain([&gone]) {
        let (new, found) = said(image, seed, 2)?;
        told.destroyed[usize::from(new)] += 1;
        if new == found.is_empty() {
            continue;
        }
        return Err(format!(
            "an open that found {} rows behind a destroy said new: {new}",
            found.len()
        ));
    }
    if !said(&gone, seed, 2)?.0 {
        return Err("an open behind a destroy did not say the store is new".into());
    }
    // The open behind the destroy, crashed at each call, leaves a store with no row that
    // is new until a manifest names its log. Answered, the open behind it says nothing new.
    let (again, reopening) = crashed(&gone, seed, |rig| drop(rig.open(2).unwrap()));
    for image in &reopening {
        let (new, found) = said(image, seed, 2)?;
        told.after[usize::from(new)] += 1;
        if !found.is_empty() {
            return Err("a crashed open behind a destroy found a row".into());
        }
    }
    if said(&again, seed, 2)?.0 {
        return Err("the second open behind a destroy said the store is new".into());
    }
    Ok(told)
}

#[test]
fn an_open_says_new_exactly_where_it_found_no_store() {
    let told = told(Seed::Sound).unwrap();
    println!("an open says new: {told:?}");
    // Both answers are met in a crashed first open and in a crashed destroy, and the
    // counts are the crash model's, so a change of them is a change of what was checked.
    assert!(told.first[0] >= 1 && told.first[1] >= 4, "{told:?}");
    assert!(told.answered[0] >= 40 && told.answered[1] == 0, "{told:?}");
    assert!(told.destroyed[0] >= 4 && told.destroyed[1] >= 4, "{told:?}");
    assert!(told.after[0] >= 1 && told.after[1] >= 4, "{told:?}");
}

#[test]
fn seeded_pool_that_says_new_by_the_files_it_holds_is_refused() {
    let finding = told(Seed::NewByFiles).unwrap_err();
    assert_eq!(
        finding,
        "an open that found 0 rows behind a destroy said new: false"
    );
}
