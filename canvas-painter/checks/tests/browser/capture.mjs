import { spawnSync } from "node:child_process";
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const VERSION = "158.0.8127.37";
const chrome = process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const version = spawnSync(chrome, ["--version"], { encoding: "utf8", timeout: 5000 });
if (version.status !== 0 || version.stdout?.trim().split(" ").at(-1) !== VERSION) {
  throw Error(`unqualified: set CHROME to Chrome ${VERSION}`);
}
if (process.argv.includes("--probe")) process.exit(0);

// The harness is imported only after the probe, so an error in it fails the run.
const { Recorder, Path2D: RecordedPath } = await import("../../../../canvas/recorder.js");
const { programs } = await import("./programs.mjs");

/** Run `program` on `ctx`. With `selected` null every call is issued and each
 * draw's compositing is noted in `draws`; otherwise only draw `selected` is
 * issued, opaque black and source-over, so its alpha is its coverage. `mode`
 * "clip" draws the clip alone over the whole bitmap; "shape" skips every
 * clip, at `scale` times the bitmap. Runs in the page and under the
 * recorder alike. */
function isolate(program, ctx, selected, mode, size, Path2D, tile, flush, draws, scale = 1) {
  const drawCalls = new Set([
    "fill", "stroke", "fillRect", "strokeRect", "clearRect",
    "fillText", "strokeText", "drawImage", "putImageData",
  ]);
  let index = 0;
  // At a finer scale the author's matrix is composed with the scale.
  const base = () => target => target.setTransform(scale, 0, 0, scale, 0, 0);
  const scaled = {
    setTransform: (target, v) => (...args) => {
      const m = args.length === 1 ? new DOMMatrix(args[0]) : new DOMMatrix(args);
      base()(target);
      return target.transform(m.a, m.b, m.c, m.d, m.e, m.f);
    },
    resetTransform: target => () => base()(target),
    reset: (target, v) => () => { v.apply(target); base()(target); },
  };
  if (scale !== 1) ctx.setTransform(scale, 0, 0, scale, 0, 0);
  const proxy = new Proxy(ctx, {
    get(target, key) {
      const v = Reflect.get(target, key, target);
      if (typeof v !== "function") return v;
      if (scale !== 1 && key in scaled) return scaled[key](target, v);
      if (mode === "shape" && key === "clip") return () => {};
      if (!drawCalls.has(key)) return v.bind(target);
      return (...args) => {
        const i = index++;
        if (selected === null) {
          const op = target.globalCompositeOperation;
          const style = key.startsWith("stroke") ? target.strokeStyle : target.fillStyle;
          const opaque = typeof style === "string" && /^#[0-9a-f]{6}$/.test(style) && target.globalAlpha === 1;
          // Where this draw covers a pixel fully, what was under it no longer shows.
          draws?.push({
            copy: key !== "clearRect" && op === "copy",
            obscures: key === "clearRect" || op === "copy"
              || (opaque && (op === "source-over" || op === "destination-out")),
          });
          return v.apply(target, args);
        }
        if (i !== selected) return;
        target.fillStyle = target.strokeStyle = "black";
        target.globalAlpha = 1;
        target.globalCompositeOperation = "source-over";
        target.shadowColor = "transparent";
        if (mode === "clip") {
          target.setTransform(scale, 0, 0, scale, 0, 0);
          return target.fillRect(0, 0, size, size);
        }
        return key === "clearRect" ? target.fillRect(...args) : v.apply(target, args);
      };
    },
    set(target, key, value) {
      return Reflect.set(target, key, value, target);
    },
  });
  new Function("ctx", "Path2D", "tile", "checking", "flush", program.body)(proxy, Path2D, tile, selected === null, flush);
}

