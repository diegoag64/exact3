//! `tui-kanban [board.json]` — interactive full-screen Kanban board.

use exact_terminal::{Host, Mode};
use std::path::PathBuf;
use tui_kanban::Kanban;

const PLAN_BYTES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/terminal.plan"));

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let file: Option<PathBuf> = std::env::args().nth(1).map(PathBuf::from);
    let plan = exact_plan::Plan::decode_terminal(PLAN_BYTES)
        .map_err(|err| format!("decode tui-kanban terminal.plan: {err:?}"))?;
    #[cfg(unix)]
    let (cols, rows) = {
        let sz = exact_terminal::term::TerminalSize::query();
        (sz.cols, sz.rows)
    };
    #[cfg(not(unix))]
    let (cols, rows) = (100, 30);
    let mut host = Host::boot(
        plan,
        "/",
        Kanban::open(file),
        (),
        Mode::Fullscreen,
        cols,
        rows,
    )?;
    #[cfg(unix)]
    exact_terminal::term::run_interactive(&mut host)?;
    Ok(())
}
