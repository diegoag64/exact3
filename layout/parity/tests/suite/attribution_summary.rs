//! The quantities printed in both accounts of the generated turns.
use super::super::{attribution, Case};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Summary {
    classes: BTreeMap<String, usize>,
    reasons: BTreeMap<String, usize>,
    recording_differs: usize,
    sizes: [usize; 5],
    first_counts: usize,
    worlds: BTreeSet<String>,
    large_worlds: BTreeSet<String>,
    all_small: usize,
    small_then_large: usize,
    unresolved_large: usize,
    modelled: usize,
    sensitive: usize,
    text: usize,
    flex_text: usize,
    text_with_flex: usize,
    column_scrollers: usize,
    other_column_boxes: usize,
}

impl Summary {
    pub(super) fn read() -> Self {
        let mut summary = Self::default();
        let rows = std::fs::read_to_string(attribution::path()).unwrap();
        for row in rows.lines().filter(|l| !l.starts_with('#')) {
            let fields: Vec<_> = row.split('\t').collect();
            let [id, _, class, _, first, solver, recording, _, reason, _, advances] = fields[..]
            else {
                panic!("malformed attribution: {row}");
            };
            *summary.classes.entry(class.into()).or_default() += 1;
            summary.recording_differs += usize::from(recording != "-");
            if class == "unattributable" {
                *summary.reasons.entry(reason.into()).or_default() += 1;
            }
            if class != "departs" && !(class == "unattributable" && solver == "-") {
                continue;
            }
            let (head, got) = first.rsplit_once(" got ").unwrap();
            let (head, expected) = head.rsplit_once(" expected ").unwrap();
            let field = head.split_once(" #").unwrap().1;
            let first_size = (expected.parse::<f64>().unwrap() - got.parse::<f64>().unwrap()).abs();
            let mut largest: f64 = 0.;
            let mut later_large = false;
            let mut count_differs = false;
            for entry in recording.split("; ").filter(|v| *v != "-") {
                let (key, values) = entry.split_once(" browser ").unwrap();
                if key.ends_with(" fragments") || key.ends_with(" count") {
                    count_differs = true;
                    continue;
                }
                let (browser, published) = values.split_once(" recording ").unwrap();
                let delta =
                    (browser.parse::<f64>().unwrap() - published.parse::<f64>().unwrap()).abs();
                largest = largest.max(delta);
                later_large |= key.strip_prefix('#') != Some(field) && delta >= 16.;
            }
            if class == "unattributable" && solver == "-" && later_large {
                summary.unresolved_large += 1;
            }
            if class != "departs" {
                continue;
            }
            let world = id.rsplit_once('/').unwrap().0;
            summary.worlds.insert(world.to_owned());
            if field.ends_with(" fragments") || field.ends_with(" count") {
                summary.first_counts += 1;
            } else {
                if first_size >= 1. {
                    summary.large_worlds.insert(world.to_owned());
                }
                let small = first_size <= 1. / 64.;
                let bucket = [small, first_size < 1., first_size < 4., first_size < 16.]
                    .iter()
                    .position(|&yes| yes)
                    .unwrap_or(4);
                summary.sizes[bucket] += 1;
                summary.all_small += usize::from(small && !count_differs && largest <= 1. / 64.);
                summary.small_then_large += usize::from(small && later_large);
            }
            if advances != "-" {
                summary.modelled += 1;
                let (_, control) = advances.split_once("; 1em ").unwrap();
                summary.sensitive += usize::from(control.split_whitespace().next() != Some(class));
            }
        }
        summary
    }

