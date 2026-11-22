use super::*;
use std::{env, fs};

#[test]
fn publish_a_cold_scalar_bounded_list() {
    let source = r#"routes nav
  home "/" render=build
  detail "/detail" render=request
  notfound
component App
  state draft = "a,b"
  state excess = "a,b,c"
  state tags: string[2] = ["initial"]
  action save
    tags = draft.split(",")
  action refuse
    tags = excess.split(",")
  view
    column
      text tags.join(",") testId="tags"
      button press=save testId="save"
        text "Save"
      button press=refuse testId="refuse"
        text "Refuse"
"#;

    let compiled = contract::compile(source).unwrap();
    let plan = Plan::new(&compiled);
    let runner = projection::boot(compiled.clone(), "/").unwrap();
    // The publisher currently defers only literal scalar slots. Drive its
    // scalar renderer directly to check the selection it makes when called.
    assert!(!crate::regions::eligible(&plan));
    let script = script(&plan, &runner, false, None).unwrap().unwrap();
    assert!(plan.facts.list_maximum.get());
    let Some(output) = env::var_os("EXACT_COLD_SCALAR_LIST") else {
        return;
    };
    let site = |test_id| {
        let key = runner.kernel().find_by_test_id(test_id)[0];
        runner
            .site_of(runner.kernel().node_by_key(key).unwrap().id)
            .unwrap()
            .0
             .0
    };
    fs::write(
        output,
        format!(
            "<main><p data-k=n{} data-testid=tags>initial</p><button data-k=n{} data-testid=save>Save</button><button data-k=n{} data-testid=refuse>Refuse</button><script>(()=>{{const r=document.currentScript.parentElement,regionState={{slots:[]}};{script}}})();</script></main>",
            site("tags"), site("save"), site("refuse")
        ),
    )
    .unwrap();
}
