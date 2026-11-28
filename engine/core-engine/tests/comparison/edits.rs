//! Edits that change a container's children: their presence, count, order or size,
//! through every admitted route, on containers the census admits. After each edit both
//! engines are compared, and the core's frames equal a cold build of the edited state.
use super::fit::run;
use super::generated::{Outcome, Tally};

const CONTAINERS: [&str; 10] = [
    "view width=200 gap=7",
    "view width=200 row-gap=5",
    "column width=200 gap=5",
    "row width=200 height=60",
    "row width=100 height=60",
    "column width=200 height=120",
    "column width=200 height=40",
    "view width=200",
    "row",
    "column align-items=\"center\"",
];

/// Each route: the container's children, written with the string `v` each edit sets
/// and the flag `f` each edit flips.
fn routes() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "conditional",
            "view width=60 height=20\nif v != \"1\"\n  view width=70 height=30\nview width=50 height=20\n",
        ),
        (
            "conditional-text",
            "view width=60 height=20\nif v != \"1\"\n  text \"shown\"\nview width=50 height=20\n",
        ),
        (
            "repeat-text",
            "for item in (v == \"1\" ? [] : v == \"2\" ? [\"a\", \"bb\", \"ccc\"] : [\"a\"]) key=item\n  text item\nview width=50 height=20\n",
        ),
        (
            "repeat",
            "for item in (v == \"1\" ? [\"a\"] : v == \"2\" ? [\"a\", \"b\", \"c\"] : [\"a\", \"b\"]) key=item\n  view width=60 height=20\n",
        ),
        (
            "keyed-move",
            "for item in (v == \"1\" ? [\"b\", \"a\"] : [\"a\", \"b\"]) key=item\n  text item\n",
        ),
        (
            "keyed-boxes",
            "view width=30 height=10\nfor item in (v == \"1\" ? [\"b\", \"a\"] : [\"a\", \"b\"]) key=item\n  view width=40 height=20\n",
        ),
        (
            "text-width",
            "text (v == \"1\" ? \"a much longer label\" : \"short\")\nview width=40 height=20\n",
        ),
        (
            "font-size",
            "text \"label\" font-size=(f ? 24 : 12)\nview width=40 height=20\n",
        ),
        (
            "direction",
            "view width=40 height=20\nview width=30 height=20 direction=(f ? \"rtl\" : \"ltr\")\n",
        ),
        (
            "display",
            "view width=40 height=20\nview width=30 height=20 display=(f ? \"none\" : \"block\")\n",
        ),
        (
            "text-display",
            "text \"label\" display=(f ? \"none\" : \"block\")\nview width=40 height=20\n",
        ),
        (
            "text-size",
            "text \"label\" width=(f ? 30 : \"auto\")\nview width=40 height=20\n",
        ),
    ]
}

/// A program whose label's edit `i` sets `v` to `i`; `initial` is the starting state.
fn source(container: &str, children: &str, initial: &str) -> String {
    let mut s = format!(
        "component App\n  state v = \"{initial}\"\n  state f = false\n  action go(value: string)\n    v = value\n    f = not f\n  view\n    column\n      {container}\n"
    );
    for line in children.lines() {
        s += &format!("        {line}\n");
    }
    s += "      text \"edit\" input=go testId=\"label\"\n";
    s
}

#[test]
fn edits_that_change_a_containers_children_match_the_current_engine_and_a_cold_build() {
    let mut cases = Vec::new();
    for container in CONTAINERS {
        for (route, children) in routes() {
            // Edits set v to "0", "1" and "2", then "3" returns to the starting form.
            cases.push((
                format!("{route}\t{container}"),
                source(container, children, "0"),
            ));
        }
    }
    let mut tally = Tally::default();
    let mut routes_admitted = std::collections::BTreeMap::<&str, usize>::new();
    for ((name, _), outcome) in cases.iter().zip(run(&cases, 4)) {
        if matches!(outcome, Outcome::Ran(_)) {
            *routes_admitted
                .entry(name.split('\t').next().unwrap())
                .or_default() += 1;
        }
        tally.note(name, outcome);
    }
    println!("admitted by route: {routes_admitted:?}");
    let mut failures = tally.check("edits", 36);
    // Each edited state, booted cold, is compared with the edited live core.
    for (name, src) in &cases {
        for state in ["1", "2", "3"] {
            if let Some(d) = super::super::live_against_cold(src, state) {
                failures.push(format!("edits\t{name}\tcold {state}\t{d}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
