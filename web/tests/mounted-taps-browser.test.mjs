import {expect, test} from 'bun:test';
import {copyFileSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {suiteBrowser} from '../../tools/browser/launch.mjs';
import {webPublisher} from './support/browser.mjs';

const root = resolve(import.meta.dir, '../..');

test('a published gesture recognizer follows its conditional or keyed element through retirement', async () => {
  const app = mkdtempSync(resolve(tmpdir(), 'exact-taps-'));
  let browser, server, site;
  try {
    copyFileSync(resolve(root, 'apps/hello/app.json'), resolve(app,'app.json'));
    copyFileSync(resolve(import.meta.dir, 'fixtures/mounted-taps.contract'), resolve(app,'app.contract'));
    const env = process.env;
    const build = (out, dev, environment) => Bun.spawnSync([webPublisher(process.env.EXACT_BIN), '--static-web',
      'build', app, '--out', out, ...(dev ? ['--dev'] : []), '--json'], {cwd:root,env:environment});
    const missing = build(resolve(app,'missing'), false, {...env, EXACT_WEB_MOTION_WASM:resolve(app,'absent.wasm')});
    expect(missing.exitCode).not.toBe(0);
    expect(missing.stdout.toString()).toContain('EXACT_WEB_MOTION_WASM');
    expect(existsSync(resolve(app,'missing/index.html'))).toBe(false);
    const unrelated = resolve(app, 'unrelated.wasm');
    writeFileSync(unrelated, Uint8Array.of(0,97,115,109,1,0,0,0));
    const invalid = build(resolve(app,'invalid'), false, {...env, EXACT_WEB_MOTION_WASM:unrelated});
    expect(invalid.exitCode).not.toBe(0);
    expect(invalid.stdout.toString()).toContain('motion runtime export');
    server = Bun.serve({hostname:'127.0.0.1',port:0,fetch(request) {
      const path = new URL(request.url).pathname;
      return new Response(Bun.file(resolve(site,path === '/' ? 'index.html' : path === '/settings/editor' ? 'settings/editor/index.html' : path.slice(1))));
    }});
    browser = await suiteBrowser();
    for (const dev of [false,true]) {
      site = resolve(app, dev ? 'development' : 'release');
      const result = build(site, dev, env);
      expect(result.exitCode, result.stdout.toString()).toBe(0);
      expect(WebAssembly.validate(readFileSync(resolve(site,'motion.wasm')))).toBe(true);
      const page = await browser.newPage(), errors=[];
      page.on('pageerror', e => errors.push(e.message));
      try {
        await page.goto(new URL(dev ? 'settings/editor' : '/',server.url).href);
        const ready = id => page.waitForFunction(id => !!document.querySelector('[data-testid="'+id+'"]')?.$gestureDetach, id, {timeout:5000});
        const taps = (id,n) => page.getByTestId(id).evaluate((el,n) => {
          for (let i=0;i<n;i++) for (const type of ['pointerdown','pointerup']) {
            el.dispatchEvent(new PointerEvent(type,{pointerId:1,pointerType:'touch',clientX:10,clientY:10,bubbles:true}));
          }
        },n);
        const counter = async (n,name) => {
          expect(await page.getByTestId('count').textContent()).toBe(String(n));
          expect(await page.getByTestId('last').textContent()).toBe(name);
        };
        await ready('always');
        await taps('always',2); await counter(1,'always');
        await page.getByRole('button',{name:'Toggle'}).click(); await ready('later');
        await taps('later',1);
        await page.getByRole('button',{name:'Toggle'}).click();
        await page.getByRole('button',{name:'Toggle'}).click(); await ready('later');
        await taps('later',1); await counter(1,'always');
        await taps('later',1); await counter(2,'later');
        await taps('b',1);
        await page.getByRole('button',{name:'Swap'}).evaluate(button => button.click());
        await taps('b',1); await counter(3,'b');
        await taps('b',1);
        await page.getByRole('button',{name:'Replace'}).click(); await ready('c');
        await taps('c',1); await counter(3,'b');
        await taps('c',1); await counter(4,'c');
        await page.evaluate(() => dispatchEvent(new PageTransitionEvent('pagehide')));
        await taps('always',2); await counter(4,'c');
        expect(errors).toEqual([]);
      } finally { await page.close(); }
    }
  } finally { await browser?.close(); server?.stop(true);rmSync(app,{recursive:true,force:true}); }
}, 60000);
