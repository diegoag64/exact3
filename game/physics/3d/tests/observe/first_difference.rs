//! The first change from each original continuation. Gathers and joint
//! visits are counted only in development.
pub(super) struct Difference {
    pub tick: usize,
    pub reason: &'static str,
    fields: &'static [(&'static str, &'static str, &'static str)],
}

pub(super) fn pinned(world: &str) -> Option<Difference> {
    let (tick, reason, fields): (_, _, &[_]) = match world {
        "generated-9" => (
            3,
            "the capsule end adds a point on the face",
            &[
                ("save", "f0d43ee99178de05", "89dc2ee962acf204"),
                ("points", "41", "42"),
                ("scalar_visits", "436", "440"),
                ("constraint_rows", "124", "127"),
            ],
        ),
        "generated-119" => (
            8,
            "the separating trajectory no longer repeats the contact gather",
            &[
                ("save", "ecbc8f5fd4a0ae2c", "5ca820dda6633940"),
                ("manifolds", "8", "4"),
                ("points", "23", "10"),
                ("scalar_visits", "112", "60"),
                ("changed_manifold_rows", "8", "0"),
                ("active_gathers", "10", "5"),
                ("joint_visits", "4", "2"),
                ("constraint_rows", "71", "32"),
            ],
        ),
        "generated-122" => (
            0,
            "a manifold carries the load inside the slop",
            &[
                ("save", "649d0eeb51500375", "3fa9fef236e29bfd"),
                ("events", "3f8d5f12e97374b0", "78b8794fce84a3ae"),
                ("support_manifolds", "0", "1"),
                ("support_points", "0", "1"),
                ("scalar_visits", "59", "80"),
                ("changed_manifold_rows", "2", "3"),
                ("active_gathers", "6", "3"),
                ("joint_visits", "6", "3"),
            ],
        ),
        "generated-147" => (
            2,
            "the separating trajectory reaches the next contact patch",
            &[
                ("save", "7f4301f42ffcfe51", "baf55500faad2a28"),
                ("manifolds", "9", "10"),
                ("points", "22", "26"),
                ("scalar_visits", "420", "444"),
                ("changed_manifold_rows", "4", "6"),
                ("constraint_rows", "69", "81"),
            ],
        ),
        "generated-408" if cfg!(debug_assertions) => (
            3,
            "the redirected path requires another gather",
            &[("active_gathers", "6", "12"), ("joint_visits", "1", "2")],
        ),
        "generated-408" => (
            4,
            "the capsule end meets the face",
            &[
                ("save", "7bc13e72bf2bec39", "9aefb9bec0a7ec5d"),
                ("points", "17", "18"),
                ("support_points", "1", "2"),
                ("scalar_visits", "212", "234"),
                ("constraint_rows", "52", "55"),
            ],
        ),
        _ => return None,
    };
    Some(Difference {
        tick,
        reason,
        fields,
    })
}

impl Difference {
    pub fn compare(&self, old: &[&str], actual: &[String]) -> Result<(), &'static str> {
        let i = self.tick * 2;
        if old.iter().zip(actual).position(|(a, b)| a != b) != Some(i) {
            return Err("first differing tick");
        }
        if self.apply(old[i]) != actual[i] {
            return Err("unexplained field");
        }
        Ok(())
    }

    fn apply(&self, original: &str) -> String {
        let mut line = original.to_owned();
        for &(field, before, after) in self.fields {
            if !cfg!(debug_assertions) && matches!(field, "active_gathers" | "joint_visits") {
                continue;
            }
            let (separator, end) = if matches!(field, "save" | "events") {
                ("=", " ")
            } else {
                (": ", ",")
            };
            let key = format!(" {field}{separator}");
            assert_eq!(line.matches(&key).count(), 1, "expected one {field}");
            let at = line.find(&key).unwrap() + key.len();
            assert!(
                line[at..].starts_with(&format!("{before}{end}")),
                "{field} differs in original"
            );
            line.replace_range(at..at + before.len(), after);
        }
        line
    }
}

#[test]
fn a_second_changed_counter_is_refused() {
    use super::*;
    let name = "generated-122";
    let old = std::fs::read_to_string(expected(&format!("saved-{name}"))).unwrap();
    let rows: Vec<_> = old.lines().collect();
    let save = unhex(&std::fs::read_to_string(saves().join(format!("{name}.save.hex"))).unwrap());
    let change = pinned(name).unwrap();
    let mut clean = Sim::load::<Observed>(&save).unwrap();
    let ordinary = observe(name, &mut clean, 1, |_, _| {}).0;
    assert_eq!(change.compare(&rows, &ordinary), Ok(()));
    let mut seeded = Sim::load::<Observed>(&save).unwrap();
    let (extra, accepted) = observe(name, &mut seeded, 1, |w, _| {
        w.resource_mut::<Limits>().max_iterations += 1;
        w.resource_mut::<PhysicsConfig>().velocity_iterations += 1;
    });
    assert_eq!(accepted, 1);
    let visits =
        |sim: &mut Sim| sim.edit(|w| w.capability::<Physics3D>().last_report().scalar_visits);
    let ordinary_visits = visits(&mut clean);
    let extra_visits = visits(&mut seeded);
    println!("saved step scalar visits: {ordinary_visits}, extra iteration: {extra_visits}");
    assert!(extra_visits > ordinary_visits);
    assert_eq!(change.compare(&rows, &extra), Err("unexplained field"));
}
