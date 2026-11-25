import assert from 'node:assert/strict';
import { mkdir, mkdtemp, rm } from 'node:fs/promises';
import { resolve } from 'node:path';
import { chromium as choose } from '../../../../tools/browser/launch.mjs';
import { serve } from '../../../web/build.mjs';
import { call } from '../../../web/tests/browser.mjs';
import { Steps, limits } from '../../../web/tests/steps.mjs';

const seed = process.argv.includes('--seed') ? process.argv[process.argv.indexOf('--seed') + 1] : '';
const only = process.argv.includes('--toolchain') ? process.argv[process.argv.indexOf('--toolchain') + 1] : '';
const cleanRefusal = value => String(value)
  .split('\n')[0]
  .replace(/^(?:(?:page\.)?evaluate:\s*|Error:\s*)+/, '')
  .replace(/^poisoned session:\s*/, '');

const CASES = [
  {
    name: 'lantern.moths_range',
    code: 'E0420',
    query: 'held&moths=199',
    trigger: null,
    expected: 'moths must be in 200..=400; fix: choose a supported swarm size',
  },
  {
    name: 'lantern.field_scale_zero',
    code: 'E0421',
    query: 'held&fieldScale=0',
    trigger: null,
    expected: 'field_scale must be positive; fix: use 1 for the normal field',
  },
  {
    name: 'collide.collider_size_sphere',
    code: 'E0301',
    query: 'held&wasm=probes.wasm&fieldScale=100',
    trigger: page => call(page, 'advance', 1),
    expected: 'the collider of 1v0 cannot be placed: the shape Sphere { radius: -1.0 } has a length below zero or not finite; give every radius, half height and half extent a finite length of at least zero',
  },
  {
    name: 'kinematic.character_invalid_plane',
    code: 'E0320',
    query: 'held&wasm=probes.wasm&fieldScale=101',
    trigger: page => call(page, 'advance', 1),
    expected: 'the character 1v0 is Character { radius: 1.0, height: 2.0, slope: 0.7853982, step: 0.6, snap: 0.6, skin: 0.02, touches: 4294967295, plane: Some(Vec3 { x: 0.0, y: 0.0, z: 0.0 }) }; give it a radius above zero, a height of at least twice its radius, a slope from zero to below a right angle, a step and a snap of at least zero, a skin above zero and below its radius, and a plane, if any, of a finite normal that is not zero',
  },
  {
    name: 'steer.hz_zero',
    code: 'E0340',
    query: 'held&wasm=probes.wasm&fieldScale=102',
    trigger: page => call(page, 'advance', 1),
    expected: 'steer: `hz` is 0; pass a positive tick rate such as `World::hz()`',
  },
  {
    name: 'steer.priority_speed_f32_max',
    code: 'E0353',
    query: 'held&wasm=probes.wasm&fieldScale=103',
    trigger: page => call(page, 'advance', 1),
    expected: 'blend_priority: `steers[0].velocity` speed (481231909652350300000000000000000000000) exceeds `lim.max_speed()` (340282346638528860000000000000000000000); clamp the candidate\'s velocity to `max_speed`',
  },
  {
    name: 'camera.not_pos',
    code: 'E0362',
    query: 'held&wasm=probes.wasm&fieldScale=104',
    trigger: page => call(page, 'advance', 1),
    expected: 'orbit distance must be > 0, got -2.5',
  },
  {
    name: 'camera.follow_nan_bounds',
    code: 'E0010',
    query: 'held&wasm=probes.wasm&fieldScale=105',
    trigger: async page => { await call(page, 'advance', 1); await call(page, 'draw', 1); },
    expected: 'min > max, or either was NaN. min = NaN, max = 0.5',
  },
  {
    name: 'clips.no_clip',
    code: 'E0380',
    query: 'held&wasm=probes.wasm&fieldScale=106',
    trigger: page => call(page, 'advance', 1),
    expected: 'ClipId(42) is of no clip in the library, which holds 0; take an id from `Library::id` or `ClipId::of`',
  },
  {
    name: 'input.raw_out_of_order',
    code: 'E0400',
    query: 'held&wasm=probes.wasm&fieldScale=107',
    trigger: page => call(page, 'advance', 1),
    expected: 'raw: hub tick 2 precedes 5; use a tick at or after 5',
  },
  {
    name: 'data.clamp_f64_tie',
    code: 'E0011',
    query: 'held&wasm=probes.wasm&fieldScale=108',
    trigger: page => call(page, 'advance', 1),
    expected: 'min > max, or either was NaN. min = 1.0000076293945313, max = 0.0',
  },
  {
    name: 'steer.non_unit_pow2_w',
    code: 'E0344',
    query: 'held&wasm=probes.wasm&fieldScale=109',
    trigger: page => call(page, 'advance', 1),
    expected: 'steer: `from.rotation` is not a unit quaternion (Quat { x: 0.0, y: 0.0, z: 0.0, w: 1.2621775e-29 }, tolerance 0.0001); normalize the rotation before steering',
  },
];

