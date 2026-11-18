import { test, expect } from 'bun:test';
import { execFileSync, spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { requireRuntime, calibratedRuntime, deviceTypes, pixelDevices } from './runtime.mjs';

test('the calibrated runtime is required by name for both pixel scales', () => {
  expect(pixelDevices.map(([scale]) => scale)).toEqual([2, 3]);
  const available = { identifier: calibratedRuntime, platform: 'iOS', isAvailable: true,
    supportedDeviceTypes: deviceTypes.map(identifier => ({ identifier })) };
  expect(requireRuntime([available])).toBe(calibratedRuntime);
  for (const rows of [[], [{ ...available, isAvailable: false }],
    [{ ...available, identifier: 'another-runtime' }],
    [{ ...available, supportedDeviceTypes: available.supportedDeviceTypes.slice(1) }]]) {
    expect(() => requireRuntime(rows)).toThrow(calibratedRuntime);
    expect(() => requireRuntime(rows)).toThrow('xcodebuild -downloadPlatform iOS -buildVersion 26.5');
  }
  // The real platform inventory follows the same acceptance path.
  const rows = JSON.parse(execFileSync('xcrun', ['simctl', 'list', 'runtimes', '-j'])).runtimes;
  expect(requireRuntime(rows)).toBe(calibratedRuntime);
});

test('the pixel entry refuses absent runtimes and uncalibrated selections before building', () => {
  const available = { identifier: calibratedRuntime, platform: 'iOS', isAvailable: true,
    supportedDeviceTypes: deviceTypes.map(identifier => ({ identifier })) };
  for (const [runtimes, selected, fix] of [
    [[], calibratedRuntime, 'xcodebuild -downloadPlatform iOS -buildVersion 26.5'],
    [[available], undefined, `select it with VECTORS_RUNTIME=${calibratedRuntime}`],
    [[available], 'another-runtime', `select it with VECTORS_RUNTIME=${calibratedRuntime}`],
  ]) {
    const dir = mkdtempSync(resolve(tmpdir(), 'vectors-runtime-'));
    try {
      writeFileSync(resolve(dir, 'xcrun.json'), JSON.stringify({ runtimes }));
      writeFileSync(resolve(dir, 'xcrun'), '#!/bin/sh\nif [ "$*" = "simctl list runtimes -j" ]; then cat "$0.json"; else echo called > "$0.called"; exit 77; fi\n', { mode: 0o755 });
      writeFileSync(resolve(dir, 'cargo'), '#!/bin/sh\necho called > "$0.called"\nexit 77\n', { mode: 0o755 });
      const env = { ...process.env, PATH: `${dir}:${process.env.PATH}` };
      if (selected === undefined) delete env.VECTORS_RUNTIME;
      else env.VECTORS_RUNTIME = selected;
      const result = spawnSync(process.execPath, [resolve(import.meta.dir, 'pixels.mjs')], { env, encoding: 'utf8' });
      expect(result.status).toBe(1);
      expect(existsSync(resolve(dir, 'cargo.called'))).toBe(false);
      expect(existsSync(resolve(dir, 'xcrun.called'))).toBe(false);
      expect(result.stderr).toContain(`requires ${calibratedRuntime}`);
      expect(result.stderr).toContain(fix);
      expect(result.stderr).not.toContain('TypeError');
    } finally { rmSync(dir, { recursive: true, force: true }); }
  }
});
