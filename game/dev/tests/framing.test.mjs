import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtemp, readFile, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { checkerBinary, resident, requestBytes } from '../checker.mjs';
import { Session } from '../session.mjs';
let root, binary;
beforeAll(async () => {
  root = await mkdtemp(join(tmpdir(), 'tune-frames-'));
  const child = Bun.spawn(['cargo', 'test', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-scene-text', '--lib', 'panel_descriptions_round_trip', '--quiet'], { env: { ...process.env, TUNE_DESCRIPTIONS: root }, stdout: 'ignore', stderr: 'inherit' });
  expect(await child.exited).toBe(0);
  binary = await checkerBinary();
}, 600_000);
afterAll(async () => { await rm(root, { recursive: true, force: true }); });

for (const fault of ['long', 'short', 'incomplete']) {
  test(`an open pipe with ${fault} byte counts is refused and replaced without losing texts`, async () => {
    const { LIGHT } = await import('./model.mjs');
    const dir = await mkdtemp(join(root, 'files-'));
    await writeFile(join(dir, 'light.scene'), LIGHT);
    let armed = false;
    let expire;
    const checker = resident(binary, {
      // Drive the production timeout callback without a clock bound on this test.
      schedule: callback => { expire = callback; return () => {}; },
      encode: request => {
        const bytes = requestBytes(request);
        if (!armed) return bytes;
        armed = false;
        const at = bytes.indexOf(10), header = bytes.subarray(0, at).toString().split(' ');
        const last = header.length - 1;
        header[last] = String(Number(header[last]) + (fault === 'short' ? -1 : 1));
        if (fault === 'incomplete') { queueMicrotask(() => expire()); return Buffer.from(header.join(' ') + '\n'); }
        return Buffer.concat([Buffer.from(header.join(' ') + '\n'), bytes.subarray(at + 1)]);
      },
    });
    const session = await new Session({ checker, description: join(root, 'light'), dir }).open();
    try {
      expect((await session.set('Light/clear/sun', '9', session.revision)).ok).toBe(true);
      const before = { text: new Map(session.text), base: new Map(session.base), view: new Map(session.view), revision: session.revision };
      armed = true;
      const refused = await session.save();
      expect(refused.ok).toBe(false);
      expect(refused.refused).toBe('checker');
      expect(refused.message).toContain(fault === 'incomplete' ? 'timeout' : 'frame');
      expect(session.checker.pid).not.toBe(checker.pid);
      expect(session.text).toEqual(before.text);
      expect(session.base).toEqual(before.base);
      expect(session.view).toEqual(before.view);
      expect(session.revision).toBe(before.revision);
      expect(await readFile(join(dir, 'light.scene'), 'utf8')).toBe(LIGHT);
      expect((await session.changed()).changed).toEqual([{ path: 'Light/clear/sun', was: '3', is: '9' }]);
      expect((await session.save()).ok).toBe(true);
    } finally { await checker.close(); await session.checker.close(); }
  }, 60_000);
}