async function pageRefusal(browser, url, trigger, expected, label) {
  const page = await browser.newPage();
  try {
    await page.goto(url);
    let observed = '', threw = false;
    try {
      await page.evaluate(() => window.game);
      if (trigger) await trigger(page);
    } catch (error) {
      threw = true;
      observed = cleanRefusal(error);
    }
    assert(threw, `${label}: expected refusal`);
    assert.equal(observed, expected, label);
    await page.waitForFunction(() => !['Starting…', 'Ready'].includes(document.querySelector('#status').textContent));
    const status = cleanRefusal(await page.locator('#status').textContent());
    assert.equal(status, expected, `${label} on page`);
    return status;
  } finally {
    await page.close();
  }
}

// The "SCORE" label: lit, near the top edge, and the same at every tick.
const LABEL = { x: 400, y: 0, width: 80, height: 40 };

/** The label's RGBA, read from the canvas the delivery drew. */
async function labelPixels(page, draw, box = LABEL) {
  assert.deepEqual([draw.report.pixels[0], draw.report.pixels[1]], [640, 360]);
  const png = await page.locator('canvas').screenshot();
  const pixels = await page.evaluate(async ({ encoded, box }) => {
    const bytes = Uint8Array.from(atob(encoded), c => c.charCodeAt(0));
    const image = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
    if (image.width !== 640 || image.height !== 360) throw Error(`canvas is ${image.width} by ${image.height}`);
    const canvas = new OffscreenCanvas(image.width, image.height), context = canvas.getContext('2d');
    context.drawImage(image, 0, 0);
    return Array.from(context.getImageData(box.x, box.y, box.width, box.height).data);
  }, { encoded: png.toString('base64'), box });
  return { png, pixels };
}

// The counters and their label share the same seven bitmap rows at tick zero.
async function checkCounters(page, profile) {
  const { pixels } = await labelPixels(page, await call(page, 'draw', 1), { x: 0, y: 0, width: 640, height: 48 });
  const bounds = (start, end) => {
    const points = [];
    for (let y = 0; y < 48; y++) for (let x = start; x < end; x++) {
      const at = 4 * (y * 640 + x);
      if (pixels.slice(at, at + 3).every(c => c === 255)) points.push([x, y]);
    }
    assert(points.length, `${profile} counter region ${start}..${end} is empty`);
    return [Math.min(...points.map(p => p[0])), Math.min(...points.map(p => p[1])),
      Math.max(...points.map(p => p[0])), Math.max(...points.map(p => p[1]))];
  };
  const label = bounds(400, 500), score = bounds(500, 550), clock = bounds(40, 120);
  for (const [name, rect] of Object.entries({ score, clock })) {
    assert.deepEqual([rect[1], rect[3]], [label[1], label[3]], `${profile} ${name} cap and baseline match SCORE`);
    assert(rect[0] > 0 && rect[2] < 639 && rect[1] > 0, `${profile} ${name} stays inside the view`);
  }
  assert(score[0] > label[2], `${profile} score follows its label`);
  return { label, score, clock };
}

