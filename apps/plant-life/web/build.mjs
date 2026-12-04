// Unified one-command playable Web build for Plant Life (Exact Contract UI + WASM 3D garden).
// Usage: bun apps/plant-life/web/build.mjs [--out <dir>] [--skip-wasm] [--serve] [--port <n>]

import { copyFileSync, cpSync, existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '../../..');
const args = process.argv.slice(2);
const opt = (flag, fallback = null) => {
  const i = args.indexOf(flag);
  return i >= 0 && args[i + 1] ? args[i + 1] : fallback;
};

const out = resolve(opt('--out', join(root, 'target/plant-life-web-dist')));
const skipWasm = args.includes('--skip-wasm');
const serve = args.includes('--serve');
const port = Number(opt('--port', '8088'));

mkdirSync(out, { recursive: true });

// 1. Build the Exact Contract UI bundle (`apps/plant-life/app.contract`) via `host/web-js`.
const uiBuild = Bun.spawnSync(
  [process.execPath, 'host/web-js/build.mjs', 'apps/plant-life', '--out', out],
  { cwd: root, stdio: ['inherit', 'inherit', 'inherit'] },
);
if (uiBuild.exitCode !== 0) {
  process.exit(uiBuild.exitCode ?? 1);
}

// 2. Build (or stage) the Plant Life WASM 3D world under `<out>/world/`.
if (!skipWasm) {
  const gameBuild = Bun.spawnSync(
    [process.execPath, 'game/fixtures/plant-life/build.mjs', '--development'],
    { cwd: root, stdio: ['inherit', 'inherit', 'inherit'] },
  );
  if (gameBuild.exitCode !== 0) {
    process.exit(gameBuild.exitCode ?? 1);
  }
  const wasmDist = resolve(root, 'game/fixtures/plant-life/web/dist');
  if (existsSync(wasmDist)) {
    cpSync(wasmDist, join(out, 'world'), { recursive: true });
  }
}

// 3. Stage `world-bridge.mjs` and emit `world-boot.mjs` connecting Plant Life WASM to Contract UI.
copyFileSync(join(here, 'world-bridge.mjs'), join(out, 'world-bridge.mjs'));

