import assert from 'node:assert/strict';
import { test } from 'bun:test';
import { resolve } from 'node:path';
import { chromium } from '../../../../tools/browser/launch.mjs';
import { Owner } from '../../../scripts/check-owner.mjs';
import { connectedBrowser, ownedServer } from '../../../scripts/check-resources.mjs';
import { serve } from '../../../web/build.mjs';

test('a delivery draws baked rows without a part fetch or an install seam', async () => {
  const owner = new Owner(), fetched = [];
  try {
    const server = await ownedServer(owner, () => serve(0, resolve('game/fixtures/look-rows/web/dist'), path => { fetched.push(path); })).ready;
    const selected = chromium({ needs: ['gpu'] });
    assert(!selected.unavailable, selected.unavailable);
    const browser = await connectedBrowser(owner, selected.executable, { name: 'look-rows', args: ['--enable-unsafe-webgpu'] });
    const page = await browser.newPage();
    await page.goto(`http://127.0.0.1:${server.port}/index.html`);
    const result = await page.evaluate(async () => {
      const game = await window.game, drawn = await game.draw(1);
      const install = typeof game.looks;
      await game.close();
      return { drawn, install };
    });
    assert.equal(result.install, 'undefined');
    assert.equal(result.drawn.report.rectangles.length, 6);
    assert(!fetched.includes('/looks'));
  } finally { await owner.cleanup(); }
}, 60000);
