use super::*;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReturnCase {
    Post,
    Refuse,
    Assign,
    DropCapture,
    ExtraLookup,
}

pub(super) fn unmarked_return(
    device: &mut Simulator,
    product: &Product,
    development: bool,
    failures: &mut Vec<String>,
) {
    use ReturnCase::*;
    for (case, size) in [
        (Post, 1),
        (Post, 8),
        (Refuse, 1),
        (Assign, 1),
        (DropCapture, 1),
        (ExtraLookup, 8),
    ] {
        let expected = match case {
            DropCapture => Some("Return cause disclosed:"),
            ExtraLookup => Some("Return capture work:"),
            _ => None,
        };
        if !development && expected.is_some() {
            continue;
        }
        let result = return_case(device, product, development, case, size);
        match (expected, result) {
            (None, Ok(())) => {}
            (Some(reason), Err(error)) if error.to_string().starts_with(reason) => {
                eprintln!("unmarked Return {case:?} seed: {error}");
            }
            (_, other) => failures.push(format!(
                "development={development}, unmarked Return {case:?}: {other:?}"
            )),
        }
    }
}

fn return_case(
    device: &mut Simulator,
    product: &Product,
    development: bool,
    case: ReturnCase,
    size: usize,
) -> Result<()> {
    const MARKED: &str = "marked-return";
    let final_text = "marked-return-changed".repeat(size);
    let start = Instant::now();
    let mut steps = vec![
        json!({"focus":"Edit"}),
        json!({"compose-undelivered":MARKED, "deliver-marked":"yes"}),
        json!({"compose-undelivered":final_text}),
        json!({"unmark":"yes", "reconcile-selection":"yes"}),
        json!({"press":"Reveal"}),
    ];
    let mut submit = json!({"keyboard-return":"Edit", "field-turns":"yes"});
    match case {
        ReturnCase::Post => {}
        ReturnCase::Refuse => {
            submit["fill"] = json!("16");
            submit["allow-refusal"] = json!("QueueFull");
            submit["inspect-unposted-capture"] = json!(final_text);
        }
        ReturnCase::Assign => {
            steps.push(json!({"press":"Assign"}));
            submit["inspect-unposted-capture"] = json!(final_text);
        }
        ReturnCase::DropCapture => submit["unposted-capture-seed"] = json!("drop"),
        ReturnCase::ExtraLookup => submit["unposted-capture-seed"] = json!("repeat"),
    }
    steps.push(submit);
    let record = walk_capturing(device, product, "/", &steps, "", |_| false)?;
    let states = record["walk"].as_array().unwrap();
    let before = &states[states.len() - 2];
    let after = states.last().unwrap();
    let settled = match case {
        ReturnCase::Refuse => {
            before["unpostedCapture"] == true
                && before["returnRefusal"]
                    .as_str()
                    .is_some_and(|r| r.contains("QueueFull"))
                && shown_label(after, &format!("Model: {MARKED} (1)"))
                && shown_label(after, "Returns: 0")
        }
        ReturnCase::Assign => {
            before["unpostedCapture"] == false
                && before["edit"]["text"] == "Assigned"
                && shown_label(after, "Model: Assigned (1)")
                && shown_label(after, "Returns: 1")
        }
        _ => {
            shown_label(after, &format!("Model: {final_text} (2)"))
                && shown_label(after, "Returns: 1")
        }
    };
    if states[2]["edit"]["secure"] != true
        || states[2]["edit"]["marked"] != true
        || !shown_label(&states[2], &format!("Model: {MARKED} (1)"))
        || states[3]["edit"]["text"] != final_text
        || states[3]["edit"]["marked"] != true
        || states[4]["edit"]["marked"] != false
        || states[4]["edit"]["text"] != final_text
        || states[4]["compositionStillHeld"] != false
        || states[5]["edit"]["secure"] != false
        || states[5]["edit"]["text"] != final_text
        || !shown_label(&states[5], &format!("Model: {MARKED} (1)"))
        || !settled
    {
        return Err(
            format!("Return did not settle the changed buffer as expected: {record}").into(),
        );
    }
    let edits = if matches!(case, ReturnCase::Refuse | ReturnCase::Assign) {
        1
    } else {
        2
    };
    if development {
        let turns = accepted_text_turns(after, edits)?;
        if let [_, completion] = turns.as_slice() {
            check_capture(completion, &final_text, false, "Return")?;
            let checks = &states[4]["work"]["unposted-capture-check"];
            let lookups = &after["work"]["unposted-capture-lookup"];
            if checks != 1 || lookups != 1 {
                return Err(
                    format!("Return capture work: {checks} checks, {lookups} lookups").into(),
                );
            }
            eprintln!(
                "Return capture work for {} bytes: {checks} check, {lookups} lookup",
                final_text.len()
            );
        }
    }
    eprintln!(
        "development={development}, unmarked Return {case:?}, {} bytes: {edits} text edits, {:.2}s",
        final_text.len(),
        start.elapsed().as_secs_f64()
    );
    Ok(())
}

