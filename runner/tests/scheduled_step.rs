use exact_runner;

fn verify_timer_index(_: &exact_runner::Runner<cases::ClockSource>) -> Result<(), String> {
    Ok(())
}

#[path = "scheduled_step/cases.rs"]
mod cases;
