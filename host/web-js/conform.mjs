// The JS target's conformance harness: the same plan through the Rust web runner
// (app.wasm + glue.js) and the JavaScript runner (exact-web-js + rt.js), in the
// same Chrome, driven by the same agent operations (tools/browser/agent.mjs's
// `open`). After every step it compares the runner's typed state, including
// the document head, the tree (depth, type, testId, text, value, label, handlers,
// focus), layout boxes by testId, a screenshot, and the reason of each refusal for passing one of
// the runner's evaluation bounds (LLP 1090 D7). `app.test.contract` files run on each executor.
// Every failure is reported in one run; the exit code is 0 unless `--strict`,
// which exits 1 on any failure and prints each as a `FAIL <target> <step>:`
// line (the async lane's check, tools/browser/async.mjs).
// The exception: conform-marked.mjs's WASM_UNBOUND (photo-editor, recorder,
// markdown, whose wasm reference binds no packages; interim) records their
// wasm-vs-JS differences under a marker in report.json (`marked`) and report.md,
// counted, not failed; their other failures fail.
//
// usage: bun host/web-js/conform.mjs [app …] [--synthetic] [--only <synthetic>] [--build] [--strict] [--linux] [--browser firefox|webkit|firefox,webkit] [--wasm-root /tmp/e3-wasm] [--out /tmp/exact-web-js-conform] [--steps 10] [--jobs 4] [--js-from <an earlier run's --out> | --build-js]
//   (the JS builds go to <out>/dist/<target>)
//   --jobs drives that many targets at once (default 4), each with its own
//   browsers, servers and Linux host; the report is in target order.
//   apps default to every directory in apps/ with an app.contract;
//   each needs a matching built wasm dist under --wasm-root
//   (`EXACT_WEB_DIST=<root>/<app> bun host/web/build.mjs <app> --wasm`);
//   --build makes each named app's wasm dist there first (and an
//   EXACT_WEB_LINK=all data-app dist for --synthetic, whose swapped plans
//   can use any capability); without it a dist older than its sources is
//   refused by name (a `wasm-open` failure), as the driver refuses one;
//   --synthetic adds host/web-js/conformance/*.contract (and */app.contract), run on
//   Caltrain's wasm dist with the plan swapped in (agent `--plan`), whose
//   data sources they may ask; the JS side loads the same Rust module. A
//   plan whose first lines say `// data: <app>` runs on that app's dist
//   instead, for its sources and the capabilities it links; one that says
//   `// agent: timeZone=<zone> epoch=<ms>` is driven with those facts, and
//   `scale=<n>` in that line opens all three at that display scale
//   (EXACT_SCALE: Chrome's own device scale factor for both pages, the Linux
//   host's pixels a point), so a hairline is the same device pixel on each
//   (LLP 1115.000 D10.3, D14.2); with none every host is at the scale its
//   environment names, 1 unless EXACT_SCALE says.
//   A plan's .steps file lists agent operations, one per line; # lines
//   are comments. `expect slots.<path> == <JSON>` and `expect background.<path>
//   == <JSON>` hold every executor to an expected value after settlement;
//   `reload` restarts each on the store it had, as an authored test's does.
//   A directory with app.ts uses a private copy of its data app's existing
//   crates, with the fixture's Contract, TypeScript and app.test.contract and
//   main placement. The carrier supplies its identity and grants; the fixture
//   supplies no app or host crate. `// storage: background` compares module
//   accounting and storage journals at every settled step, preserving error
//   codes while allowing each host's error message (LLP 1097 D8).
//   A scripted step other than `clock` that the reference
//   refuses fails, unless it is written `refused <op>`: then both pages
//   must refuse it with the same first line of message, and the Linux
//   host, when the operation is one Linux performs, must refuse it too (its wording is
//   not compared). Unknown, incomplete or extra words, and input labelled
//   malformed by any driver or host, fail as "not a step", even if written `refused`.
//   Under --browser drag, down, move, up and pinch are skipped, marked or not.
//   Every page freezes media time (`mediaClock: 'frozen'`: rate 0 from a
//   media element's first load): a playing video would otherwise follow the
//   wall clock, so two pages read different positions; play, pause and seeks
//   still happen as the app drives them. In --browser mode all engines also
//   take a fixed body line height (tools/browser/launch.mjs `parityScript`),
//   since `line-height: normal` is each engine's own font metric; authored
//   line heights still compare.
//   Wheel steps first hover the target on every page: Playwright positions its
//   mouse to deliver a wheel, so these compare hover followed by wheel at the
//   same viewport point, even if hovering changes the target's box.
//   --linux adds a second reference beside the wasm page: the Rust runner
//   headless on the Linux host (`agent.mjs linux`, the data app's release
//   binary, built by --build), driven by the same steps on the same plan,
//   its state and tree compared with the wasm page's (`linux` failures).
//   A plan marked `// linux: layout` also compares its testId boxes with the
//   wasm page to 0.5 px. Pixels remain the Linux host's own and are not
//   compared. A page launches where the Linux host
//   does, the drive's own parameters left out of its route ;
//   a target whose app has no Linux host, or a plan that says `// linux:
//   <why>`, is reported as not compared (`// linux: state only (<why>)`
//   compares its state and not its tree), and the comparison stops at the
//   first step the Linux host fails or has no delivery for (a pointer's
//   phases, a wheel, a list's `into`, the browser's history) or that
//   `LINUX_APART` names; a `drag` it takes.
//   --browser runs a cross-browser comparison of the JS target instead:
//   Chrome is the oracle and each named engine takes the identical steps.
//   --browser firefox,webkit shares one live Chrome drive between both engines;
//   each engine keeps its own findings and stops independently if it diverges.
//   In this mode --build compiles a plan directly for a TypeScript data app;
//   the comparison needs no Rust wasm reference. It drives the JS builds of a
//   Chrome run, named by --js-from (a target whose build there is missing or
//   from other inputs builds its own, and says so), or builds its own with
//   --build-js; it refuses to start with neither.
//   Typed state and the existing wasm/JS tree fields (plus focus) compare
//   exactly. Boxes compare by testId in their parent's coordinate space:
//   positions and sizes tolerate 4 CSS px (engines shape
//   glyphs 1.6-3.3 px apart, measured 2026-10-07), scroll offsets 1 px; a wrap moves a box by a
//   whole line at the pinned line height, so it still fails. Larger
//   CSS-permitted differences must be named in
//   conformance/known-<engine>.json and print as KNOWN. Screenshots are never
//   pixel-compared across engines; both are saved, for inspection, only at a
//   checkpoint that differed (a failure or a known difference). Install
//   the browsers outside this repo with:
//     bunx playwright@1.64.1 install firefox webkit
import { tool } from '../../tools/browser/paths.mjs';
import { spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { createServer, request } from 'node:http';
import { appendFileSync, cpSync, existsSync, lstatSync, mkdirSync, readdirSync, readFileSync, readlinkSync, realpathSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs';
import { basename, dirname, extname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { conformArgs } from './conform-args.mjs';
import { WASM_UNBOUND, markUnbound, referenceTapRefused } from './conform-marked.mjs';
import { clockOnAll, failedTests, parseStep } from './conform-steps.mjs';
import { open } from '../../tools/browser/agent.mjs';
import { reloadWeb } from '../../tools/browser/agent-test.mjs';
import { refuseStale, webChanges } from '../../tools/browser/launch.mjs';
import { poolBrowsers, probePlaywrightBrowser } from '../../tools/browser/agent-playwright.mjs';
import { resolveApp } from '../../tools/browser/app.mjs';
import { closeFilesystemReader } from '../../tools/browser/filesystem.mjs';
import { decodePng, encodePng } from '../../tools/browser/png.mjs';
import { startNet } from './conformance/net.mjs';

/** `spawnSync`'s result without holding the event loop: the other targets'
 *  drives keep running while one builds. */
const spawned = (command, args, options) => new Promise((done) => {
  const { onOutput, ...settings } = options;
  const child = spawn(command, args, { ...settings, stdio: ['ignore', 'pipe', 'pipe'] });
  let stdout = '', stderr = '';
  child.stdout.setEncoding('utf8').on('data', (d) => { stdout += d; onOutput?.(d); });
  child.stderr.setEncoding('utf8').on('data', (d) => { stderr += d; onOutput?.(d); });
  child.on('error', (error) => done({ status: null, stdout, stderr: stderr + error.message }));
  child.on('close', (status) => done({ status, stdout, stderr }));
});
const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '../..');
const argv = process.argv.slice(2);
const { options, named } = conformArgs(argv);
const wasmRoot = resolve(options['--wasm-root']);
const out = resolve(options['--out']);
const maxSteps = Number(options['--steps']);
const crossBrowser = options['--browser'];
const crossBrowsers = crossBrowser == null ? [] : crossBrowser.split(',');
// `--js-from <out>`: an earlier step's JS build of a target (the lane's Chrome step), driven instead of building it
// again when it was completed from the same plan, data module and source tree. A cross-browser run names where its
// JS comes from, so a lane that stops passing the Chrome run's builds fails rather than quietly building them again
const jsFrom = options['--js-from'] == null ? null : resolve(options['--js-from']);
if (crossBrowser != null && !jsFrom && !argv.includes('--build-js')) {
  console.error(`conform: --browser ${crossBrowser} drives the JS builds of a Chrome run: pass --js-from <that run's --out> (the lane's conform step), or --build-js to build them here`);
  process.exit(2);
}
const JS_BUILT = '.conform-js.json';
const sourceTree = process.env.EXACT_CONFORM_SOURCE_TREE ?? (() => {
  const head = spawnSync('git', ['rev-parse', 'HEAD'], { cwd: root, encoding: 'utf8' }).stdout.trim();
  const changes = spawnSync('git', ['diff', 'HEAD'], { cwd: root, encoding: 'utf8', maxBuffer: 256 << 20 }).stdout;
  return `${head} ${createHash('sha256').update(changes).digest('hex')}`;
})();
const fileDigest = path => existsSync(path) ? createHash('sha256').update(readFileSync(path)).digest('hex') : null;
if (crossBrowsers.some(b => !['firefox', 'webkit'].includes(b)) || new Set(crossBrowsers).size !== crossBrowsers.length) throw new Error(`--browser: firefox, webkit or firefox,webkit, not ${crossBrowser}`);
const knownFor = (() => {
  const engines = new Map();
  for (const browser of crossBrowsers) {
    const known = JSON.parse(readFileSync(resolve(here, 'conformance', `known-${browser}.json`), 'utf8'));
    // An entry names one difference exactly, or a class of them: `*` in app, step or
    // field matches any run of characters, and `pattern` (a regular expression)
    // must then match the difference's text — an engine convention such as
    // WebKit not focusing a clicked button is one rule, not an entry per step.
    const glob = s => new RegExp(`^${s.split('*').map(p => p.replace(/[.+?^${}()|[\]\\]/g, '\\$&')).join('.*')}$`);
    const exact = known.filter(entry => ![entry.app, entry.step, entry.field].some(s => s.includes('*')) && !entry.pattern);
    const knownByKey = new Map(exact.map(entry => [`${entry.app}\0${entry.step}\0${entry.field}`, entry]));
    const knownClasses = known.filter(entry => !exact.includes(entry)).map(entry => ({ entry, app: glob(entry.app), step: glob(entry.step), field: glob(entry.field), pattern: entry.pattern ? new RegExp(entry.pattern) : null }));
    const find = (app, step, field, what) => knownByKey.get(`${app}\0${step}\0${field}`)
      ?? knownClasses.find(c => c.app.test(app) && c.step.test(step) && c.field.test(field) && (!c.pattern || c.pattern.test(what)))?.entry;
    if (known.some(entry => !entry.app || !entry.step || !entry.field || !entry.reason)) throw new Error(`known-${browser}.json: every entry needs app, step, field, and reason`);
    if (knownByKey.size !== exact.length) throw new Error(`known-${browser}.json: duplicate app + step + field`);
    engines.set(browser, find);
  }
  return (app, step, field, what, browser) => engines.get(browser)?.(app, step, field, what);
})();
const only = options['--only'];
mkdirSync(out, { recursive: true });
mkdirSync(wasmRoot, { recursive: true }); // --build renames each app's dist into it
// Each drive picks the Chrome oracle with agent-launch.mjs `chromium` (`webNeeds`): CHROME, else Playwright's headless
// shell, or its full build for an app with a GPU module.
// The outside servers the apps ask are answered locally (conformance/net.mjs): every browser, build
// and child process this run starts inherits the route and its trust, and an outside request nothing answers is
// a failure (an app catches a failed fetch and shows its fallback, so it would otherwise pass).
const net = await startNet(out);
Object.assign(process.env, net.env);

const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.wasm': 'application/wasm', '.json': 'application/json', '.png': 'image/png', '.mp4': 'video/mp4', '.css': 'text/css', '.svg': 'image/svg+xml' };
function serve(dir) {
  const server = createServer((req, res) => {
    const p = decodeURIComponent(new URL(req.url, 'http://x').pathname);
    let f = resolve(dir, '.' + p);
    try { if (statSync(f).isDirectory()) f = resolve(f, 'index.html'); } catch { f = resolve(dir, 'index.html'); }
    let body; try { body = readFileSync(f); } catch { res.writeHead(404); return res.end(); }
    const type = { 'content-type': TYPES[extname(f)] ?? 'application/octet-stream', 'cache-control': 'no-store', 'accept-ranges': 'bytes' };
    // A byte range, as the agent's server answers one: a media element seeks
    // within what it has not buffered only by asking for one.
    const range = /^bytes=(\d*)-(\d*)$/.exec(req.headers.range ?? '');
    if (range && (range[1] || range[2])) {
      const start = range[1] ? Number(range[1]) : Math.max(0, body.length - Number(range[2])), end = range[1] && range[2] ? Math.min(Number(range[2]), body.length - 1) : body.length - 1;
      if (start > end) { res.writeHead(416, { 'content-range': `bytes */${body.length}` }); return res.end(); }
      res.writeHead(206, { ...type, 'content-range': `bytes ${start}-${end}/${body.length}` }); return res.end(body.subarray(start, end + 1));
    }
    res.writeHead(200, type); res.end(body);
  });
  return new Promise(ok => server.listen(0, '127.0.0.1', () => ok({ url: `http://127.0.0.1:${server.address().port}/`, close: () => server.close() })));
}

// ---------------------------------------------------------------- comparisons
// A refusal for passing one of the runner's evaluation bounds (LLP 1090 D6, D7): every target refuses that step with
// the same reason, the `Debug` text of the runner's error, a line's prefix being each host's own. Other refusals compare
// only as refused or not (the steps' state). A refusal repeated by a host's own deliveries counts once: a list's edge
// is asked again at each report, and the Linux host reports a settling list more often than a page does.
const BOUND = /Instance\(Trap\((?:IterationLimit|CallLimit|CallDepth|StringTooLong|ValueTooLarge|ValueTooDeep) \{ pc: \d+ \}\)\)|Trap\((?:IterationLimit|CallLimit|CallDepth|StringTooLong|ValueTooLarge|ValueTooDeep) \{ pc: \d+ \}\)|StringTooLong \{ name: "(?:[^"\\]|\\.)*" \}/;
const boundReasons = lines => lines.flatMap(l => {
  const m = BOUND.exec(l); if (!m) return [];
  const suffix = l.slice(m.index + m[0].length).replace(/; unset$/, '').replace(/ \}$/, '');
  return (m[0] + suffix).replace(/ in view \d+ \(site (\d+)\)/, ' in site $1');
}).filter((r, i, all) => r !== all[i - 1]);
// The voice table's journal (LLP 1096 D5): every `sound …` and `sounds …` line, stamped, the same on every target, and
// a sequence's `sequence …`, `haptic …` and `haptics …` lines (LLP 1125 D3); the JS target never refuses one of its
// three commands (they are the runtime's own, not a host's).
const SOUND = /^t=\S+ (?:sounds?|sequence|haptics?) .*$|^t=\S+ midi [^(].*$|refused: (?:playSound|playSounds|stopSounds|setSounds) .*$/;
const soundLines = lines => lines.flatMap(l => SOUND.exec(l)?.[0] ?? []);
// LLP 1097 D8: the operation, path and error code agree; the executor owns the message.
const storageLine = line => line == null ? line : line.replace(/^t=\S+ (?:console: )?/, '').replace(/^(storage failed: .*?: [A-Za-z][A-Za-z0-9_]*)(?: .*)?$/, '$1');
const storageLines = lines => lines.map(storageLine).filter(l => /^(?:storage(?: failed:| refused:| refused \(|: .* is still open )|data: unhandled rejection:)/.test(l));
// A host's journal since its last read, read once for all filters: a read advances the cursor, so a second read
// would see none of what the first consumed
const journal = async S => { const { lines } = await S.logs(); return { bounds: boundReasons(lines), sounds: soundLines(lines), storage: storageLines(lines) }; };
// A rendered page caches every tab; a live boot builds a tab on selection (LLP 1075.003 §9.14).
// Compare what the projection shows. An inactive page behind a sheet can still be visible.
async function comparisonTree(session) {
  const tree = await session.tree(), hidden = tree.nodes.filter(n => n.hidden).map(n => n.id);
  if (!hidden.length) return tree;
  // Projection-hidden flags propagate even when a descendant overrides visibility:hidden.
  const visible = new Set(await session.carrier.evaluate(`(() => {
    // A folded text is \`display: contents\` (host/web/src/element.rs, \`folds\`): it has no box, so checkVisibility()
    // is false while its words paint. They paint when they have line boxes, its visibility is visible, and the
    // nearest box around it is rendered and does not skip its contents (content-visibility: hidden).
    const shown = el => {
      if (!el) return false;
      const style = getComputedStyle(el);
      if (style.display !== 'contents') return el.checkVisibility({ visibilityProperty: true });
      let box = el.parentElement;
      while (box && getComputedStyle(box).display === 'contents') box = box.parentElement;
      if (!box?.checkVisibility() || getComputedStyle(box).contentVisibility === 'hidden') return false;
      return [...el.childNodes].some(child => child.nodeType === Node.ELEMENT_NODE ? shown(child)
        : child.nodeType === Node.TEXT_NODE && style.visibility === 'visible' && (() => {
          const words = document.createRange(); words.selectNodeContents(child); return words.getClientRects().length > 0;
        })());
    };
    const painted = new Set([...document.querySelectorAll('[data-flow-fragment] *')]
      .filter(el => el.exactFlowOriginal && shown(el)).map(el => el.exactFlowOriginal));
    return (${JSON.stringify(hidden)}).filter(id => {
      const el = exact.views.get(id);
      return shown(el) || painted.has(el);
    });
  })()`));
  return { ...tree, nodes: tree.nodes.map(n => n.hidden && visible.has(n.id) ? { ...n, hidden: false } : n) };
}
const norm = t => t.nodes.filter(n => !n.hidden).map(n => [n.depth ?? 0, n.type, n.props?.testId ?? '', n.props?.text ?? '', n.props?.value ?? '', n.props?.accessibilityLabel ?? '', n.props?.checked ?? '', (n.handlers ?? []).join(' '), n.focused === true ? 'focused' : ''].join('|'));
function diffLists(a, b, what, other = 'js', reference = 'wasm') {
  const out = [];
  for (let i = 0; i < Math.max(a.length, b.length); i++) if (a[i] !== b[i]) { out.push(`${what} #${i}: ${reference} «${a[i] ?? '—'}» ${other} «${b[i] ?? '—'}»`); if (out.length >= 4) { out.push(`${what}: … (${a.length} vs ${b.length} entries)`); break; } }
  return out;
}
function diffJSON(a, b, path, out, other = 'js', reference = 'wasm') {
  if (out.length >= 8) return;
  if (JSON.stringify(a) === JSON.stringify(b)) return;
  if (a && b && typeof a === 'object' && typeof b === 'object' && Array.isArray(a) === Array.isArray(b)) {
    for (const k of new Set([...Object.keys(a), ...Object.keys(b)])) diffJSON(a[k], b[k], `${path}.${k}`, out, other, reference);
  } else out.push(`${path}: ${reference} ${JSON.stringify(a)?.slice(0, 120)} ${other} ${JSON.stringify(b)?.slice(0, 120)}`);
}
function diffJSONFields(a, b, path, out, other, reference) {
  if (JSON.stringify(a) === JSON.stringify(b)) return;
  if (a && b && typeof a === 'object' && typeof b === 'object' && Array.isArray(a) === Array.isArray(b)) {
    for (const k of new Set([...Object.keys(a), ...Object.keys(b)])) diffJSONFields(a[k], b[k], `${path}.${k}`, out, other, reference);
  } else out.push({ field: `state.${path}`, what: `state ${path}: ${reference} ${JSON.stringify(a)?.slice(0, 120)} ${other} ${JSON.stringify(b)?.slice(0, 120)}` });
}
async function comparisonLayout(session, relative = false) {
  const layout = await session.layout();
  if (!relative) return [layout, [0, 0]];
  const { scroll, fixed } = await session.carrier.evaluate(`({
    scroll: [scrollX, scrollY],
    fixed: [...exact.views].filter(([, el]) => getComputedStyle(el).position === 'fixed').map(([id]) => id),
  })`);
  const ids = new Set(fixed);
  return [{ ...layout, nodes: layout.nodes.map(n => ids.has(n.id) ? { ...n, viewportFixed: true } : n) }, scroll];
}
function boxes(l, tree, relative, documentScroll) {
  const raw = new Map(l.nodes.map(n => [n.id, n])), parent = new Map();
  const hidden = new Set((tree?.nodes ?? []).filter(n => n.hidden).map(n => n.id));
  for (const n of tree?.nodes ?? []) for (const child of n.children ?? []) parent.set(child, n.id);
  const m = new Map();
  for (const n of l.nodes) if (n.testId && !hidden.has(n.id) && !m.has(n.testId)) {
    const p = raw.get(parent.get(n.id));
    // A flowing root is relative to the document; a fixed root stays in the viewport.
    const origin = p ?? (n.viewportFixed ? { x: 0, y: 0 } : { x: -documentScroll[0], y: -documentScroll[1] });
    m.set(n.testId, relative ? {
      ...n, x: n.x - origin.x + (origin.sx ?? 0), y: n.y - origin.y + (origin.sy ?? 0),
    } : n);
  }
  return m;
}
function diffLayout(a, b, treeA, treeB, relative = false, reference = 'wasm', other = 'js', documentA = [0, 0], documentB = [0, 0]) {
  const A = boxes(a, treeA, relative, documentA), B = boxes(b, treeB, relative, documentB), out = []; let maxDelta = 0;
  for (const [t, x] of A) {
    const y = B.get(t);
    if (!y) { out.push({ field: `layout.${t}.present`, what: `layout ${t}: on screen in ${reference}, not in ${other}` }); continue; }
    for (const k of ['x', 'y', 'w', 'h', 'sx', 'sy']) {
      if (!(k in x) && !(k in y)) continue;
      // Cross-browser (relative) geometry is each box against its parent, within 4 px either way: engines
      // shape glyphs 1.6–3.3 px apart. A wrap moves a box by a line (19.2 px for 16 px
      // text at the pinned line-height 1.2; less for small authored text) and fails; scroll offsets stay at 1 px;
      // Chrome conformance stays at 0.5 px.
      const d = Math.abs((x[k] ?? 0) - (y[k] ?? 0)), tolerance = relative ? (k === 'sx' || k === 'sy' ? 1 : 4) : 0.5;
      maxDelta = Math.max(maxDelta, d);
      if (d > tolerance) out.push({ field: `layout.${t}.${k}`, what: `layout ${t}.${k}: ${reference} ${Number(x[k] ?? 0).toFixed(2)} ${other} ${Number(y[k] ?? 0).toFixed(2)} (delta ${d.toFixed(2)} px, tolerance ${tolerance} px)`, delta: d });
    }
  }
  for (const t of B.keys()) if (!A.has(t)) out.push({ field: `layout.${t}.present`, what: `layout ${t}: on screen in ${other}, not in ${reference}` });
  if (relative) for (const [i, k] of ['sx', 'sy'].entries()) {
    const d = Math.abs(documentA[i] - documentB[i]); maxDelta = Math.max(maxDelta, d);
    if (d > 1) out.push({ field: `layout.$document.${k}`, what: `layout $document.${k}: ${reference} ${documentA[i].toFixed(2)} ${other} ${documentB[i].toFixed(2)} (delta ${d.toFixed(2)} px, tolerance 1 px)`, delta: d });
  }
  const limited = relative ? out : out.slice(0, 8); limited.maxDelta = maxDelta; return limited;
}
function diffPng(a, b, sideBySide, masks = []) {
  const A = decodePng(readFileSync(a)), B = decodePng(readFileSync(b));
  let n = 0;
  const masked = i => { const x = (i / 4) % A.width, y = Math.floor(i / 4 / A.width); return masks.some(m => x >= m.x && x < m.x + m.w && y >= m.y && y < m.y + m.h); };
  for (let i = 0; i < Math.min(A.data.length, B.data.length); i += 4) if (!masked(i) && Math.abs(A.data[i] - B.data[i]) + Math.abs(A.data[i + 1] - B.data[i + 1]) + Math.abs(A.data[i + 2] - B.data[i + 2]) > 24) n++;
  const share = n / (A.width * A.height);
  if (share > 0.002) {
    const W = A.width + B.width + 10, H = Math.max(A.height, B.height), data = new Uint8Array(W * H * 4).fill(255);
    const put = (img, ox) => { for (let y = 0; y < img.height; y++) data.set(img.data.subarray(y * img.width * 4, (y + 1) * img.width * 4), (y * W + ox) * 4); };
    put(A, 0); put(B, A.width + 10);
    writeFileSync(sideBySide, encodePng({ width: W, height: H, data }));
  }
  return share;
}
// The document's head too: the active head's fields, as every runner reports them (runner/src/head.rs).
const STATE_KEYS = ['slots', 'derives', 'resources', 'writes', 'head', 'reorder', 'sounds', 'transport', 'midi', 'sessionCore', 'background'];
// The media session (LLP 1098 D10) by testId (each target numbers its views its own way) and the artwork's path (each
// page has its own port): what every host records (`sessionCore`, Linux's too), and what the pages publish (`session`).
const addSession = s => {
  const m = s?.mediaSession; if (!m) return;
  const core = { testId: m.testId ?? null, claimants: m.claimants?.length ?? 0, metadata: m.metadata ?? null, actions: (m.actions ?? []).filter(a => a !== 'play' && a !== 'pause'), seekOffsets: m.seekOffsets ?? null };
  const path = a => { try { return new URL(a).pathname; } catch { return a; } };
  s.sessionCore = core;
  s.session = { ...core, actions: m.actions, playbackState: m.playbackState, published: m.published, artworkError: m.artworkError ?? null, readback: m.readback ? { ...m.readback, artwork: m.readback.artwork.map(path) } : null };
};

// The wasm page's route stack carries the browser's location; the Linux
// host has none. So, and only in a route stack (entries shaped { id, name,
// url, tab, params } and the stack's `next`): an entry's `url` loses the
// query parameters the agent's harness puts in the page's address (agent,
// seed, locale, timeZone, epoch); entry ids are renumbered in the order the
// state lists them (the web runner's boot adopts the page's history entry,
// allocating ids in another order and taking ids a Linux boot does not);
// and the stack's `next` id is dropped. Everything else is
// compared as is.

// ---------------------------------------------------------------- one target
async function target(t, report) {
  // `difference`: a wasm-vs-JS comparison that differed, which WASM_UNBOUND's targets record under its marker (conform-marked.mjs)
  const fail = (step, what, field = null, difference = false, browser = crossBrowsers.length === 1 ? crossBrowser : null) => {
    const entry = field == null ? null : knownFor(t.name, step, field, what, browser);
    if (entry) {
      const key = `${browser}\0${t.name}\0${step}\0${field}`;
      if (!report.known.some(x => x.key === key)) {
        report.known.push({ key, browser, target: t.name, step, field, what, reason: entry.reason });
        process.stderr.write(`\nKNOWN ${browser} ${t.name} ${step} ${field}: ${what} — ${entry.reason}\n`);
      }
      return true;
    }
    report.failures.push({ target: t.name, step, what, ...(browser ? { browser } : {}), ...(field == null ? {} : { field }), ...(difference ? { difference: true } : {}) });
    return false;
  };
  const dir = resolve(out, t.name); mkdirSync(dir, { recursive: true });
  if (t.urls) {
    report.targets[t.name] = { jsBuild: true, warnings: 0 };
    await drive(t, report, fail, dir, { url: t.urls[0], close() {} }, { url: t.urls[1], close() {} });
    for (const url of new Set(t.urls)) {
      await activation(t, report, (step, what) => fail(step, what, null, false, crossBrowser ? 'chrome' : null), url, 'chrome');
      for (const browser of readyBrowsers) await activation(t, report, (step, what) => fail(step, what, null, false, browser), url, browser);
    }
    return;
  }
  // An app's wasm page is served from here and opened by its address, so the driver has no dist to check, as it checks
  // a synthetic plan's (`webDist`). One older than its sources is refused here by the driver's rule (agent-launch.mjs;
  // LLP 1012.001.000 D1): both pages would be the app as it was built, the JS build being of the dist's plan.
  if (!t.contract && !crossBrowser) try { refuseStale('web', resolve(t.wasm, '.exact-build.json'), webChanges(t.wasm, resolveApp(t.app)).all, 'conform.mjs with --build'); } catch (e) { return fail('wasm-open', e.message); }
  const plan = t.contract ? t.plan : resolve(t.wasm, 'app.plan');
  const inputs = { plan: fileDigest(plan), data: fileDigest(resolve(t.wasm, '.exact-build.json')), source: sourceTree };
  const earlier = jsFrom && resolve(jsFrom, 'dist', t.name);
  const built = earlier && existsSync(resolve(earlier, JS_BUILT)) ? JSON.parse(readFileSync(resolve(earlier, JS_BUILT), 'utf8')) : null;
  const stale = built && ['plan', 'data', 'source'].filter(k => built[k] !== inputs[k]);
  if (built && !stale.length) {
    t.dist = earlier;
    report.targets[t.name] = { jsBuild: true, warnings: built.warnings, sharedFrom: jsFrom };
  } else {
    const named = (stale || []).map(k => ({ plan: 'plan', data: 'data module', source: 'source tree' })[k]);
    if (jsFrom) process.stderr.write(`${t.name}: building its JS here: ${built ? `its ${named.join(' and ')} ${named.length > 1 ? 'differ' : 'differs'} from the build in` : 'there is no completed build in'} ${earlier}\n`);
    t.dist = resolve(out, 'dist', t.name);
    const build = await spawned('bun', ['host/web-js/build.mjs', t.app, '--plan', plan, ...(t.contract ? ['--data', t.wasm] : []), '--out', t.dist], { cwd: root });
    const warnings = (build.stderr.match(/^warning: .*/gm) ?? []).length;
    report.targets[t.name] = { jsBuild: build.status === 0, warnings };
    if (build.status !== 0) return fail('js-build', (build.stderr.split('\n').find(l => /\.plan: |\.contract:|^error/.test(l)) ?? build.stderr.slice(-300)).trim().slice(0, 400));
    writeFileSync(resolve(t.dist, JS_BUILT), JSON.stringify({ ...inputs, warnings }));
  }
  const [ws, js] = await Promise.all([serve(t.wasm), serve(t.dist)]);
  await drive(t, report, fail, dir, ws, js);
  // A page rendered at build that loads its script at the first input: the
  // reader's first press or edits, before the runtime (below).
  if (/data-activate="interaction"/.test(readFileSync(resolve(t.dist, 'index.html'), 'utf8'))) {
    const page = await serve(t.dist);
    await activation(t, report, (step, what) => fail(step, what, null, false, crossBrowser ? 'chrome' : null), page.url, 'chrome');
    for (const browser of readyBrowsers) await activation(t, report, (step, what) => fail(step, what, null, false, browser), page.url, browser);
    page.close();
  }
}

async function drive(t, report, targetFail, dir, ws, js) {
  let W, J, current;
  let peers = [], diverged = false;
  const live = () => peers.filter(p => p.active);
  const fail = (step, what, field = null, difference = false) => {
    if (!crossBrowser) return targetFail(step, what, field, difference);
    const browsers = current ? [current.browser] : live().map(p => p.browser);
    for (const browser of browsers.length ? browsers : readyBrowsers) targetFail(step, what, field, difference, browser);
  };
  const recordStep = entry => {
    if (!crossBrowser) return report.steps.push(entry);
    for (const peer of current ? [current] : live()) report.steps.push({ ...entry, browser: peer.browser });
  };
  const eachPeer = async (step, run) => {
    driveAt = step;
    try {
      for (const peer of live()) {
        current = peer; J = peer.session; other = peer.browser;
        try { await run(peer); }
        catch (e) {
          if (!crossBrowser) throw e;
          fail(driveAt, e.stack?.split('\n').slice(0, 2).join(' ') ?? String(e));
          peer.active = false;
        }
      }
    } finally { current = null; }
    diverged = !live().length;
  };
  // A checkpoint and a journal cursor are read once, then compared with each engine.
  const once = run => { let pending; return () => pending ??= run(); };
  let driveAt = 'open';
  const reference = crossBrowser ? 'chrome' : 'wasm';
  let other = crossBrowser ?? 'js';
  // Worker placement keeps storage in the answer (LLP 1097 D11), with no background record.
  const storageParity = /^\/\/ storage: background$/m.test(readFileSync(t.contract ?? resolveApp(t.app).dir + '/app.contract', 'utf8'));
  const stateKeys = STATE_KEYS.filter(k => k !== 'background' || storageParity);
  const normalizeBackground = s => {
    if (!storageParity) return;
    // A module not loaded yet has performed no storage.
    s.background ??= { queued: 0, inFlight: 0, done: 0, failed: 0, last: null };
    s.background = { ...s.background, last: storageLine(s.background.last) };
  };
  // A wasm-vs-JS comparison that differed: the eight comparison sites (state, tree, layout, paint, screenshot, bound
  // refusals, sound and storage lines) record through this, so WASM_UNBOUND's targets mark it (conform.test.mjs pins it)
  const differ = (step, what, field = null) => fail(step, what, field, !crossBrowser);
  const pair = async (left, right) => crossBrowser ? [await left(), await right()] : Promise.all([left(), right()]);
  try {
    // A plan's `// agent: timeZone=… epoch=…` line: the drive's facts, on both. `scale=` is the display's, a launch fact of every host.
    const facts = Object.fromEntries([...(t.contract ? /^\/\/ agent: (.*)$/m.exec(readFileSync(t.contract, 'utf8'))?.[1] ?? '' : '').matchAll(/(\w+)=(\S+)/g)].map(([, k, v]) => [k, k === 'epoch' ? Number(v) : v]));
    const scaled = facts.scale ? { env: { EXACT_SCALE: String(facts.scale) } } : {}; delete facts.scale;
    const storageFor = side => storageParity ? { storage: side, env: { ...scaled.env, XDG_CACHE_HOME: resolve(dir, 'stores'), EXACT_AGENT_STORAGE_FRESH: '1' } } : {};
    if (crossBrowser) {
      // All engines hold media time and the default line height equal (agent-launch.mjs `parityScript`):
      // `line-height: normal` is each engine's own font metric (Firefox 20 px where Chrome is 18 at 16px
      // system-ui, in plain HTML), so the comparison measures what the page does, not the font's metric.
      const parity = { mediaClock: 'frozen', lineHeight: '1.2' };
      for (const browser of readyBrowsers) {
        try {
          const session = await open({ host: 'web', browser, app: t.app, ...facts, url: js.url, ...parity, ...storageFor(browser) });
          peers.push({ browser, session, active: true });
        } catch (e) { targetFail(`${browser}-open`, e.message.replace(/\s+/g, ' ').trim(), null, false, browser); }
      }
      if (!peers.length) return;
      try { W = await open({ host: 'web', browser: 'chrome', app: t.app, ...facts, url: t.urls ? ws.url : js.url, ...parity, ...storageFor(reference) }); }
      catch (e) { return fail(`${reference}-open`, e.message.replace(/\s+/g, ' ').trim()); }
    } else {
      try { W = await open({ host: 'web', browser: 'chrome', app: t.app, ...facts, ...scaled, ...(t.contract ? { webDist: t.wasm, plan: t.plan } : { url: ws.url }) , mediaClock: 'frozen', ...storageFor(reference) }); }
      catch (e) { return fail(`${reference}-open`, e.message.split('\n')[0]); }
      try { J = await open({ host: 'web', browser: 'chrome', app: t.app, ...facts, ...scaled, url: js.url , mediaClock: 'frozen', ...storageFor(other) }); }
      catch (e) { return fail(`${other}-open`, e.message.split('\n')[0]); }
    }
    if (!crossBrowser) peers = [{ browser: 'js', session: J, active: true }];
    const compare = async step => {
      const state = once(() => W.state()), tree = once(() => comparisonTree(W)), layout = once(() => comparisonLayout(W, !!crossBrowser));
      const slug = step.replace(/[^a-z0-9]+/gi, '-');
      const screenshot = once(() => W.screenshot(resolve(dir, `${slug}-${reference}.png`), false, undefined, true));
      let referenceTree;
      await eachPeer(`${step} compare`, async () => { referenceTree = await comparePeer(step, state, tree, layout, screenshot); });
      return referenceTree;
    };
    const comparePeer = async (step, state, tree, layout, screenshot) => {
      let st = 0;
      driveAt = `${step} state`;
      const [sw, sj] = await pair(async () => structuredClone(await state()), () => J.state().catch(e => ({ error: e.message })));
      // A write's id orders it within one runtime; each numbers them apart (the Linux host's too), so the mutations and states compare.
      const plainWrites = s => { if (s?.writes) s.writes = s.writes.map(w => ({ mutation: w.mutation, landed: w.landed })); };
      plainWrites(sw); plainWrites(sj);
      normalizeBackground(sw); normalizeBackground(sj);
      addSession(sw); addSession(sj);
      if (sj.error) { fail(step, `state: ${other} ${sj.error}`); st++; }
      else if (crossBrowser) {
        const o = []; for (const k of [...stateKeys, 'session']) diffJSONFields(sw[k], sj[k], k, o, other, reference);
        o.forEach(x => fail(step, x.what, x.field)); st += o.length;
      } else { const o = []; for (const k of [...stateKeys, 'session']) diffJSON(sw[k], sj[k], k, o, other, reference); o.forEach(x => differ(step, 'state ' + x)); st += o.length; }
      driveAt = `${step} tree`;
      const [tw, tj] = await pair(tree, () => comparisonTree(J));
      const o2 = diffLists(norm(tw), norm(tj), 'tree', other, reference); o2.forEach((x, i) => differ(step, x, crossBrowser ? `tree.${i}` : null)); st += o2.length;
      ;
      driveAt = `${step} layout`;
      const [[lw, documentW], [lj, documentJ]] = await pair(
        layout,
        () => comparisonLayout(J, !!crossBrowser),
      );
      const o3 = diffLayout(lw, lj, tw, tj, !!crossBrowser, reference, other, documentW, documentJ); o3.forEach(x => differ(step, x.what, crossBrowser ? x.field : null)); st += o3.length;
      if (crossBrowser) {
        const info = report.targets[t.name];
        info.maxLayoutDelta = Math.max(info.maxLayoutDelta ?? 0, o3.maxDelta);
        (info.browsers ??= {})[other] = { maxLayoutDelta: Math.max(info.browsers?.[other]?.maxLayoutDelta ?? 0, o3.maxDelta) };
      }
      ;
      // Paint facts are part of parity even when boxes happen not to overlap.
      if (!crossBrowser) {
        const paint = `Array.from(document.querySelectorAll('#exact-root > *, [data-testid="runtime"]'), e => { const s = getComputedStyle(e), d = e.style; return [e.dataset.testid ?? '$root', s.isolation, s.position, d.gridTemplateColumns, d.gridTemplateRows, d.gridColumn, d.gridRow, d.gridAutoFlow, d.justifyItems]; })`;
        const [fw, fj] = await pair(() => W.carrier.evaluate(paint), () => J.carrier.evaluate(paint));
        const op = []; diffJSON(fw, fj, 'paint', op); op.forEach(x => differ(step, x)); st += op.length;
      }
      // Cross-browser pictures are never compared (each engine rasterizes text its own way): both are kept only as
      // evidence for a checkpoint that differed
      if (crossBrowser && st === 0) {
        recordStep({ target: t.name, step, differences: st, maxLayoutDelta: o3.maxDelta });
        return tw;
      }
      driveAt = `${step} screenshot`;
      const slug = step.replace(/[^a-z0-9]+/gi, '-');
      const [pw, pj] = [resolve(dir, `${slug}-${reference}.png`), resolve(dir, `${slug}-${other}.png`)];
      // Chrome picks how an `auto` image is filtered per raster (a lower quality while it judges the layer
      // busy, a higher one later, on its own clock). Each page reports every image's computed value, which
      // must agree; the `auto` ones are pinned to nearest-neighbour for the capture and restored after it
      // (`crisp-edges` and `pixelated` are already one filter).
      const still = `(() => { const pinned = window.__conformStill = [], modes = [];
        for (const image of document.images) {
          const mode = getComputedStyle(image).imageRendering; modes.push(mode);
          if (mode !== 'auto') continue;
          pinned.push([image, image.getAttribute('style')]);
          image.style.setProperty('image-rendering', 'pixelated', 'important');
        }
        return new Promise(r => requestAnimationFrame(() => requestAnimationFrame(() => r(modes)))); })()`;
      const unpin = `for (const [image, attribute] of window.__conformStill ?? []) {
        if (attribute === null) image.removeAttribute('style'); else image.setAttribute('style', attribute);
      } delete window.__conformStill;`;
      const [mw, mj] = await pair(() => W.carrier?.evaluate(still).catch(() => null), () => J.carrier?.evaluate(still).catch(() => null));
      if (Array.isArray(mw) && Array.isArray(mj) && JSON.stringify(mw) !== JSON.stringify(mj)) {
        differ(step, `image-rendering: ${reference} ${JSON.stringify(mw)} ${other} ${JSON.stringify(mj)}`); st++;
      }
      try {
        // Each picture is the clock's, a transition where it stands, as a film's frame is (a plain
        // screenshot shows one where it ends, LLP 1116.003 D8, which the wasm target's does not).
        if (crossBrowser) {
          // Preserve the other engine's picture even when Chrome's oracle
          // cannot capture (for example a broken GPU process on Linux).
          for (const [session, path, label] of [[J, pj, other], [W, pw, reference]]) {
            try { if (session === W) await screenshot(); else await session.screenshot(path, false, undefined, true); }
            catch (error) { fail(step, `${label} screenshot: ${error.message.split('\n')[0]}`); st++; }
          }
        } else await pair(screenshot, () => J.screenshot(pj, false, undefined, true));
      } finally {
        await pair(() => W.carrier?.evaluate(unpin).catch(() => {}), () => J.carrier?.evaluate(unpin).catch(() => {}));
      }
      // A playing video's frames and controls are the browser's clock, not the runner's.
      if (!crossBrowser) {
        const share = diffPng(pw, pj, resolve(dir, `${slug}-side-by-side.png`), lw.nodes.filter(n => n.type === 'Video'));
        if (share > 0.002) { differ(step, `screenshot: ${(share * 100).toFixed(2)}% of pixels differ (${slug}-side-by-side.png)`); st++; }
      }
      recordStep({ target: t.name, step, differences: st, ...(crossBrowser ? { maxLayoutDelta: o3.maxDelta } : {}) });
      return tw;
    };
    // A scripted scenario (`conformance/<app>.steps`): one agent operation
    // a line — `resize <width>x<height>`, `tap <target>`, `type <target> <text…>`, `key <target> <name>`, `clock <+ms|settle>`,
    // `back` (the browser's history), `wheel <target> <dy> [dx]`, `into
    // <list> <key> [block]` (a virtualized list's row by key), `drag
    // <target> <dx> <dy> [ms]` (a finger: down, a move over ms of real time,
    // up; a pan or a swipe; `… hold <ms>` holds before the lift, an
    // autoscrolling drag), `drag <target> to <target> [ms]` (it ends on the
    // other node's middle, LLP 1094 D12), `pinch <target> <scale>` (two fingers), `down
    // <target>`, `move <dx> <dy> [ms]` and `up` (a held contact: press feedback), `prefer <fact>
    // <value> …` (the device facts: media, page, the fold — LLP 1078 D9's
    // parity, Chromium's own segments on both pages and the kernel's on
    // Linux), `mediasession <target> <action> [seconds]` (the platform's
    // media session action, LLP 1098 D10), `reload` — each compared after both settle.
    const script = resolve(here, 'conformance', `${t.urls ? t.app : t.name.replace(/^synthetic-/, '')}.steps`);
    // A page whose settle still owes a list's reader a scroll event is compared too soon: that fails the step.
    // One clock operation on every target: answered, or refused alike with `Poisoned` (a poisoned runner refuses
    // every forward advance), which is recorded as the step and passed; anything else fails it (conform-steps.mjs).
    const clockAll = async (step, arg, linuxStep) => {
      driveAt = step === `clock ${arg}` ? step : `${step} clock ${arg}`;
      const clock = once(() => W.clock(arg)), results = [];
      await eachPeer(driveAt, async () => {
        const v = await clockOnAll(arg, [[reference, { clock }], [other, J]], null, pair);
        if (v.failure) throw new Error(`clock ${arg}: ${v.failure}`);
        if (v.refused) recordStep({ target: t.name, step: step === `clock ${arg}` ? step : `${step}: clock ${arg}`, refused: `${v.refused} on ${v.compared.join(', ')}`, differences: 0 });
        results.push([other, v]);
      });
      return results;
    };
    const settle = async step => {
      const results = await clockAll(step, 'settle', 'settle');
      for (const [browser, { answered }] of results) for (const [side, r] of [[reference, answered?.[0]], [browser, answered?.[1]]]) {
        if (r?.reason === 'scroll-event') targetFail(step, `${side}: clock settle was not settled: a list's reader's scroll event still owed or still running`, null, false, crossBrowser ? browser : null);
      }
    };
    driveAt = 'boot settle';
    await settle('boot');
    // Each step's bound refusals, on every target (the journals read from here on).
    const bounds = async step => {
      const read = once(() => journal(W));
      await eachPeer(`${step} journal`, async () => {
        const [{ bounds: rw, sounds: sw, storage: dw }, { bounds: rj, sounds: sj, storage: dj }] = await pair(read, () => journal(J));
        const say = r => r.join(' | ') || '—';
        if (say(rw) !== say(rj)) differ(step, `bound refusals: ${reference} «${say(rw)}» ${other} «${say(rj)}»`);
        if (say(sw) !== say(sj)) differ(step, `sound lines: ${reference} «${say(sw).slice(-400)}» ${other} «${say(sj).slice(-400)}»`);
        if (storageParity && say(dw) !== say(dj)) differ(step, `storage lines: ${reference} «${say(dw)}» ${other} «${say(dj)}»`);
        ;
      });
    };
    await bounds('boot');
    let tree = await compare('boot');
    // Once only the reference took a step, the two pages differ by that step:
    // later compares would report its consequences, not new differences.
    if (existsSync(script)) for (const line of readFileSync(script, 'utf8').split('\n').map(l => l.trim()).filter(l => l && !l.startsWith('#'))) {
      if (diverged) break;
      let step;
      try { step = parseStep(line, { hoverWheel: !!crossBrowser }); } catch (e) { fail(line, e.message); continue; }
      const { op, mustRefuse, run } = step;
      // Playwright cannot make trusted phased touches in Firefox/WebKit.
      // Skip before resolving a target or touching either page; the carrier's
      // named, side-effect-free refusals are exercised by agent.test.mjs.
      if (crossBrowser && ['drag', 'down', 'move', 'up', 'pinch'].includes(op)) {
        await eachPeer(line, async () => recordStep({ target: t.name, step: line, skipped: `${other}: ${op} unsupported: Playwright cannot produce trusted phased touches; synthetic dispatchEvent input is not equal input` }));
        continue;
      }
      // Every executor restarts on its store, after the storage it still owes, as an authored test's `reload`
      // waits for it (LLP 1097 D9); what the restart kept and what it reset are then compared.
      if (op === 'reload') {
        driveAt = line;
        try { await reloadWeb(W); } catch (e) { fail(line, e.message.split('\n')[0]); diverged = true; break; }
        await eachPeer(line, () => reloadWeb(J));
        ;
        await settle(line);
        await bounds(line);
        tree = await compare(line);
        continue;
      }
      // A clock step the wasm runner refuses (a timer's or a `then`'s refusal
      // stops the advance at its time) is refused by the others too, then compared.
      let refused = null;
      // An unmarked scripted step other than `clock` that the reference cannot take is a failure, not a skip.
      try { await run(W); } catch (e) { if (e.malformed === true) { fail(line, e.message); continue; } if (!mustRefuse && op !== 'clock') { fail(line, `${reference}: ${e.message.split('\n')[0]}`); continue; } refused = e.message.split('\n')[0]; }
      const answered = who => { if (mustRefuse) fail(line, `${who}: answered where refusal was required`); else if (refused !== null) fail(line, `${who}: answered where ${reference} refused (${refused})`); };
      if (mustRefuse && refused === null) answered(reference);
      await eachPeer(line, async peer => {
        let jsRefused = null;
        try { await run(J); } catch (e) { if (e.malformed === true) { fail(line, e.message); peer.active = false; return; } jsRefused = e.message.split('\n')[0]; }
        if (!mustRefuse && jsRefused !== null && refused === null) { fail(line, `${other}: ${jsRefused}`); peer.active = false; return; }
        if (jsRefused === null) answered(other);
        if ((refused === null) !== (jsRefused === null)) { peer.active = false; return; }
        if (mustRefuse && refused !== null && jsRefused !== null && refused !== jsRefused) fail(line, `refusal: ${reference} «${refused}» ${other} «${jsRefused}»`);
      });
      if (diverged) break;
      // A page-only operation a page took ends the Linux comparison. If both
      // pages refused, neither moved: Linux skips a page-only operation and
      // comparison continues. If Linux takes a step both pages refused as marked,
      // it fails the step and ends the comparison.
      ;
      await settle(line);
      await bounds(line);
      tree = await compare(line);
    }
    const tapped = new Set();
    for (let i = 0; i < maxSteps && !diverged; i++) {
      const next = tree.nodes.find(n => (n.handlers ?? []).includes('press') && n.props?.testId && !tapped.has(n.props.testId));
      if (!next) break;
      const id = next.props.testId; tapped.add(id);
      let ok = true;
      try { await W.tap(id); } catch (e) { ok = false; referenceTapRefused({ target: t.name, step: `tap ${id}`, why: `${reference}: ${e.message.split('\n')[0]}`, crossBrowser, fail, report: { steps: { push: recordStep } } }); }
      if (!ok) continue;
      await eachPeer(`tap ${id}`, async peer => {
        try { await J.tap(id); } catch (e) { fail(`tap ${id}`, `${other}: ${e.message.split('\n')[0]}`); peer.active = false; }
      });
      if (diverged) break;
      ;
      // What the press sent lands on both first (a fetch races the compare otherwise).
      await settle(`tap ${id}`);
      await bounds(`tap ${id}`);
      tree = await compare(`tap ${id}`);
    }
    if (!diverged) {
      await clockAll('clock +60000', '+60000', 'clock +60000');
      await compare('clock +60000');
    }
  } catch (e) {
    fail(driveAt, e.stack?.split('\n').slice(0, 2).join(' ') ?? String(e));
  } finally {
    await W?.close?.();
    for (const peer of peers) await peer.session.close?.();
    if (!peers.length) await J?.close?.();
    ws.close(); js.close();
  }
  // The app's own tests on each executor.
  const tests = resolve(root, 'apps', t.app, 'app.test.contract');
  if (!t.contract && !t.urls && existsSync(tests)) {
    const run = (url, browser = 'chrome', host = 'web') => new Promise(ok => {
      const child = spawn('bun', ['tools/browser/test.mjs', host, ...(host === 'web' ? ['--browser', browser, '--url', url] : []), '--app', t.app, '--test', tests], { cwd: root, stdio: ['ignore', 'pipe', 'pipe'] });
      let output = ''; child.stdout.on('data', d => { output += d; }); child.stderr.on('data', d => { output += d; });
      child.on('error', error => ok({ output: output + error.message, status: 127 })); child.on('exit', status => ok({ output, status: status ?? 128 }));
    });
    const [w2, j2] = await Promise.all([serve(crossBrowser ? t.dist : t.wasm), serve(t.dist)]);
    const browsers = crossBrowser ? readyBrowsers : ['chrome'];
    const [rw, ...results] = await Promise.all([run(w2.url), ...browsers.map(browser => run(j2.url, browser))]);
    w2.close(); j2.close();
    const lines = s => s.split('\n').filter(l => l.startsWith('test '));
    const lw = lines(rw.output);
    report.targets[t.name].tests = { [reference]: rw.output.trim().split('\n').at(-1) };
    const recordTests = (result, label) => {
      if (result.status === 0) return;
      const details = failedTests(result.output);
      if (details.length) for (const detail of details) fail('tests', `${label} ${detail}`);
      else fail('tests', `${label} app.test.contract exited ${result.status}: ${result.output.trim().split('\n').slice(-12).map(line => line.trim()).filter(Boolean).join(' | ')}`);
    };
    for (const [i, browser] of browsers.entries()) {
      current = { browser: crossBrowser ? browser : 'js' };
      const rj = results[i], other = current.browser;
      report.targets[t.name].tests[other] = rj.output.trim().split('\n').at(-1);
      recordTests(rw, reference);
      recordTests(rj, other);
      diffLists(lw, lines(rj.output), 'app.test.contract', other, reference).forEach(x => fail('tests', x));
    }
    current = null;
    ;
  }
}

// ---------------------------------------------------------------- activation (LLP 1071 D6)
// A served page as a reader opens it (no `?agent`, no input): first paint
// runs no module script; `eager` (undeclared) preloads the entry from the
// head and adopts after the first paint, `idle` after `load`; an
// `interaction` page fetches no script until a press, which it replays.
async function activation(t, report, fail, url, browser) {
  const step = `${crossBrowser ? `${browser} ` : ''}activation ${url}`;
  let S, early = null;
  try {
    S = await open({ host: 'web', browser, app: t.app, url });
    const ev = S.carrier.evaluate, page = new URL(url);
    page.searchParams.delete('agent');
    await ev(`location.href = ${JSON.stringify(page.href)}`).catch(() => {});
    const read = () => ev(`(() => { const c = document.querySelector('script[type="application/vnd.exact.checkpoint"]'), r = document.getElementById('exact-root');
      return c && document.readyState === 'complete' && !/[?&]agent=/.test(location.search) ? { policy: c.dataset.activate, boot: r?.dataset.bootMs == null ? null : Number(r.dataset.bootMs),
        paint: performance.getEntriesByType('paint')[0]?.startTime ?? null, load: performance.getEntriesByType('navigation')[0]?.loadEventStart ?? null,
        modules: document.querySelectorAll('script[type=module]').length, preload: !!document.head.querySelector('link[rel=modulepreload][href="./app.js"]'),
        fetched: performance.getEntriesByType('resource').filter(e => e.initiatorType !== 'fetch' && e.name.endsWith('.js')).length,
        adopted: (globalThis.exact?.journal ?? []).some(l => l.endsWith('adopted the document')) } : null; })()`).catch(() => null);
    const until = async (ok, ms) => { const end = Date.now() + ms; let r; while (!(r = await read()) || !ok(r)) { if (Date.now() > end) return r; await new Promise(z => setTimeout(z, 50)); } return r; };
    let r = await until(() => true, 10000);
    if (!r) return fail(step, 'the page never loaded');
    const out = [];
    if (r.modules) out.push(`${r.modules} module script(s) in the page: first paint must run none`);
    if (r.policy === 'interaction') {
      await new Promise(z => setTimeout(z, 1000));
      r = await read();
      if (r.boot != null || r.fetched) out.push(`interaction: runtime up (${r.boot}) or ${r.fetched} script(s) fetched before any input`);
      if (r.preload) out.push('interaction: the head preloads the entry');
      // early.contract's controls, edited as a reader would (the script
      // loads at the first); else the first press.
      early = await ev(`(() => { const q = id => document.querySelector('[data-testid="' + id + '"]');
        if (!q('early-state')) return document.querySelector('[data-exact-on~=press]:not(a)')?.click(), null;
        q('early-a').click(); q('early-b').click();
        const w = q('early-words'), p = q('early-pick');
        w.value = 'early'; for (const k of ['input', 'change']) w.dispatchEvent(new Event(k, { bubbles: true }));
        p.value = 'two'; for (const k of ['input', 'change']) p.dispatchEvent(new Event(k, { bubbles: true }));
        return 'on on early two'; })()`);
    } else if (!r.preload) out.push(`${r.policy}: the head does not preload ./app.js`);
    r = await until(x => x.boot != null, 10000);
    if (r.boot == null) out.push(`${r.policy}: the runtime never came up${r.policy === 'interaction' ? ' after a press' : ' without input'}`);
    else {
      if (!r.adopted) out.push(`${r.policy}: the document was built afresh, not adopted`);
      if (r.paint == null || r.boot < r.paint) out.push(`${r.policy}: runtime up at ${r.boot} ms, before first paint (${r.paint})`);
      if (r.policy === 'idle' && r.boot < r.load) out.push(`idle: runtime up at ${r.boot} ms, before load (${r.load})`);
      if (early) {
        await new Promise(z => setTimeout(z, 300));
        const got = await ev(`(() => { const q = id => document.querySelector('[data-testid="' + id + '"]');
          return [q('early-state').textContent, q('early-a').checked, q('early-b').checked, q('early-words').value, q('early-pick').value].join('|'); })()`);
        const want = `${early}|true|true|early|two`;
        if (got !== want) out.push(`early edits: ${got}, not ${want} (state|boxes|text|select)`);
      }
    }
    out.forEach(x => fail(step, x));
    report.steps.push({ target: t.name, step, ...(crossBrowser ? { browser } : {}), policy: r.policy, paint: r.paint, boot: r.boot, differences: out.length });
  } catch (e) {
    fail(step, e.message.split('\n')[0]);
  } finally {
    await S?.close?.();
  }
}

// ---------------------------------------------------------------- the boot document (LLP 1048.005)
// A route with `paint=boot`, served by its data app's render entry: the
// reader presses a button and types in a field on the boot document, before
// the settled page arrives (a pass-through holds everything after the boot
// document for HOLD ms); once the runtime has adopted the settled page,
// state holds both, the field its text, and the page one root.
if (argv.includes('--linux')) throw new Error('The browser driver has no native host; use the wasm browser reference with --wasm-root.');
const linuxRef = false;

// ---------------------------------------------------------------- the run
const report = { at: new Date().toISOString(), targets: {}, steps: [], failures: [], known: [], wheelInput: crossBrowser ? 'hover then wheel on both pages' : 'wheel' };
const readyBrowsers = [];
for (const browser of crossBrowsers) {
  try { await probePlaywrightBrowser(browser); readyBrowsers.push(browser); }
  catch (error) {
    report.failures.push({ target: 'engine', step: 'launch', ...(crossBrowsers.length > 1 ? { browser } : {}), what: error.message.replace(/\s+/g, ' ').trim() });
  }
}
const engineReady = !crossBrowser || readyBrowsers.length > 0;
// `--urls <app> <a> <b>`: two served pages of one app, compared the same way
// (a fresh JavaScript render against an adopted one, one renderer against another).
const urls = argv.indexOf('--urls');
const sdir = resolve(here, 'conformance');
// A named target that is a fixture here — `conformance/<name>.contract`, or a
// directory holding `app.contract` — is a synthetic plan, not an app:
// `conform.mjs segments --linux` drives contract/corpus/segments.contract
// (its link) on the data app's wasm root (LLP 1078 D9).
const fixtureFile = n => existsSync(resolve(sdir, n, 'app.contract')) ? `${n}/app.contract` : lstatSync(resolve(sdir, `${n}.contract`), { throwIfNoEntry: false }) ? `${n}.contract` : null;
const fixtures = urls >= 0 ? [] : named.filter(n => fixtureFile(n));
const apps = urls >= 0 || only ? [] : named.length ? named.filter(n => !fixtureFile(n)) : readdirSync(resolve(root, 'apps')).filter(a => existsSync(resolve(root, 'apps', a, 'app.contract')));
// A plan with its own files (`strings/`) is a directory holding `app.contract`.
// A fixture linked from contract/corpus (segments.contract) is skipped while the link dangles — unless named.
const dangling = f => !existsSync(resolve(sdir, f));
const synthetic = [...new Set([...(argv.includes('--synthetic') ? readdirSync(sdir).flatMap(f => f.endsWith('.contract') ? (dangling(f) ? [] : [f]) : existsSync(resolve(sdir, f, 'app.contract')) ? [`${f}/app.contract`] : []).filter(f => !only || (f.endsWith('/app.contract') ? dirname(f) : basename(f, '.contract')) === only) : []), ...fixtures.map(fixtureFile)])]
  .map(f => ({ f, data: dangling(f) ? 'caltrain' : /^\/\/ data: (\S+)/m.exec(readFileSync(resolve(sdir, f), 'utf8'))?.[1] ?? 'caltrain' }));
const planFixtures = synthetic;
if (argv.includes('--build') && engineReady) mkdirSync(wasmRoot, { recursive: true });
if (argv.includes('--build') && engineReady) for (const a of new Set([...apps, ...planFixtures.map(s => s.data)])) {
  const direct = crossBrowser && existsSync(resolve(root, 'apps', a, 'app.ts'));
  if (direct) mkdirSync(resolve(wasmRoot, a), { recursive: true });
  // Asynchronously, as a build's render may fetch through the proxy this process serves
  const b = direct
    ? await spawned('cargo', ['run', '-q', '-p', 'contract', '--', 'build', resolve(root, 'apps', a, 'app.contract'), '-o', resolve(wasmRoot, a, 'app.plan')], { cwd: root, encoding: 'utf8', maxBuffer: 64 << 20 })
    : await spawned('bun', ['host/web/build.mjs', `${a}-web`, '--wasm'], {
      cwd: root,
      encoding: 'utf8',
      maxBuffer: 64 << 20,
      env: {
        ...process.env,
        ...(synthetic.some(s => s.data === a) ? { EXACT_WEB_LINK: 'all' } : {}),
        EXACT_WEB_DIST: resolve(wasmRoot, a),
      },
    });
  if (b.status !== 0) report.failures.push({ target: a, step: direct ? 'plan-build' : 'wasm-build', what: b.stderr.trim().split('\n').slice(-3).join(' ').slice(0, 300) });
}
const targets = apps.map(a => ({ name: a, app: a, wasm: resolve(wasmRoot, a) }));
if (urls >= 0) targets.push({ name: `${argv[urls + 1]}-${options['--label']}`, app: argv[urls + 1], urls: [argv[urls + 2], argv[urls + 3]] });
if (planFixtures.length && engineReady) {
  // The compiler is built once, as `cargo run` builds it, and run directly
  // for each fixture: a `cargo run` per fixture repeats Cargo's freshness check.
  const compiler = spawnSync('cargo', ['build', '-q', '-p', 'contract', '--bin', 'contract'], { cwd: root, encoding: 'utf8' });
  const contractBin = compiler.status === 0 ? tool(root, 'contract') : null;
  for (const { f, data } of planFixtures) {
    const name = 'synthetic-' + (f.endsWith('/app.contract') ? dirname(f) : basename(f, '.contract')), contract = resolve(sdir, f), plan = resolve(out, name + '.plan');
    if (dangling(f)) { report.failures.push({ target: name, step: 'fixture', what: `${f} links ${readlinkSync(contract)}, which this tree lacks` }); continue; }
    const c = compiler.status === 0 ? spawnSync(contractBin, ['build', contract, '-o', plan], { cwd: root, encoding: 'utf8' }) : compiler;
    if (c.status !== 0) { report.failures.push({ target: name, step: 'contract-build', what: c.stderr.trim().slice(0, 300) }); continue; }
    // Synthetic plans ask their data app's sources (Caltrain's stations, nearest, search): its wasm links them.
    targets.push({ name, app: data, wasm: realpathSync(resolve(wasmRoot, data)), contract, plan });
  }
}
// Several targets at once, one queue: `next` is read and advanced with no
// await between, and each target's failures are its own entries.
const jobs = Number(options['--jobs']);
if (!Number.isInteger(jobs) || jobs < 1) {
  console.error(`conform: --jobs takes a positive whole number, not "${options['--jobs']}"`);
  process.exit(2);
}
const queue = engineReady ? targets : [];
// A run that compares nothing fails rather than passing: no app named, built or matched by --only
if (engineReady && !targets.length) report.failures.push({ target: 'harness', step: 'targets', what: 'no app or fixture to compare: name one, build with --build, or check --only' });
let next = 0;
// Keep each worker's Firefox or WebKit between its targets, with a fresh context for each
const closeBrowsers = crossBrowser ? poolBrowsers() : async () => {};
try {
  await Promise.all(Array.from({ length: Math.min(jobs, queue.length) }, async () => {
    while (next < queue.length) {
      const t = queue[next++];
      try { await target(t, report); } catch (e) { report.failures.push({ target: t.name, step: 'harness', what: String(e.stack ?? e).slice(0, 300) }); }
      const mine = report.failures.filter(f => f.target === t.name), held = !crossBrowser && Object.hasOwn(WASM_UNBOUND, t.name) ? mine.filter(f => f.difference).length : 0;
      process.stderr.write(`${t.name}: ${mine.length - held} failures${held ? `, ${held} wasm-vs-JS differences to be marked (${WASM_UNBOUND[t.name]})` : ''}\n`);
    }
  }));
} finally {
  closeFilesystemReader();
  await closeBrowsers();
  await net.close();
}
report.net = { answered: [...new Set(net.answered)].sort(), unanswered: net.unanswered, tunnels: [...new Set(net.tunnels)].sort(), aborted: net.aborted, browser: [...new Set(net.browser)].sort() };
for (const request of net.unanswered) report.failures.push({ target: 'net', step: 'unanswered', what: `${request}: no generated answer in conformance/net.mjs` });
// WASM_UNBOUND's targets: their wasm-vs-JS differences recorded and counted under the marker, not failures (conform-marked.mjs)
if (!crossBrowser) markUnbound(report);
const marked = Object.entries(report.marked ?? {});
// The report lists targets in their order, whatever order they finished in.
const order = new Map(targets.map((t, i) => [t.name, i]));
const byOrder = (a, b) => (order.get(a.target) ?? -1) - (order.get(b.target) ?? -1);
report.failures.sort(byOrder);
report.steps.sort(byOrder);
writeFileSync(resolve(out, 'report.json'), JSON.stringify(report, null, 1));
const byTarget = {};
for (const f of report.failures) (byTarget[f.target] ??= []).push(f);
const testsHeading = crossBrowser ? `app tests (Chrome / ${crossBrowser})` : `app tests (wasm / js${linuxRef ? ' / linux' : ''})`;
const lines = [`# JS target ${crossBrowser ? `cross-browser conformance (Chrome / ${crossBrowser})` : 'conformance'} — ${report.at}`, '', `| target | JS build | steps compared | steps equal | failures | ${testsHeading} |${crossBrowser ? ' max box delta |' : ''}${linuxRef ? ' Linux reference (equal / compared) |' : ''}`, `|---|---|---|---|---|---|${crossBrowser ? '---|' : ''}${linuxRef ? '---|' : ''}`];
const rows = targets.flatMap(t => (crossBrowsers.length > 1 ? crossBrowsers : [crossBrowser]).map(browser => ({ t, browser })));
for (const { t, browser } of rows) {
  const mine = report.steps.filter(x => x.target === t.name && (!x.browser || x.browser === browser || x.browser === 'chrome')), s = mine.filter(x => x.differences != null && !x.reference), info = report.targets[t.name] ?? {};
  const lx = mine.filter(x => x.reference === 'linux'), lskip = mine.find(x => x.step === 'linux' || x.linux === 'stopped');
  const lcell = (lskip && !lx.length ? lskip.skipped.replace(/^not compared on Linux: /, 'not compared: ') : `${lx.filter(x => x.differences === 0).length} / ${lx.length}${lskip ? ` (stopped at ${lskip.step})` : ''}`);
  const testCell = info.tests ? crossBrowser ? `${info.tests.chrome} / ${info.tests[browser] ?? '—'}` : `${info.tests.wasm} / ${info.tests.js}${linuxRef ? ` / ${info.tests.linux ?? '—'}` : ''}` : '—';
  lines.push(`| ${t.name}${crossBrowsers.length > 1 ? ` / ${browser}` : ''} | ${info.jsBuild === false ? 'refused' : info.jsBuild ? 'ok' : '—'} | ${s.length} | ${s.filter(x => x.differences === 0).length} | ${(byTarget[t.name] ?? []).filter(f => !f.browser || f.browser === browser || f.browser === 'chrome').length}${report.marked?.[t.name] ? ` (+${report.marked[t.name].differences} marked)` : ''} | ${testCell} |${crossBrowser ? ` ${(info.browsers?.[browser]?.maxLayoutDelta ?? 0).toFixed(3)} px |` : ''}${linuxRef ? ` ${lcell} |` : ''}`);
}
if (crossBrowser) lines.push('', 'Wheel input: hover then wheel on both pages.');
lines.push('', '## Failures', '');
for (const [t, fs] of Object.entries(byTarget)) { lines.push(`### ${t}`); for (const f of fs) lines.push(`- **${f.browser ? `${f.browser} / ` : ''}${f.step}** — ${f.what}`); lines.push(''); }
for (const reason of new Set(marked.map(([, m]) => m.reason))) {
  lines.push(`## Marked: ${reason}`, '', 'Interim : these wasm-vs-JS differences are recorded and counted, not failures; any other failure on these targets still fails.', '');
  for (const [t, m] of marked.filter(([, m]) => m.reason === reason)) {
    lines.push(`### ${t} — ${m.differences} difference${m.differences === 1 ? '' : 's'} over ${m.steps.length} step${m.steps.length === 1 ? '' : 's'}`);
    for (const l of m.lines.slice(0, 5)) lines.push(`- ${l.replace(/\s+/g, ' ').slice(0, 300)}`);
    if (m.lines.length > 5) lines.push(`- … ${m.lines.length - 5} more in report.json (\`marked.${t}\`)`);
    lines.push('');
  }
}
const refusals = report.steps.filter(x => x.refused);
if (refusals.length) {
  lines.push('## Clock refusals compared', '');
  for (const x of refusals) lines.push(`- **${x.browser ? `${x.browser} / ` : ''}${x.target} / ${x.step}** — refused: ${x.refused}`);
  lines.push('');
}
if (report.known.length) {
  lines.push('## Known engine differences', '');
  for (const item of report.known) lines.push(`- **${item.browser} / ${item.target} / ${item.step} / ${item.field}** — ${item.what}; ${item.reason}`);
  lines.push('');
}
writeFileSync(resolve(out, 'report.md'), lines.join('\n'));
console.log(lines.slice(0, rows.length + 4).join('\n'));
if (jsFrom) {
  const shared = Object.values(report.targets).filter(t => t.sharedFrom).length, builds = Object.values(report.targets).filter(t => t.jsBuild != null).length;
  console.log(`\nJS builds: ${shared} shared from ${jsFrom}, ${builds - shared} built here`);
}
for (const [t, m] of marked) console.log(`MARKED ${t}: ${m.differences} wasm-vs-JS differences over ${m.steps.length} steps, not failures: ${m.reason}`);
console.log(`\n${report.failures.length} failures across ${targets.length} targets${marked.length ? ` (${marked.reduce((n, [, m]) => n + m.differences, 0)} differences marked)` : ''}; ${resolve(out, 'report.md')}`);
if (argv.includes('--strict') && report.failures.length) {
  for (const f of report.failures) {
    const what = f.what.replace(/\s+/g, ' ').trim();
    console.log(`FAIL ${crossBrowser ? `${f.browser ?? crossBrowser} ` : ''}${f.target} ${f.step}: ${f.target === 'engine' && f.step === 'launch' ? what : what.slice(0, 200)}`);
  }
  process.exit(1);
}
process.exit(0);
