import { assertBunVersion } from '../../web/bun-pin.mjs';
assertBunVersion();
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';

// Run alone: each seed changes the production source, keeps the workload,
// and must fail its acceptance assertion before the source is restored.
const source = 'game/3d/src/animate.rs', draw = 'game/3d/src/animate_upload.rs';
const state = name => ['animation_states', name, false];
const law = ['animated', 'palette_work_follows_playing_instances_and_views_share_composition', true];
const cases = [
  ['previous-veto', ['animation_ticks', 'a_replaced_models_missing_old_clip_cannot_veto_the_current_pose', false],
    [source, 'instance.error[side].get_or_insert("A-animate-clip");', 'instance.error = [Some("A-animate-clip"); 2];']],
  ...[
    'a_finished_clip_stays_at_its_endpoint_and_settles',
    'rate_zero_retires_the_old_moving_interval',
    'a_loop_first_seen_in_its_repeating_state_still_moves',
    'a_loop_retires_an_earlier_distinct_interval',
    'one_half_phase_frame_per_tick_still_turns_the_pair',
    'two_ticks_between_frames_retire_the_finished_interval',
  ].map(test => ['tick-held-' + test, ['animation_ticks', test, false],
    ['game/3d/src/animate_clock.rs', 'if tick <= self.tick {', 'if true {']]),
  ['playback-lost', state('replacing_only_the_model_keeps_its_playback'), [source, /clips: self\s*\.playback[\s\S]*?\.map\(\|n\| self\.playback\[n\]\.1\),/, 'clips: None,']],
  ['tint-paired', state('a_tint_edit_does_not_pair_or_compose_a_paused_instance'), [source, 'if changed || instance.model != model {', 'if true {']],
  ['new-owner-forward', state('a_new_owner_holds_its_clock_until_the_next_tick'), ['game/3d/src/animate_clock.rs', '_ => (self.current, 0.0, 1),', '_ => (self.current, phase, 1),'], ['game/3d/src/animate_clock.rs', 'if self.moving() {', 'if true {'],
    [source, 'clips.phase_key(if side == 1 { 1.0 } else { phase })', 'clips.phase_key(phase)']],
  ['clock-ahead', state('the_last_tick_supplies_the_limb_interval_and_its_endpoint'), ['game/3d/src/animate_clock.rs', '(previous, phase, 0)', '(self.current, phase, 1)']],
  ['pause-ignored', state('a_paused_world_freezes_playback_and_settles'), [draw, '            p.evaluate(i, time);', '            p.evaluate(i, time); out.moving();']],
  ['mirrored-facing-ignored', ['animation_pixels', 'mirrored_binding_faces_and_shadows_match_the_hostless_evaluator', true], ['game/3d/src/animate.wgsl', 'u32(binding.z < 0.0 && outward < 0.0)', '0u']],
  ['mixed-facing', ['animation_pixels', 'mixed_joint_facing_uses_rasterized_winding_in_colour_and_depth', true], ['game/3d/src/animate.wgsl', 'binding.z < 0.0 && outward < 0.0', 'outward < 0.0']],
  ['capacity-alias', ['animation_states', 'the_excess_instance_draws_rest_in_its_own_place', true], [source, 'return Some(self.capacity + model as u32);', 'return Some(0);']],
  ['capacity-panics', state('excess_instances_keep_a_fallback_and_other_instances'), [source, 'return Some(self.capacity + model as u32);', 'panic!("capacity seed");']],
  ['reservation-panics', state('zero_and_overflowing_reservations_refuse_before_allocation'), [source, 'return Err("A-animate-capacity");', 'panic!("reservation seed");']],
  ['reused-slot', state('a_freed_slot_cannot_enter_another_views_frame'),
    [source, /                for view in &mut self.views \{[\s\S]*?\n                \}\n                if let Ok\(at\) = self.playing/, '                if let Ok(at) = self.playing'],
    [draw, /if p.instances\[i\]\s*\.as_ref\(\)\s*\.is_none_or\(\|s\| s.scope.is_some_and\(\|id\| id != at.view\)\)/, 'if p.instances[i].is_none()']],
  ['every-instance-composed', law,
    [source, /instance.error.iter\(\).any\(Option::is_none\)\s*&& instance.clips.is_some_and\(\|c\| c.active\(\)\)/, 'instance.error.iter().any(Option::is_none) && instance.clips.is_some()'],
    ['game/3d/src/animate_clock.rs', 'if self.moving() {', 'if true {'],
    [source, 'clips.phase_key(if side == 1 { 1.0 } else { phase })', 'clips.phase_key(phase)'],
  ],
  ['unused-node-rows', ['animated', 'a_dirty_crowd_writes_only_consumed_rows_in_one_run', true], [source, 'binding.weights == u32::MAX && binding.node == node', 'binding.node == node']],
  ['split-palette-write', ['animated', 'a_dirty_crowd_writes_only_consumed_rows_in_one_run', true], [draw, 'out.write(12, start, &p.staged[start as usize..end as usize]);', 'out.write(12, start, &p.staged[start as usize..end as usize]); out.write(12, start, &p.staged[start as usize..end as usize]);']],
  ['motion-unreported', law, [draw, 'out.moving();', '']],
];
const selected = process.argv[2];
for (const [name, [target, test, ignored], ...edits] of cases.filter(c => !selected || c[0] === selected)) {
  const originals = new Map();
  try {
    for (const [path, from, to] of edits) {
      const text = await readFile(path, 'utf8');
      if (!originals.has(path)) originals.set(path, text);
      assert.equal(text.split(from).length, 2, `${name}: mutation must match exactly once`);
      await writeFile(path, text.replace(from, to));
    }
    const child = Bun.spawn(['cargo', 'test', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-3d', '--test', target, test, '--', ...(ignored ? ['--ignored'] : []), '--nocapture'], {
      env: { ...process.env, CARGO_BUILD_JOBS: '4', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_INCREMENTAL: '0' }, stdout: 'pipe', stderr: 'pipe',
    });
    const [stdout, stderr, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
    assert.notEqual(code, 0, `${name}: seed escaped`);
    assert(stdout.includes(`test ${test} ... FAILED`), `${name}: no acceptance failure\n${stdout}\n${stderr}`);
    console.log(`${name}: refused by ${test}`);
  } finally {
    for (const [path, text] of originals) await writeFile(path, text);
  }
}