    pub(super) fn count_first_node(&mut self, case: &Case, difference: &str) {
        let field = difference.split_once(" #").unwrap().1;
        let node_id = field.split_once(' ').unwrap().0.parse::<u32>().unwrap();
        let node = case.nodes.iter().find(|n| n.id == node_id).unwrap();
        let property = |name| {
            node.css
                .split(';')
                .filter_map(|d| d.split_once(':'))
                .find_map(|(key, value)| (key == name).then_some(value))
        };
        let display = property("display").unwrap_or("block");
        if node.kind == "Text" {
            self.text += 1;
            self.flex_text += usize::from(display == "flex");
            self.text_with_flex += usize::from(
                display == "flex" || node.css.split(';').any(|d| d.starts_with("flex-")),
            );
        }
        if display == "block"
            && node.kind != "View"
            && node.kind != "Text"
            && (property("column-count").is_some_and(|v| v != "0" && v != "auto")
                || property("column-width").is_some_and(|v| v != "auto"))
        {
            if node.kind == "ScrollView" {
                self.column_scrollers += 1;
            } else {
                self.other_column_boxes += 1;
            }
        }
    }

    fn class_table(&self) -> String {
        use std::fmt::Write;
        let mut table = String::from("| First differing turn | Rows |\n|---|---:|\n");
        for (class, count) in &self.classes {
            writeln!(table, "| `{class}` | {count} |").unwrap();
        }
        writeln!(
            table,
            "\nOf {} generated rows, {} contain a measured disagreement with the recording.",
            self.classes.values().sum::<usize>(),
            self.recording_differs
        )
        .unwrap();
        table.push_str("\n| Why the first field is unattributable | Rows |\n|---|---:|\n");
        for (reason, count) in &self.reasons {
            writeln!(table, "| {reason} | {count} |").unwrap();
        }
        table
    }

    fn paragraphs(&self) -> [String; 3] {
        let [a, b, c, d, e] = self.sizes;
        let count = |key: &str| self.classes.get(key).copied().unwrap_or(0);
        [
            format!("The browser attribution has {} departure rows, {} solver rows, {} neither and {} unattributable. Each world contributes one row per generator mode that departs. The {} departing worlds include {} with a first difference of at least 1 px.", count("departs"), count("solver"), count("neither"), count("unattributable"), self.worlds.len(), self.large_worlds.len()),
            format!("The first difference is at most 1/64 px in {a} departure rows, over 1/64 and under 1 px in {b}, 1 to under 4 px in {c}, 4 to under 16 px in {d}, and at least 16 px in {e}. In {} departure rows the first difference is a rectangle count. In {} rows every measured disagreement is at most 1/64 px. In {} a first difference that small accompanies another measured disagreement of at least 16 px. In {} unattributable rows the solver agrees throughout and another measured field differs from the recording by at least 16 px.", self.first_counts, self.all_small, self.small_then_large, self.unresolved_large),
            format!("Of the departure rows, {} use modelled advances for visible text and {} change class when the advance changes from 0.6em to 1em. The recording engine makes columns only for views and text and lays out text as a leaf regardless of its flex properties. The first differing node is text in {} departure rows ({} with flex properties, including {} with `display:flex`), a block scroll view declaring columns in {}, and another block excluded from columns in {}.", self.modelled, self.sensitive, self.text, self.text_with_flex, self.flex_text, self.column_scrollers, self.other_column_boxes),
        ]
    }

    pub(super) fn check_accounts(&self) {
        let paragraphs = self.paragraphs();
        let root = attribution::path().parent().unwrap().to_owned();
        let mut missing = Vec::new();
        for path in [
            root.join("AWAITED.md"),
            root.join("../../llp/1186-css-layoutng-and-unified-text-engine.rfc.md"),
        ] {
            let text = std::fs::read_to_string(&path).unwrap();
            let table = self.class_table();
            let mut expected: Vec<&str> = paragraphs.iter().map(String::as_str).collect();
            if path.ends_with("AWAITED.md") {
                expected[0] = paragraphs[0].split_once(". ").unwrap().1;
                expected.push(table.trim_end());
            }
            for p in expected {
                if text.matches(p).count() != 1 {
                    missing.push(format!(
                        "{}: {p}",
                        path.file_name().unwrap().to_string_lossy()
                    ));
                }
            }
        }
        assert!(missing.is_empty(), "{}", missing.join("\n"));
    }
}