function browserCapture(programs, size, isolate) {
  const FINE = 4;
  const canvas = (p3, scale = 1) => {
    const c = document.createElement("canvas");
    c.width = c.height = size * scale;
    return c.getContext("2d", { willReadFrequently: true, colorSpace: p3 ? "display-p3" : "srgb" });
  };
  const tile = new OffscreenCanvas(2, 2);
  tile.getContext("2d").fillRect(0, 0, 1, 1);
  const hex = bytes => Array.from(bytes, v => v.toString(16).padStart(2, "0")).join("");
  const alpha = data => data.filter((_, i) => i % 4 === 3);
  const output = [];
  for (const program of programs) {
    const real = canvas(program.p3);
    const draws = [];
    isolate(program, real, null, false, size, Path2D, tile, () => {}, draws);
    const pixels = real.getImageData(0, 0, size, size).data;
    const shapes = [];
    // The draw's coverage at the bitmap's scale, with its clip; and its shape
    // alone at a finer scale averaged down, whose rasterisation error is a
    // quarter (a clip multiplies coverage at the bitmap's own scale).
    const one = (i, clipOnly) => {
      const isolated = canvas(program.p3);
      isolate(program, isolated, i, clipOnly ? "clip" : "draw", size, Path2D, tile, () => {}, null);
      const coarse = alpha(isolated.getImageData(0, 0, size, size).data);
      let down = null;
      if (!clipOnly) {
        const fine = canvas(program.p3, FINE);
        isolate(program, fine, i, "shape", size, Path2D, tile, () => {}, null, FINE);
        const f = alpha(fine.getImageData(0, 0, size * FINE, size * FINE).data);
        down = new Uint8Array(size * size);
        for (let y = 0; y < size; y++) for (let x = 0; x < size; x++) {
          let sum = 0;
          for (let v = 0; v < FINE; v++) for (let u = 0; u < FINE; u++) sum += f[(y * FINE + v) * size * FINE + x * FINE + u];
          down[y * size + x] = Math.round(sum / (FINE * FINE));
        }
      }
      shapes.push({ draw: i, clip: clipOnly, alpha: coarse, fine: down });
      return coarse;
    };
    // Partial coverage still visible after the later draws composite over it.
    const partial = new Uint8Array(size * size);
    for (const [i, { copy, obscures }] of draws.entries()) {
      const shape = one(i, false);
      const clip = copy ? one(i, true) : null;
      const cover = clip ?? shape;
      if (obscures) cover.forEach((a, p) => { if (a === 255) partial[p] = 0; });
      for (const a of [shape, clip]) a?.forEach((v, p) => { if (v > 0 && v < 255) partial[p] = 1; });
    }
    output.push([program.name, hex(pixels), hex(partial),
      shapes.map(s => [s.draw, s.clip, hex(s.alpha), s.fine && hex(s.fine)])]);
  }
  if (window.devicePixelRatio !== 1) throw Error(`devicePixelRatio ${window.devicePixelRatio}`);
  return output;
}

const SIZE = 64;
const cases = programs(process.argv.includes("--thin"));
// Each call to `flush()` ends a callback; the lists between are one batch.
const record = (p3, body, selected = null, mode = "draw") => {
  const ctx = new Recorder();
  ctx._.env.p3 = Boolean(p3);
  ctx._.env.host = { image: () => [2, 2] };
  const batches = [];
  const flush = () => batches.push(ctx._.take().map(bytes => Buffer.from(bytes).toString("hex")));
  isolate({ body }, ctx, selected, mode, SIZE, RecordedPath, "tile", flush, null);
  flush();
  return batches;
};
const target = new URL("../../target/", import.meta.url).pathname;
mkdirSync(target, { recursive: true });
const dir = mkdtempSync(join(target, "canvas-oracle-"));
try {
  const page = join(dir, "index.html");
  const input = JSON.stringify(cases.map(({ name, body, p3 }) => ({ name, body, p3 }))).replaceAll("<", "\\u003c");
  writeFileSync(page, `<!doctype html><pre id="out"></pre><script>
    try {
      out.textContent = JSON.stringify({rows:(${browserCapture})(${input}, ${SIZE}, ${isolate})});
    } catch (error) { out.textContent = JSON.stringify({error:String(error)}); }
    </script>`);
  const browser = spawnSync(chrome, [
    "--headless", "--force-device-scale-factor=1", "--no-first-run",
    `--user-data-dir=${join(dir, "profile")}`, "--dump-dom", new URL(`file://${page}`).href,
  ], { encoding: "utf8", timeout: 120_000, maxBuffer: 256 * 1024 * 1024 });
  if (browser.status !== 0) throw Error(`browser capture failed: ${browser.error ?? browser.status}\n${browser.stderr.slice(-2000)}`);
  const encoded = browser.stdout.match(/<pre id="out">(.*?)<\/pre>/s)?.[1];
  if (!encoded) throw Error("browser did not publish its pixel record");
  const capture = JSON.parse(encoded.replaceAll("&lt;", "<").replaceAll("&gt;", ">").replaceAll("&amp;", "&"));
  if (capture.error) throw Error(capture.error);
  if (capture.rows.length !== cases.length) throw Error("browser lost cases");
  const rows = cases.map(({ name, body, seed, p3 }, i) => {
    const [browserName, pixels, edges, shapes] = capture.rows[i];
    if (browserName !== name) throw Error(`browser case order changed at ${i}`);
    const isolated = (code) => shapes.map(([draw, clip, alpha, fine]) => ({
      lists: record(p3, code, draw, clip ? "clip" : "draw"), alpha,
      fine: fine && { lists: record(p3, code, draw, "shape"), alpha: fine },
    }));
    return {
      name, pixels, edges,
      lists: record(p3, body),
      shapes: isolated(body),
      seed: seed === undefined ? null : { lists: record(p3, seed), shapes: isolated(seed) },
    };
  });
  console.log(JSON.stringify({ size: SIZE, version: VERSION, rows }));
} finally {
  rmSync(dir, { recursive: true, force: true });
}
