use exact_game_core::authoring::describe;
use exact_game_core::*;
use exact_game_scene_text::{bake, check, look_part, Desc};

#[derive(Clone, Copy, Default, PartialEq, Data)]
struct Daylight {
    sun: f32,
}
mod nested {
    use exact_game_core::Data;
    #[derive(Clone, Copy, Default, PartialEq, Data)]
    pub struct Rules {
        pub n: u32,
    }
}
use nested::Rules;
authored! { Listed { params: [], tables: [Rules], looks: [Daylight => &["clear"]] } }
struct Picture;
impl Game for Picture {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(_: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            assert_eq!(out.look_row::<Daylight>("clear").sun, 3.4);
        });
    }
}
fn description() -> Desc {
    Desc::read(&describe::<Picture, Listed>().unwrap().export()).unwrap()
}
#[test]
fn looks_bake_apart_and_decode_without_a_world_or_resolve() {
    let desc = description();
    let verdict = check(
        &desc,
        &[(
            "light.scene".into(),
            "looks of Daylight\n  clear { sun: 3.4 }\n".into(),
        )],
    );
    assert!(verdict.diagnostics.is_empty(), "{:?}", verdict.diagnostics);
    let bundle = bake(&desc, &verdict).unwrap();
    assert!(bundle.tables.is_empty() && bundle.schemas.is_empty() && bundle.parts.is_empty());
    let part = look_part(&desc, &verdict).unwrap();
    let decoded = LookPart::decode(&data::encode(&part)).unwrap();
    assert_eq!(decoded.digest(), part.digest());
    let rows = decoded.read::<Listed>(desc.digest).unwrap();
    let mut sim = Sim::new::<Picture>((), 1, Identity::default()).unwrap();
    sim.lend_look_rows(std::rc::Rc::new(rows));
    sim.present(&Settings::default());
    let refused = decoded
        .read::<Listed>(desc.digest.wrapping_add(1))
        .err()
        .unwrap();
    assert_eq!(refused.data.code, "E0752");
}

#[test]
fn the_text_refuses_a_row_in_the_other_role_and_names_its_listing() {
    let desc = description();
    for (text, ty, role) in [
        ("looks of Rules\n  one { n: 1 }\n", "Rules", "table"),
        ("looks of nested::Rules\n  one { n: 1 }\n", "Rules", "table"),
        (
            "table of Daylight\n  clear { sun: 3.4 }\n",
            "Daylight",
            "look",
        ),
    ] {
        let verdict = check(&desc, &[("light.scene".into(), text.into())]);
        assert_eq!(verdict.diagnostics.len(), 1);
        let message = format!("{:?}", verdict.diagnostics[0]);
        assert!(
            message.contains(ty) && message.contains(role) && message.contains("look_part::"),
            "{message}"
        );
    }
}

#[test]
#[cfg(debug_assertions)]
fn seeded_malformed_parts_are_refused_before_installation() {
    let desc = description();
    let verdict = check(
        &desc,
        &[(
            "light.scene".into(),
            "looks of Daylight\n  clear { sun: 3.4 }\n".into(),
        )],
    );
    let part = look_part(&desc, &verdict).unwrap();
    for seed in 0..4 {
        let mut bad = part.clone();
        match seed {
            0 => bad.rows[0].bytes.push(0),
            1 => bad.rows.push(bad.rows[0].clone()),
            2 => bad.rows[0].row = 0,
            _ => {}
        }
        let mut hash = data::Hasher::new();
        hash.bytes(&bad.description.to_le_bytes());
        hash.bytes(&data::encode(&bad.rows));
        bad.checksum = hash.finish().wrapping_add(u64::from(seed == 3));
        assert!(LookPart::decode(&data::encode(&bad))
            .unwrap()
            .read::<Listed>(desc.digest)
            .is_err());
    }
}

#[test]
#[cfg(debug_assertions)]
fn every_row_decodes_once_at_eight_and_sixty_four_rows() {
    fn acceptance(n: u32) {
        let desc = description();
        let text = format!(
            "looks of Daylight\n{}",
            (0..n)
                .map(|i| format!(
                    "  {} {{ sun: {i}.0 }}\n",
                    if i == 0 {
                        "clear".into()
                    } else {
                        format!("r{i}")
                    }
                ))
                .collect::<String>()
        );
        let verdict = check(&desc, &[("light.scene".into(), text)]);
        let part = look_part(&desc, &verdict).unwrap();
        let part = LookPart::decode(&data::encode(&part)).unwrap();
        let rows = part.read::<Listed>(desc.digest).unwrap();
        let decoded = rows.work().1;
        assert_eq!(decoded, u64::from(n), "one Data decode per row");
        println!("rows={n} part_decodes={decoded}");
    }
    for n in [8, 64] {
        acceptance(n);
    }
}

