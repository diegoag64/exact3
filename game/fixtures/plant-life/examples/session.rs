//! The played session as JSON, one step a line, for the page's browser check: a
//! tap or a hold of an action, a command in the page's encoding, or ticks to wait.
#![forbid(unsafe_code)]

use exact_game_plant_life::play::{session, Play};
use exact_game_plant_life::Command;

fn command(c: Command) -> String {
    match c {
        Command::Buy(kind) => format!("{{\"name\":\"Buy\",\"0\":{kind}}}"),
        Command::Away(ticks) => format!("{{\"name\":\"Away\",\"0\":\"{ticks}\"}}"),
        Command::Deliver => "{\"name\":\"Deliver\"}".into(),
        Command::HarvestAll => "{\"name\":\"HarvestAll\"}".into(),
        Command::SellAll => "{\"name\":\"SellAll\"}".into(),
        Command::Expand => "{\"name\":\"Expand\"}".into(),
        other => panic!("the session sends {other:?}, which the page check does not drive"),
    }
}

fn main() {
    let steps: Vec<String> = session()
        .into_iter()
        .map(|step| match step {
            Play::Tap(action) => format!("{{\"tap\":\"{action}\"}}"),
            Play::Hold(action, ticks) => format!("{{\"hold\":\"{action}\",\"ticks\":{ticks}}}"),
            Play::Send(c) => format!("{{\"send\":{}}}", command(c)),
            Play::Wait(ticks) => format!("{{\"wait\":{ticks}}}"),
        })
        .collect();
    println!("[{}]", steps.join(",\n"));
}
