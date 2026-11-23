use super::*;

#[test]
#[ignore = "checks late pagination in four placements on both UIKit publications"]
fn the_placements_keep_the_same_uikit_list() -> Result<()> {
    let out = root().join(format!("target/paging-placements-{}", std::process::id()));
    fs::create_dir_all(&out).map_err(|error| error.to_string())?;
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|error| error.to_string())?;
    listener
        .set_nonblocking(true)
        .map_err(|error| error.to_string())?;
    let origin = format!(
        "http://{}",
        listener.local_addr().map_err(|error| error.to_string())?
    );
    let authored = include_str!("../../../../session/ios/tests/nested_paging/placements.contract");
    let anchor = "http://127.0.0.1:1";
    assert_eq!(authored.matches(anchor).count(), 1);
    let source = out.join("app.contract");
    fs::write(&source, authored.replace(anchor, &origin)).map_err(|error| error.to_string())?;
    fs::write(out.join("app.json"), include_str!("app.json")).map_err(|error| error.to_string())?;
    let observer = prepare_observer(&out)?;
    let mut device = Simulator::named(&format!("nested-paging-placements-{}", std::process::id()))?;
    let mut failures = Vec::new();
    for development in [true, false] {
        let options = Options {
            simulator: true,
            development,
            reference: false,
        };
        let product = build::build_app_from(options, "nested-paging-placements", &source)?;
        device.install(&product)?;
        for (scenario, cold, url) in [
            ("columns", "/records", "/records"),
            ("push", "/", "/records"),
            ("tab", "/", "/more"),
            ("resize", "/records", "/records"),
        ] {
            let walk = Walk {
                scenario,
                cold,
                url,
                development,
            };
            check_walk(
                &mut device,
                &product,
                &listener,
                &observer,
                &out,
                walk,
                &mut failures,
            );
        }
    }
    device.delete()?;
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n").into())
    }
}
