import { describe, expect, test } from 'bun:test';
import { copyFileSync, existsSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { attachWorldBridge, formatHudRecord } from './world-bridge.mjs';

const ROOT = resolve(import.meta.dir, '../../..');

describe('Plant Life Web Contract UI <-> World Bridge', () => {
  test('host/web-js builds apps/plant-life/app.contract cleanly with 0 warnings and wires exactSurface + postMessage', async () => {
    const out = mkdtempSync(join(tmpdir(), 'plant-life-web-js-'));
    const prevExact = globalThis.exact;
    const prevDoc = globalThis.document;
    globalThis.exact = {};
    globalThis.document = { querySelectorAll: () => [], querySelector: () => null };

    try {
      // 1. Build apps/plant-life/app.contract via host/web-js.
      const res = Bun.spawnSync(
        [process.execPath, 'host/web-js/build.mjs', 'apps/plant-life', '--out', out],
        { cwd: ROOT, encoding: 'utf8' },
      );
      expect(res.exitCode).toBe(0);
      expect(res.stderr.toString()).toBe('');
      expect(res.stdout.toString()).toContain('0 warnings');
      expect(existsSync(join(out, 'app.js'))).toBe(true);
      expect(existsSync(join(out, 'index.html'))).toBe(true);

      // 2. Stage real host/web-js facts.js & commands.js with a minimal rt.js seam
      //    (same pattern as host/web-js/facts.test.mjs).
      const harnessDir = join(out, 'harness');
      Bun.spawnSync(['mkdir', '-p', harnessDir]);
      copyFileSync(resolve(ROOT, 'host/web-js/facts.js'), join(harnessDir, 'facts.js'));
      copyFileSync(resolve(ROOT, 'host/web-js/commands.js'), join(harnessDir, 'commands.js'));
      const { bundleHostModule } = await import(resolve(ROOT, 'host/web-js/glue.mjs'));
      writeFileSync(
        join(harnessDir, 'navigation.js'),
        await bundleHostModule(ROOT, 'navigation.js'),
      );
      writeFileSync(
        join(harnessDir, 'rt.js'),
        `export const data = {}, Sounds = {}, Resources = [], commits = [];
         export const commit = (f, why) => { commits.push(why); f(); return true; };
         export function R() {}
         export const Refusal = Error;
         export const Kept = kind => 'exact.' + kind + '.';
         export const say = () => {};`,
      );

      const { surfaces } = await import(join(harnessDir, 'facts.js'));
      const { postMessage } = await import(join(harnessDir, 'commands.js'));
      const { data } = await import(join(harnessDir, 'rt.js'));

      // Register the real host/web-js exactSurface("world") reader with Plant Life's fields.
      surfaces({
        hud: [
          'world',
          {
            coins: 'n',
            heldName: 's',
            heldCount: 'n',
            lookName: 's',
            shop: ['[]', { kind: 'n', name: 's', rarity: 's', price: 'n', owned: 'n' }],
          },
        ],
      });

      const readHud = () => data.reserved.exactSurface(null, null, 'hud');
      const posted = [];
      let closed = false;
      let emitRecord;
      let resolveReady;

      // Queue a pre-attach postMessage through real host/web-js commands.js.
      const sayLog = [];
      const sendPost = postMessage((m) => sayLog.push(m));
      sendPost('hold 0', 'world');

      const fakeCanvas = { tagName: 'CANVAS' };
      const bridge = attachWorldBridge({
        exact: globalThis.exact,
        options: { canvas: fakeCanvas },
        mount(canvas, opts) {
          expect(canvas).toBe(fakeCanvas);
          emitRecord = opts.onRecord;
          const ready = new Promise((r) => {
            resolveReady = r;
          });
          return {
            ready,
            post(text) {
              posted.push(text);
              return true;
            },
            close() {
              closed = true;
            },
          };
        },
      });

      // Simulate host/web-js mounting `<canvas surface=world()>`.
      globalThis.exact.gpu.surface(42, 'world', []);

      // Queue another postMessage before the world signals ready.
      sendPost('buy 0', 'world');
      expect(posted).toEqual([]);

      // World emits an embed.mjs publication map -> projected into exactSurface("world")!
      emitRecord(
        {
          status: { coins: 20, held: 0, seeds: [1], water: 3, water_max: 3, food: 0, food_max: 3 },
          catalogue: {
            crops: [{ name: 'Carrot', rarity: 0, price: 10, grow_s: 20 }],
            orders: [{ kind: 0, count: 3, bonus: 15 }],
          },
          style: { look: 1, closeup: false },
          shop: [{ kind: 0, price: 10, stock: 3, owned: 1, affordable: true, held: true }],
        },
        1,
      );

      expect(readHud()).toEqual([
        20,
        'Carrot',
        1,
        'Golden hour',
        [[0, 'Carrot', 'Common', 10, 1]],
      ]);

      // World becomes ready -> queued posts drain in exact FIFO order!
      resolveReady(true);
      await bridge.ready;
      expect(posted).toEqual(['hold 0', 'buy 0']);

      // Live postMessage after ready goes straight through immediately.
      sendPost('look next', 'world');
      expect(posted).toEqual(['hold 0', 'buy 0', 'look next']);

      // Unmounting canvas closes world handle and resets exactSurface("world") to zero.
      globalThis.exact.gpu.destroy(42);
      expect(closed).toBe(true);
      expect(readHud()).toEqual([0, '', 0, '', []]);
      expect(sayLog).toEqual([]);
    } finally {
      globalThis.exact = prevExact;
      globalThis.document = prevDoc;
      rmSync(out, { recursive: true, force: true });
    }
  });

  test('formatHudRecord passes flat Contract Hud records through untouched', () => {
    const flat = { coins: 120, shop: [{ kind: 0, name: 'Carrot' }] };
    expect(formatHudRecord(flat)).toBe(flat);
  });
});