const decode = byte => (byte / 255 > 0.04045 ? ((byte / 255 + 0.055) / 1.055) ** 2.4 : byte / 255 / 12.92);
const encode = x => Math.round(255 * Math.min(1, x > 0.0031308 ? 1.055 * x ** (1 / 2.4) - 0.055 : x * 12.92));

/**
 * Each label pixel lit with no effect (strength 0 at tick 0, where the vignette is the identity) against the
 * same pixel once the lanterns are dark: the default vignette blends it toward black in linear light by the
 * strength times smoothstep(0.44, 0.72) of its distance from the centre, aspect-corrected.
 */
async function checkPost(page, profile) {
  const pictures = [];
  for (const ticks of [0, 6000]) {
    if (ticks) await call(page, 'advance', ticks);
    const draw = await call(page, 'draw', 1), state = await call(page, 'state');
    const a = await labelPixels(page, draw), b = await labelPixels(page, await call(page, 'draw', 1));
    assert(a.png.equals(b.png), `${profile} held post picture repeats at strength ${state.game.dark}/${state.game.lanterns}`);
    pictures.push({ strength: state.game.dark / state.game.lanterns, pixels: a.pixels });
  }
  const [plain, closed] = pictures, strength = closed.strength;
  assert.equal(plain.strength, 0, `${profile} the first picture has no vignette`);
  assert(strength >= 0.5, `${profile} vignette closes as lanterns darken: strength ${strength}`);
  let lit = 0, matched = 0, miss;
  for (let y = 0; y < LABEL.height; y++) for (let x = 0; x < LABEL.width; x++) {
    const at = 4 * (y * LABEL.width + x), before = plain.pixels.slice(at, at + 3), after = closed.pixels.slice(at, at + 3);
    if (Math.min(...before) < 250) continue;
    const q = [((LABEL.x + x + 0.5) / 640 - 0.5) * (640 / 360), (LABEL.y + y + 0.5) / 360 - 0.5];
    const t = Math.min(1, Math.max(0, (Math.hypot(...q) - 0.44) / 0.28)), edge = t * t * (3 - 2 * t);
    const want = before.map(c => encode(decode(c) * (1 - strength * edge)));
    lit += 1;
    if (want.every((w, c) => Math.abs(w - after[c]) <= 3)) matched += 1;
    else miss ??= { x: LABEL.x + x, y: LABEL.y + y, before, after, want };
  }
  assert(lit >= 50, `${profile} the label is lit with no effect: ${lit} pixels`);
  assert(matched >= 0.9 * lit, `${profile} the vignette did not darken lit pixels near the edge as its arithmetic gives: ${matched} of ${lit} match at strength ${strength}, first miss ${JSON.stringify(miss)}`);
  return { strength, lit, matched, miss: miss ?? null };
}

async function runProfile(browser, origin, profile) {
  const sentences = {}, codes = {};
  for (const c of CASES) {
    sentences[c.name] = await pageRefusal(
      browser,
      `${origin}/check/index.html?${c.query}`,
      c.trigger,
      c.expected,
      `${profile} ${c.name}`,
    );
    if (profile !== 'development') {
      codes[c.name] = await pageRefusal(
        browser,
        `${origin}/check/index.html?${c.query}&table=missing.json`,
        c.trigger,
        `${c.code}: the refusal table could not be read; fix: reload the page`,
        `${profile} ${c.name} code`,
      );
    }
  }
  const drive = await browser.newPage();
  try {
    await drive.goto(`${origin}/index.html?held`);
    await drive.evaluate(() => window.game);
    const counters = await checkCounters(drive, profile);
    const post = await checkPost(drive, profile);
    const ticks = profile === 'development' ? 60 : 600;
    const world = await call(drive, 'advance', ticks);
    const pic = await call(drive, 'draw', 1);
    assert.equal(String(pic.report.tick), String(world.tick), `${profile} Lantern Field picture tick`);
    assert(pic.report.rectangles?.length > 0 && pic.report.colours?.length > 0, `${profile} Lantern Field drawn report`);
    return { sentences, codes, post, counters, drive: { tick: world.tick, rectangles: pic.report.rectangles.length, colours: pic.report.colours.length } };
  } finally {
    await drive.close();
  }
}

