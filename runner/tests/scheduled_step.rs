use exact_runner as runner_crate;

fn verify_timer_index(_: &runner_crate::Runner<cases::ClockSource>) -> Result<(), String> {
    Ok(())
}

#[path = "scheduled_step/cases.rs"]
mod cases;