pub(super) fn readonly_composition(
    device: &mut Simulator,
    product: &Product,
    development: bool,
    size: usize,
    drop_capture: bool,
) -> Result<()> {
    const ORDINARY: &str = "draft";
    let sample = "-typed-while-locked".repeat(size);
    let extended = format!("{ORDINARY}{sample}");
    let completed = format!("{extended}!");
    let start = Instant::now();
    let mut steps = [
        json!({"focus":"Edit"}),
        json!({"press":"Reveal"}),
        json!({"compose-undelivered":ORDINARY, "deliver-marked":"yes"}),
        json!({"press":"Lock"}),
        json!({"compose-undelivered":extended, "deliver-marked":"yes", "continue-readonly":"yes"}),
        json!({"press":"Unlock"}),
        json!({"compose-undelivered":completed}),
        json!({"commit-marked":"yes", "field-turns":"yes"}),
    ];
    if drop_capture {
        steps[7]["drop-composition-capture"] = json!("yes");
    }
    let record = walk_capturing(device, product, "/", &steps, "", |_| false)?;
    let states = record["walk"].as_array().unwrap();
    let after = states.last().unwrap();
    if states[3]["edit"]["secure"] != false
        || states[3]["edit"]["marked"] != true
        || states[5]["edit"]["secure"] != true
        || states[5]["edit"]["marked"] != true
        || states[5]["edit"]["text"] != extended
        || !shown_label(&states[5], "Model: draft (1)")
        || states[6]["edit"]["secure"] != false
        || states[6]["edit"]["marked"] != true
        || states[6]["editGeneration"] != states[3]["editGeneration"]
        || after["edit"]["marked"] != false
        || !shown_label(after, &format!("Model: {completed} (2)"))
    {
        return Err(format!(
            "the readonly extension must stay in the editor until completion: {record}"
        )
        .into());
    }
    if development {
        let turns = accepted_text_turns(after, 2)?;
        check_capture(turns[1], &sample, false, "Readonly completion")?;
        let reads = &states[5]["work"]["field-edit-read"];
        let blocked = &states[5]["work"]["input-turn"];
        let posted = &after["work"]["input-turn"];
        if reads != 1 || !blocked.is_null() || posted != 1 {
            return Err(format!("readonly edit work: {reads} reads, {blocked} blocked-step turns, {posted} completion turns").into());
        }
        eprintln!("readonly capture work: {reads} edit read, 0 turns while readonly, {posted} turn on completion");
    }
    eprintln!("development={development}, readonly composition, {} extension bytes: two text edits, {:.2}s", sample.len(), start.elapsed().as_secs_f64());
    Ok(())
}

pub(super) fn same_turn_completion(
    device: &mut Simulator,
    product: &Product,
    development: bool,
    size: usize,
    restore_capture: bool,
) -> Result<()> {
    const MARKED: &str = "same-turn-private";
    const COMPLETED: &str = "same-turn-private-completed";
    let ordinary = "ordinary-after-commit".repeat(size);
    let start = Instant::now();
    let mut steps = [
        json!({"focus":"Edit"}),
        json!({"compose-undelivered":MARKED, "deliver-marked":"yes"}),
        json!({"press":"Reveal"}),
        json!({"compose-undelivered":COMPLETED}),
        json!({"commit-marked":"yes", "fresh-edit-after-completion":ordinary, "field-turns":"yes"}),
    ];
    if restore_capture {
        steps[4]["restore-completion-capture"] = json!("yes");
    }
    let record = walk_capturing(device, product, "/", &steps, "", |_| false)?;
    let states = record["walk"].as_array().unwrap();
    let after = states.last().unwrap();
    if states[2]["edit"]["secure"] != true
        || states[2]["edit"]["marked"] != true
        || !shown_label(&states[2], &format!("Model: {MARKED} (1)"))
        || states[4]["edit"]["secure"] != false
        || states[4]["edit"]["marked"] != true
        || states[4]["editGeneration"] != states[2]["editGeneration"]
        || states[4]["committedBuffer"] != COMPLETED
        || states[4]["reconciliationPending"] != true
        || after["edit"]["marked"] != false
        || after["edit"]["text"] != ordinary
        || !shown_label(after, &format!("Model: {ordinary} (3)"))
    {
        return Err(format!("the two notifications must settle in order: {record}").into());
    }
    if development {
        let turns = accepted_text_turns(after, 3)?;
        check_capture(turns[1], COMPLETED, false, "Same-turn completion")?;
        check_capture(turns[2], &ordinary, true, "Fresh ordinary edit")?;
        let reads = &after["work"]["field-edit-read"];
        let posted = &after["work"]["input-turn"];
        if reads != 2 || posted != 2 {
            return Err(format!("same-turn edit work: {reads} reads, {posted} turns").into());
        }
        eprintln!("same-turn capture work: {reads} edit reads, {posted} turns");
    }
    eprintln!("development={development}, same-turn completion, {} ordinary bytes: three text edits, {:.2}s", ordinary.len(), start.elapsed().as_secs_f64());
    Ok(())
}

fn accepted_text_turns(state: &Value, count: usize) -> Result<Vec<&Value>> {
    let turns: Vec<_> = state["fieldTurns"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|turn| is_text_turn(turn) && turn["verdict"] == "Accepted")
        .collect();
    if turns.len() != count {
        return Err(format!("expected {count} accepted text turns, got {}", turns.len()).into());
    }
    Ok(turns)
}

fn check_capture(turn: &Value, sample: &str, visible: bool, action: &str) -> Result<()> {
    for part in ["cause", "writes"] {
        if contains_text(&turn[part], sample) != visible {
            let finding = if visible { "masked" } else { "disclosed" };
            return Err(format!("{action} {part} {finding}: {}", turn[part]).into());
        }
    }
    Ok(())
}
