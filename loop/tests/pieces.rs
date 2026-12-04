#[test]
fn the_public_table_transition_keeps_its_two_arguments() {
    let before = "[[piece]]\npath='leaf'\nceiling=10\ngrow=[[2,'added']]\n";
    let after = before.replace("[2,'added']", "[2,'added'],[1,'extended']");
    exact_loop::pieces::transition(before, &after).unwrap();
    assert!(exact_loop::pieces::transition(before, &after.replace("added", "edited")).is_err());
}