const worldBoot = `// Connects Plant Life WASM (./world/host.mjs or ./world/embed.mjs) to the
// compiled Exact Contract UI (exactSurface("world") + postMessage(cmd, "world")).
import { attachWorldBridge } from './world-bridge.mjs';

const COMMAND = 'plant-life.command';
const PAGE = 'plant-life.page';
const STYLE = 'plant-life.style';
const LOOK_COUNT = 4;

export function parseContractCommand(text, state) {
  const parts = String(text).trim().split(/\\s+/);
  const head = parts[0];
  const arg = Number(parts[1]);
  if (head === 'buy' && Number.isInteger(arg)) return { topic: COMMAND, value: { name: 'Buy', 0: arg } };
  if (head === 'hold' && Number.isInteger(arg)) return { topic: COMMAND, value: { name: 'Hold', 0: arg } };
  if (head === 'sell' && Number.isInteger(arg)) return { topic: COMMAND, value: { name: 'Sell', 0: arg } };
  if (head === 'compost' && Number.isInteger(arg)) return { topic: COMMAND, value: { name: 'Compost', 0: arg } };
  if (head === 'sell_all') return { topic: COMMAND, value: { name: 'SellAll' } };
  if (head === 'deliver') return { topic: COMMAND, value: { name: 'Deliver' } };
  if (head === 'expand') return { topic: COMMAND, value: { name: 'Expand' } };
  if (head === 'harvest_all') return { topic: COMMAND, value: { name: 'HarvestAll' } };
  if (head === 'away' && Number.isFinite(arg)) return { topic: COMMAND, value: { name: 'Away', 0: Math.round(arg * 60) } };
  if (head === 'page' && Number.isInteger(arg)) return { topic: PAGE, value: Math.max(0, arg) };
  if (head === 'look') {
    const cur = Number(state?.style?.look ?? 0);
    const next = parts[1] === 'next' ? (cur + 1) % LOOK_COUNT : (Number.isInteger(arg) ? arg : cur);
    return { topic: STYLE, value: { look: next, closeup: Boolean(state?.style?.closeup) } };
  }
  if (head === 'closeup') {
    return { topic: STYLE, value: { look: Number(state?.style?.look ?? 0), closeup: !state?.style?.closeup } };
  }
  if (['act', 'water', 'refill', 'feed', 'overview', 'smooth'].includes(head)) {
    return { action: head };
  }
  return null;
}

export function createHostMount(openFn) {
  return (canvas, options = {}) => {
    const state = {};
    let game = null;
    let closed = false;
    let seq = 0;
    const ready = Promise.resolve(
      openFn(canvas, {
        keyTarget: globalThis.window,
        onPublish(key, value) {
          if (closed) return;
          if (value === null) delete state[key];
          else state[key] = value;
          options.onRecord?.({ ...state }, ++seq);
        },
        onMessage(topic, value) {
          if (closed || topic !== 'plant-life.note') return;
          state.note = typeof value === 'string' ? value : (value?.what?.name ?? '');
          options.onRecord?.({ ...state }, ++seq);
        },
        onError: options.onError,
      }),
    ).then((opened) => {
      game = opened;
      return !closed;
    });
    return {
      ready,
      post(text) {
        if (closed || !game) return false;
        const parsed = parseContractCommand(text, state);
        if (!parsed) return false;
        if (parsed.action) {
          Promise.resolve(game.press(parsed.action)).then(() => game.release(parsed.action));
          return true;
        }
        game.send(parsed.topic, parsed.value);
        return true;
      },
      close() {
        closed = true;
        game?.close?.();
      },
    };
  };
}

if (typeof globalThis.document === 'object') {
  attachWorldBridge({
    name: 'world',
    mount(canvas, options) {
      let inner = null;
      const ready = import('./world/host.mjs')
        .then(({ open }) => {
          inner = createHostMount(open)(canvas, options);
          return inner.ready;
        })
        .catch((err) => {
          options.onError?.(err);
          return false;
        });
      return {
        ready,
        post: (text) => inner?.post(text) ?? false,
        close: () => inner?.close(),
      };
    },
  });
}
`;
writeFileSync(join(out, 'world-boot.mjs'), worldBoot);

// 4. Inject `<script type="module" src="./world-boot.mjs"></script>` before `app.js` in `index.html`.
const indexPath = join(out, 'index.html');
const html = readFileSync(indexPath, 'utf8');
if (!html.includes('world-boot.mjs')) {
  const injected = html.replace(
    /<script\s+type="module"\s+src="([^"]*app\.js)"/i,
    '<script type="module" src="./world-boot.mjs"></script><script type="module" src="$1"',
  );
  writeFileSync(indexPath, injected);
}

console.log(`Plant Life unified Web build ready at ${out}`);

if (serve) {
  const mime = (p) =>
    p.endsWith('.html')
      ? 'text/html; charset=utf-8'
      : p.endsWith('.js') || p.endsWith('.mjs')
        ? 'application/javascript; charset=utf-8'
        : p.endsWith('.css')
          ? 'text/css; charset=utf-8'
          : p.endsWith('.wasm')
            ? 'application/wasm'
            : p.endsWith('.json')
              ? 'application/json'
              : 'application/octet-stream';
  Bun.serve({
    port,
    fetch(req) {
      const url = new URL(req.url);
      const rel = url.pathname === '/' ? 'index.html' : url.pathname.replace(/^\/+/, '');
      const file = resolve(out, rel);
      if (!file.startsWith(out) || !existsSync(file)) {
        return new Response('Not found', { status: 404 });
      }
      return new Response(Bun.file(file), {
        headers: {
          'content-type': mime(file),
          'cross-origin-opener-policy': 'same-origin',
          'cross-origin-embedder-policy': 'require-corp',
        },
      });
    },
  });
  console.log(`Serving Plant Life (Contract UI + WASM) at http://127.0.0.1:${port}/`);
}
