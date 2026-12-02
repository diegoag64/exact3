"""Run each acceptance case against one compiling mutation of the mount."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

mount = Path(__file__).resolve().parents[1]
ledger = "ledger::laws::generated_pictures_answer_once_in_every_order"
quiet = "scheduling::generated::a_quiet_turn_draws_exactly_when_a_skip_owes_a_picture"
review = "scheduling::review::"
confirmation = "scheduling::confirmation::"
cap = "windows::tests::the_holder_passes_at_most_one_second_to_its_wait"

# Replace one production decision per run. A compile error cannot refuse a seed.
seeds = [
    ("ledger.rs", "self.counts.skipped += 1;\n                p.successor.clone()",
     "self.counts.skipped += 1; Some(Presentation::Presented { at: 0 })", ledger),
    ("ledger.rs", "self.counts.not_reported += 1;", "self.counts.presented += 1;", ledger),
    ("lib.rs", "self.ledger.picture(id, update, !fits);",
     "self.ledger.picture(id, update, !fits); self.ledger.commit(id, |_| 0); "
     "self.presentation(id, Presentation::Presented { at: update.clock.began.0 });",
     review + "loss_settles_the_whole_batch_then_carries_only_unanswered_stamps"),
    ("lib.rs", "if owed {", "if false && owed {", quiet),
    ("lib.rs", "lost |= *generation == self.generation",
     "if *generation == self.generation { lost = true; break; }",
     review + "loss_settles_the_whole_batch_then_carries_only_unanswered_stamps"),
    ("ledger.rs", "self.pictures.iter().filter_map(|p| p.expires).min()", "self.pictures.front().and_then(|p| p.expires)",
     review + "the_first_expiry_can_belong_to_a_later_submission"),
    ("lifecycle.rs", "if self.active != active {", "if self.active != active && at.0 != 30 {",
     review + "stops_remain_in_order_with_an_open_absence"),
    ("ledger.rs", "oldest.pop_front()", "oldest.pop_back()",
     review + "ledger_pressure_preserves_the_next_key_release"),
    ("lib.rs", "if self.next != Next::Frame || self.ledger.full() {",
     "if self.next == Next::Rest { self.ledger.retire(); } "
     "if self.next != Next::Frame || self.ledger.full() {",
     review + "rest_preserves_a_time_revealed_by_later_presents"),
    ("lib.rs", "fn poll_by(&mut self) -> Option<u64> {",
     "fn poll_by(&mut self) -> Option<u64> { self.ledger.expiry()?;",
     review + "a_resting_upload_polls_a_late_backend_fault_without_a_picture"),
    ("lib.rs", "drop(binding);", "std::mem::forget(binding);",
     review + "an_upload_at_rest_releases_its_update_binding"),
    ("lifecycle.rs", "self.window_id != Some(id)", "self.window_id.is_none() && id.0 == 0",
     review + "a_late_end_and_size_cannot_touch_the_attached_window"),
    ("lifecycle.rs", "let terminal_owner = if self.notices.shared.ended()", "let terminal_owner = if false",
     review + "terminal_release_answers_the_holder_before_dropping_its_window"),
    ("lifecycle.rs", "self.save(wall)?;", "let _ = wall;",
     review + "loss_of_focus_saves_once_between_frames"),
    ("lib.rs", ".recover(self.device.take(), generation)", ".recover(self.device.take(), 1)",
     review + "generation_one_is_replaced_at_two_and_a_wrong_answer_is_reported_once"),
    ("lib.rs", "let restored = self.occupancy.entries - self.ledger.accepted.len();",
     "self.serial.submit(d, &frame); let restored = self.occupancy.entries - self.ledger.accepted.len();",
     review + "invalid_admitted_count_is_refused_before_submit"),
    ("lifecycle.rs", "if self.lost || loss {", "if loss {",
     confirmation + "a_lost_surface_is_closed_when_its_holder_is_answered"),
    ("lifecycle.rs", "self.windows(before)?;", "self.windows(u64::MAX)?;",
     confirmation + "the_stop_save_and_the_live_world_agree_on_the_absence"),
    ("lifecycle.rs", "self.admit(input)?;\n                        self.save(wall)?;",
     "self.save(wall)?; self.admit(input)?;",
     confirmation + "focus_loss_is_in_the_envelope_that_it_requested"),
    ("lifecycle.rs", "self.admit(input)?;", "if self.occupancy.entries < exact_game_host::MAX_INPUTS { self.admit(input)?; }",
     confirmation + "a_reserved_loss_is_durable_behind_every_ordinary_input"),
    ("lifecycle.rs", "self.drain_replies() || closure == Closure::DeviceLost",
     "closure == Closure::DeviceLost || self.drain_replies()",
     confirmation + "a_presentation_ready_during_detach_is_measured_before_loss"),
    ("lib.rs", "while let Some((id, shown)) = self.ledger.shown_before_loss()",
     "while let Some((id, shown)) = None", confirmation + "loss_measures_a_shown_picture_whose_commit_has_yet_to_arrive"),
    ("lib.rs", "self.ledger.picture(id, update, !fits);",
     "if !fits { self.host.executor().expires(d, id, update.clock.began.0); } self.ledger.picture(id, update, !fits);",
     confirmation + "an_omitted_present_waits_for_commands_without_a_ticket"),
    ("lib.rs", "self.tell_presentation(id, outcome);",
     "self.tell_presentation(id, outcome.clone()); if owed { self.tell_presentation(id, outcome); }",
     confirmation + "the_world_receives_one_skip_and_redraws_the_owed_picture"),
    ("lib.rs", "if owed && matches!(r.body, ReplyBody::Fault { .. })",
     "if false && owed", confirmation + "a_fault_of_the_only_picture_redraws_at_rest"),
    ("lifecycle.rs", "let detached = if self.viewed", "let detached = if true",
     confirmation + "unmount_retires_a_world_that_never_received_a_view"),
    ("lib.rs", ".chain(self.ledger.expiry())", "",
     confirmation + "a_silent_notifier_wakes_at_the_earliest_picture_expiry"),
    ("lib.rs", "drop(result);", "",
     confirmation + "a_binding_acquired_before_an_end_is_released_at_completion"),
    ("windows.rs", "bound.min(Duration::from_secs(1))", "bound.min(Duration::from_secs(2))", cap),
    ("lib.rs", "                            lost = true;", "                            lost |= false;", review + "refused_and_faulted_submissions_have_no_picture_outcome"),
]


def run(work, case):
    args = ["cargo", "test", "--offline", "--manifest-path", str(work / "Cargo.toml")]
    args.extend(["--lib"] if case in (ledger, cap) else ["--test", "drive"])
    return subprocess.run(args + [case, "--", "--exact"], cwd=work,
                          env=dict(os.environ, CARGO_TARGET_DIR=str(work.parent / "target")),
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)


with tempfile.TemporaryDirectory(prefix="mount-mutations-") as scratch:
    parent = Path(scratch)
    shutil.copyfile(mount.parents[1] / "rust-toolchain.toml", parent / "rust-toolchain.toml")
    work = parent / "mount"
    shutil.copytree(mount, work)
    host = mount.parent / "host"
    gpu = mount.parents[1] / "gpu" / "device"
    # The law suite names the registered world by its relative path.
    (parent / "host").symlink_to(host, target_is_directory=True)
    manifest = (work / "Cargo.toml").read_text().replace('path = "../host"', f'path = "{host}"')
    (work / "Cargo.toml").write_text(manifest)
    package = (mount.parent / "Cargo.toml").read_text().split("[workspace.package]\n", 1)[1].split("\n[", 1)[0]
    (parent / "Cargo.toml").write_text(
        '[workspace]\nmembers = ["mount"]\nresolver = "2"\n[workspace.package]\n'
        + package + f'\n[workspace.dependencies]\nexact-gpu-device = {{ path = "{gpu}" }}\n')
    for case in dict.fromkeys(seed[3] for seed in seeds):
        result = run(work, case)
        if result.returncode or f"test {case} ... ok" not in result.stdout:
            raise RuntimeError(result.stdout)
    for filename, original, mutation, case in seeds:
        path = work / "src" / filename
        source = path.read_text()
        if source.count(original) != 1:
            raise ValueError(f"expected one mutation site in {filename}: {original}")
        path.write_text(source.replace(original, mutation))
        result = run(work, case)
        if result.returncode != 101 or f"test {case} ... FAILED" not in result.stdout:
            raise RuntimeError(f"{filename}: {case}\n{result.stdout}")
        print(f"refused {filename}: {case}", flush=True)
        path.write_text(source)