const steps = new Steps(''), started = performance.now();
let server, directory, child;
const run = args => steps.step(args.join(' '), 'command to exit successfully', limits.build, async () => {
  child = Bun.spawn(args, { stdout: 'inherit', stderr: 'inherit', env: { ...process.env, GAME_WEB_DIST: directory, CARGO_BUILD_JOBS: '4' } });
  assert.equal(await child.exited, 0, args.join(' '));
  child = undefined;
});

try {
  await mkdir('game/fixtures/lantern-field/web/dist', { recursive: true });
  directory = await mkdtemp(resolve('game/fixtures/lantern-field/web/dist/run-'));
  const selected = choose({ needs: ['gpu'] });
  assert(!selected.unavailable, selected.unavailable);
  server = serve(0, directory);
  const origin = `http://127.0.0.1:${server.port}`;
  const results = {};
  const plans = only === 'development'
    ? [['development', ['bun', 'game/web/build.mjs', '--game', 'lantern-field', '--development', '--check']]]
    : only === 'nightly'
    ? [['nightly', ['bun', 'game/web/build.mjs', '--game', 'lantern-field', '--check', ...(seed ? ['--seed', seed] : [])]]]
    : only === 'stable'
      ? [['stable', ['bun', 'game/web/build.mjs', '--game', 'lantern-field', '--toolchain', 'stable', '--check', ...(seed ? ['--seed', seed] : [])]]]
      : [
          ['development', ['bun', 'game/web/build.mjs', '--game', 'lantern-field', '--development', '--check']],
          ['nightly', ['bun', 'game/web/build.mjs', '--game', 'lantern-field', '--check', ...(seed ? ['--seed', seed] : [])]],
          ['stable', ['bun', 'game/web/build.mjs', '--game', 'lantern-field', '--toolchain', 'stable', '--check', ...(seed ? ['--seed', seed] : [])]],
        ];
  for (const [profile, cmd] of plans) {
    await run(cmd);
    const browser = await steps.launch(selected.executable, profile);
    results[profile] = await steps.group(`${profile}.refusals`, () => runProfile(browser, origin, profile));
    await steps.close(profile);
  }
  if (results.development && results.nightly) {
    assert.deepEqual(results.nightly.sentences, results.development.sentences, 'nightly capability refusals match development');
  }
  if (results.development && results.stable) {
    assert.deepEqual(results.stable.sentences, results.development.sentences, 'stable capability refusals match development');
  }
  const post = Object.fromEntries(Object.entries(results).map(([profile, result]) => [profile, result.post]));
  const counters = Object.fromEntries(Object.entries(results).map(([profile, result]) => [profile, result.counters]));
  console.log(JSON.stringify({ counters, status: 'PASS', seed, profiles: Object.keys(results), post, cases: CASES.length, elapsedMs: Math.round(performance.now() - started) }));
} catch (error) {
  console.error(JSON.stringify({ status: 'FAIL', seed, reason: String(error) }));
  process.exitCode = 1;
} finally {
  if (steps.child || steps.directory) await steps.close('cleanup');
  if (child) { child.kill('SIGKILL'); await child.exited; }
  server?.stop(true);
  if (directory) await rm(directory, { recursive: true, force: true });
}
process.exit(process.exitCode ?? 0);
