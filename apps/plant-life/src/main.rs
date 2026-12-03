//! Plant Life on exact3: Direct Metal 3D garden + live native Exact Contract UI.

mod session;

#[cfg(target_os = "macos")]
mod macos_overlay;

const EMBEDDED_CONTRACT: &str = include_str!("../app.contract");

fn load_contract_source() -> String {
    if let Some(beside) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("app.contract")))
    {
        if let Ok(text) = std::fs::read_to_string(beside) {
            return text;
        }
    }
    EMBEDDED_CONTRACT.to_string()
}

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    let source = load_contract_source();
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 3 && args[1] == "--audit-hud-png" {
        match macos_overlay::render_hud_audit_pngs(&source, std::path::Path::new(&args[2])) {
            Ok(()) => return std::process::ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("audit failed: {err}");
                return std::process::ExitCode::FAILURE;
            }
        }
    }
    let overlay = match macos_overlay::AppKitContractOverlay::new(&source) {
        Ok(o) => o,
        Err(err) => {
            eprintln!("failed to boot Plant Life Contract UI: {err}");
            return std::process::ExitCode::FAILURE;
        }
    };
    match exact_game_plant_life::contract_hud::contract_window() {
        Ok(options) => exact_game_native::metal::run_with_overlay(options, Box::new(overlay)),
        Err(refused) => {
            eprintln!("{refused}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn main() -> std::process::ExitCode {
    eprintln!("plant-life-contract currently targets macOS Direct Metal + AppKit");
    std::process::ExitCode::FAILURE
}
