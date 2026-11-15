//! Geometry follows the platform after the first layout. A text size change reaches a running
//! app as a trait change; hello resizes its session and the hand-built reference lays its label
//! out again, and the two labels must agree.
use super::{check, named, Check};
use exact_apple_tool::{
    build::Product,
    simulator::{Seen, Simulator},
};
use serde_json::Value;
use std::time::{Duration, Instant};

const START: &str = "large";
const LARGER: &str = "extra-extra-large";
const LARGER_TRAIT: &str = "UICTContentSizeCategoryXXL";

/// Launches at the default text size, changes it while the app runs, and returns the first
/// session's observation from the last `resized` event at the larger size.
fn resized(device: &mut Simulator, product: &Product) -> Check<Value> {
    device.content_size(START)?;
    let events = device.events()?;
    let launched = device.start(product, &[])?;
    let mut until = Instant::now() + Duration::from_secs(20);
    let mut latest: Option<Value> = None;
    let mut changed = false;
    let result = loop {
        let seen = match events.next(until, "resize at the larger text size") {
            Ok(seen) => seen,
            // Once a resize at the larger size has arrived, a quiet stream ends the wait.
            Err(_) if latest.is_some() => break Ok(()),
            Err(error) => break Err(String::from(error)),
        };
        let Seen::App(event, pid) = seen else {
            continue;
        };
        if pid != launched {
            break Err(format!(
                "PID {pid} logged {event}; this case launched PID {launched}"
            ));
        }
        if event["event"] == "handled" && !changed {
            if let Err(error) = device.content_size(LARGER) {
                break Err(String::from(error));
            }
            changed = true;
        } else if event["event"] == "resized" && event["contentSize"] == LARGER_TRAIT {
            latest = Some(event["sessions"][0].clone());
            until = Instant::now() + Duration::from_millis(1500);
        }
    };
    device.stop(launched)?;
    device.content_size(START)?;
    result?;
    latest.ok_or_else(|| "no resize at the larger text size was logged".into())
}

/// Hello's label at a larger text size is where the hand-built reference puts its label.
pub fn text_size(
    device: &mut Simulator,
    hello: &Product,
    reference: &Product,
    first: &Value,
    cases: &mut Vec<Value>,
) {
    let result = (|| {
        let session = resized(device, hello)?;
        let made = resized(device, reference)?;
        let label = &session["nodes"][0];
        eprintln!(
            "at {LARGER}: hello {} {} pt (scene {}), reference {} {} pt; first frame {}",
            label["frame"],
            label["fontSize"],
            label["sceneFrame"],
            made["nodes"][0]["frame"],
            made["nodes"][0]["fontSize"],
            first["sessions"][0]["nodes"][0]["frame"]
        );
        check(
            label["sceneFrame"] == label["frame"],
            &format!(
                "after the resize the label's frame {} differs from the scene's {}",
                label["frame"], label["sceneFrame"]
            ),
        )?;
        check(
            session["revision"].as_u64() > Some(1),
            "the resize applied no new revision",
        )?;
        check(
            label["frame"] != first["sessions"][0]["nodes"][0]["frame"],
            "the label kept its first frame at the larger text size",
        )?;
        check(
            label["frame"] == made["nodes"][0]["frame"]
                && label["fontSize"] == made["nodes"][0]["fontSize"],
            &format!(
                "at {LARGER} hello's label is {} at {} pt; the reference's is {} at {} pt",
                label["frame"],
                label["fontSize"],
                made["nodes"][0]["frame"],
                made["nodes"][0]["fontSize"]
            ),
        )
    })();
    named(
        "label_follows_a_text_size_change_as_the_reference_does",
        result,
        cases,
    );
}
