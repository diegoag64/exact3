//! A drawn family over subtraction, remainder and the ordered comparisons. One program
//! for every ordered pair of number operands from a pool that holds the special values,
//! with drawn finite cells and a drawn pair of strings. Each program applies the five to
//! its pair alone, nested with the other six binary operators, in a conditional, in
//! derives and in an action's writes, and shows every result in one text binding. One
//! write is the slot that guards a style binding: the proof of a style's alternatives
//! admits no ordered comparison in the guard itself (`style-binding.computed`).
use contract_difftest::{rng::Rng, script::Event};

/// Number operands: two finite cells, the zeros, NaN and the infinities. No cell may
/// hold the last three, so an expression makes them.
const NUMBERS: [(&str, &str); 7] = [
    ("a", "a"),
    ("b", "b"),
    ("zero", "z"),
    ("negative-zero", "(-z)"),
    ("nan", "(z / z)"),
    ("infinity", "(one / z)"),
    ("negative-infinity", "(-one / z)"),
];

/// Strings whose order by UTF-16 code units is not their order by code point: the
/// pair of surrogates sorts before U+FF5E.
const STRINGS: [&str; 6] = ["", "a", "ab", "B", "😀", "～"];

const FINITE: [&str; 10] = [
    "3",
    "-3",
    "2.5",
    "-0.75",
    "7",
    "1e21",
    "0.1",
    "9007199254740993",
    "5e-324",
    "-12.5",
];

const DIVISORS: [&str; 5] = ["2", "-4", "0.5", "3", "-1.5"];

/// The expressions of one program over its pair, by what they exercise.
const FORMS: [(&str, &str); 7] = [
    ("sub", "${X - Y} ${one / (X - Y)} ${Y - X}"),
    ("rem", "${X % Y} ${one / (X % Y)} ${Y % X}"),
    ("order", "${X < Y} ${X <= Y} ${X >= Y} ${Y < X} ${Y <= X} ${Y >= X}"),
    ("strings", "${s < t} ${s <= t} ${s >= t} ${t < s} ${t <= s} ${t >= s}"),
    (
        "nested",
        "${(X - Y) + c} ${(X - Y) * c} ${(X % Y) / c} ${X - Y > c} ${X % Y == Y % X} ${(X < Y) != (Y >= X)} ${(X <= Y) == (X > Y)} ${c * a - a / c + a % c}",
    ),
    (
        "branch",
        "${X < Y ? \"less\" : X >= Y ? \"not less\" : \"unordered\"} ${X - Y <= X % Y ? X - Y : X % Y}",
    ),
    ("derived", "${spread} ${wraps} ${ordered} ${least} ${floor} ${out}"),
];

/// The number of expressions over the five opcodes that one program evaluates at boot:
/// the uses of `-`, `%`, `<`, `<=` and `>=` in its forms and its five derives.
pub const USES: usize = 41;

fn program(x: &str, y: &str, cells: [&str; 3], strings: [&str; 2], derives: &str) -> String {
    let [a, b, c] = cells;
    let [s, t] = strings;
    let text = FORMS
        .iter()
        .map(|(_, form)| form.replace('X', x).replace('Y', y))
        .collect::<Vec<_>>()
        .join("|");
    format!(
        "component App\n  state z = 0\n  state one = 1\n  state a = {a}\n  state b = {b}\n  state c = {c}\n  state s = \"{s}\"\n  state t = \"{t}\"\n  state out = \"start\"\n  state tilt = false\n{derives}  action step(value: string)\n    let next = value == \"spill\" ? a % z : a - c\n    let rest = (b - next) % c\n    a = next\n    b = rest\n    out = next <= rest ? \"at most\" : \"above\"\n    tilt = next - rest < c\n  view\n    view width=8000\n      text `{text}` font-style=(tilt ? \"italic\" : \"normal\") input=step testId=\"r\"\n"
    )
}

const DERIVES: &str = "  derive spread = a - b\n  derive wraps = a % c\n  derive ordered = a < b\n  derive least = s <= t ? s : t\n  derive floor = a >= b ? b : a\n";

/// Every program of the family, by its stable name, with its source and events: two
/// committed turns around one whose remainder by zero no slot may hold.
pub fn cases() -> Vec<(String, String, Vec<Event>)> {
    let uses = |text: &&str| -> usize {
        [" - ", " % ", " < ", " <= ", " >= "]
            .iter()
            .map(|operator| text.matches(operator).count())
            .sum()
    };
    let forms = FORMS.iter().map(|(_, form)| form);
    assert_eq!(
        forms.chain([&DERIVES]).map(uses).sum::<usize>(),
        USES,
        "state the family's size"
    );
    let turns = || {
        ["go", "spill", "go"]
            .map(|word| Event::Type("r".into(), word.into()))
            .to_vec()
    };
    let mut out = Vec::new();
    for (i, (left, x)) in NUMBERS.iter().enumerate() {
        for (j, (right, y)) in NUMBERS.iter().enumerate() {
            let at = i * NUMBERS.len() + j;
            let mut rng = Rng::new(at as u64);
            let cells = [*rng.pick(&FINITE), *rng.pick(&FINITE), *rng.pick(&DIVISORS)];
            // The first thirty-six programs hold every ordered pair of the strings.
            let strings = [STRINGS[at % 6], STRINGS[at / 6 % 6]];
            out.push((
                format!("{left} with {right}"),
                program(x, y, cells, strings, DERIVES),
                turns(),
            ));
        }
    }
    // A derive may not hold what the five make of finite cells: both refuse the boot.
    for (name, cells, derive) in [
        (
            "a difference past the largest number",
            ["1e308", "-1e308", "2"],
            "a - b",
        ),
        ("a remainder by zero", ["3", "2", "2"], "a % z"),
    ] {
        let derives = DERIVES.replace("a - b\n", &format!("{derive}\n"));
        out.push((
            format!("a derive holding {name}"),
            program("a", "b", cells, ["a", "b"], &derives),
            turns(),
        ));
    }
    out
}
