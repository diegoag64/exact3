import '../../web/bun-pin.mjs';
// Hourly: both games must notice a command lost only while replaying a late input.
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
const file = 'game/replay/src/rollback.rs', source = await readFile(file, 'utf8');
async function check() {
  const child = Bun.spawn(['cargo', 'test', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-core', '-p', 'exact-game-plant-life', '--test', 'development', '--no-fail-fast', '--', 'late_input_'], {
    stdout: 'pipe', stderr: 'pipe',
    env: { ...process.env, CARGO_BUILD_JOBS: '4', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_INCREMENTAL: '0' },
  });
  const [out, err, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  return { out, err, code };
}
const good = await check();
assert.equal(good.code, 0, good.out + good.err);
const at = '            let ticks = self.catch_up(&mut staged)?;';
const broken = source.replace(at, `
            if rewind {
                for at in tick.0..self.frontier.0 {
                    if let Some(mut frames) = self.frames.get(at).cloned() {
                        for frame in &mut frames {
                            let (Frame::Arguments { events, .. } | Frame::Messages { events, .. } | Frame::Player { events, .. }) = frame;
                            events.retain(|e| !exact_game_core::development::reserved(e));
                        }
                        self.frames.set(at, frames);
                    }
                }
            }
${at}`);
assert.notEqual(broken, source, 'the replay-path mutation applies');
try {
  await writeFile(file, broken);
  const failed = await check();
  assert(failed.code !== 0, 'dropping a replayed command must fail');
  for (const name of ['late_input_replays_an_executed_command', 'late_input_replays_the_garden_command']) {
    assert(failed.out.includes(name + '_across_each_later_tick ... FAILED'), failed.out + failed.err);
  }
  console.log('core and Plant Life: dropping a reserved message during resimulation is refused');
} finally { await writeFile(file, source); }