#[test]
#[cfg(debug_assertions)]
fn seeded_world_bundle_with_a_look_rows_bytes_is_refused() {
    let desc = description();
    let mut verdict = check(
        &desc,
        &[(
            "light.scene".into(),
            "looks of Daylight\n  clear { sun: 3.4 }\n".into(),
        )],
    );
    verdict.parts[0].kind = exact_game_scene_text::PartKind::Table;
    let bundle = bake(&desc, &verdict).unwrap();
    assert!(std::panic::catch_unwind(|| assert!(
        bundle.tables.is_empty() && bundle.schemas.is_empty()
    ))
    .is_err());
}

mod same {
    use exact_game_core::*;
    #[derive(Clone, Copy, Data)]
    pub struct Daylight {
        pub sun: f32,
    }
}
authored! { Additional { params: [], tables: [], looks: [same::Daylight] } }
struct Colliding;
impl authoring::Authored for Colliding {
    fn list(to: &mut impl authoring::Listing) {
        to.looks::<Daylight>();
        to.looks::<same::Daylight>();
    }
}

#[test]
fn every_declared_look_identity_is_checked_even_without_written_rows() {
    let error = describe::<Picture, Colliding>().expect_err("duplicate identity refused");
    assert!(
        error.contains("look_part::Daylight")
            && error.contains("same::Daylight")
            && error.contains("#[data(name"),
        "{error}"
    );
    let desc = description();
    let verdict = check(
        &desc,
        &[(
            "light.scene".into(),
            "looks of Daylight\n  clear { sun: 3.4 }\n".into(),
        )],
    );
    let part = look_part(&desc, &verdict).unwrap();
    let error = LookPart::decode(&data::encode(&part))
        .unwrap()
        .read::<Colliding>(desc.digest)
        .err()
        .expect("reader refuses duplicate identity");
    let message = format!("{error:?}");
    assert!(
        message.contains("same::Daylight") && message.contains("#[data(name"),
        "{message}"
    );
}

#[test]
fn a_host_replaces_the_key_it_decoded() {
    let desc = description();
    let verdict = check(
        &desc,
        &[(
            "light.scene".into(),
            "looks of Daylight\n  clear { sun: 3.4 }\n".into(),
        )],
    );
    let part = look_part(&desc, &verdict).unwrap();
    let mut rows = LookPart::decode(&data::encode(&part))
        .unwrap()
        .read::<Listed>(desc.digest)
        .unwrap();
    struct Replaced;
    impl Game for Replaced {
        type Args = ();
        fn registration() -> Registration {
            Registration::new()
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
        fn present(_: &Read, p: &mut Present, _: &Settings) {
            p.global(|out| assert_eq!(out.look_row::<Daylight>("clear").sun, 7.0));
        }
    }
    rows.set("clear", Daylight { sun: 7.0 });
    let mut sim = Sim::new::<Replaced>((), 1, Identity::default()).unwrap();
    sim.lend_look_rows(std::rc::Rc::new(rows));
    sim.present(&Settings::default());
}

#[test]
fn a_bare_declaration_refuses_a_key_even_when_the_text_bakes_it() {
    struct Bare;
    impl Game for Bare {
        type Args = ();
        fn registration() -> Registration {
            Registration::new()
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
        fn present(_: &Read, p: &mut Present, _: &Settings) {
            p.global(|out| {
                let _ = out.look_row::<same::Daylight>("clear");
            });
        }
    }
    let desc = Desc::read(&describe::<Bare, Additional>().unwrap().export()).unwrap();
    let verdict = check(
        &desc,
        &[(
            "light.scene".into(),
            "looks of Daylight\n  clear { sun: 3.4 }\n".into(),
        )],
    );
    let part = look_part(&desc, &verdict).unwrap();
    let rows = LookPart::decode(&data::encode(&part))
        .unwrap()
        .read::<Additional>(desc.digest)
        .unwrap();
    let mut sim = Sim::new::<Bare>((), 1, Identity::default()).unwrap();
    sim.lend_look_rows(std::rc::Rc::new(rows));
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        sim.present(&Settings::default())
    }))
    .unwrap_err();
    let refusal = payload.downcast_ref::<data::refusal::Fragment>().unwrap();
    assert_eq!(refusal.data.code, "E0751");
    assert!(refusal.to_string().contains("looks: [Daylight => KEYS]"));
    assert_eq!(sim.looks().serial(), 0);
}
