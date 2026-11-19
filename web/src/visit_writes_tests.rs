use super::*;

#[test]
fn seeded_visit_graph_follows_arguments_branches_and_continuations() {
    let source = r#"
shape Reply
  value: string
source write(value: string) as shape Reply
  url "https://routes.example/write"
  method "POST"
  body json
component App
  state draft = ""
  state viaArgument = ""
  state viaBranch = ""
  state viaReply = ""
  state viaPaste = false
  state ordinary = ""
  mutation reply as shape Reply then finish
  action edit(value: string)
    draft = value
  action record(value: string)
    viaArgument = value
    if value.length > 0 and value != ""
      viaBranch = "filled"
    ordinary = "ordinary"
  action request
    send reply = write(draft)
  action finish
    viaReply = match reply { case some(answer) => answer.value, case none => "" }
  action pasted
    viaPaste = true
  view
    column
      input type="password" input=edit paste=pasted aria-label="Password"
      button press=record(draft)
        text "Record"
      button press=request
        text "Request"
"#;
    let read = |source| {
        let compiled = contract::compile(source).unwrap();
        let plan = Plan::new(&compiled);
        plan.slots
            .iter()
            .zip(excluded(&plan).unwrap())
            .filter(|(_, private)| *private)
            .map(|(slot, _)| plan.str(slot.name).to_owned())
            .collect::<Vec<_>>()
    };
    let expected = [
        "draft",
        "viaArgument",
        "viaBranch",
        "viaReply",
        "viaPaste",
        "reply",
    ];
    assert_eq!(read(source), expected);
    let seed = source.replace("send reply = write(draft)", "send reply = write(ordinary)");
    assert_ne!(seed, source);
    assert_eq!(
        read(&seed),
        ["draft", "viaArgument", "viaBranch", "viaPaste"]
    );
}
