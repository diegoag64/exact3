import assert from 'node:assert/strict';
import {webkit} from 'playwright-core';
import {join} from 'node:path';

const publications = process.argv.slice(2);
assert.ok(publications.length, 'pass a published history matrix directory');
const browser = await webkit.launch({headless: !process.env.DISPLAY});
let passed = true;
try {
  for (const publication of publications) {
    const release = join(publication, 'release');
    const document = Bun.file(join(release, 'ready', 'index.html'));
    assert.ok(await document.exists(), 'missing release draft fixture');
    const server = Bun.serve({hostname:'127.0.0.1',port:0,fetch:()=>new Response(document,{headers:{'Content-Type':'text/html'}})});
    const page = await browser.newPage();
    try {
      const errors = [];
      page.on('pageerror', error=>errors.push(String(error)));
      await page.addInitScript(() => {
        const writes = window.historyWrites = {replaceState:0,updateCurrentEntry:0,errors:[]};
        for (const [object,key] of [[history,'replaceState'],[window.navigation,'updateCurrentEntry']]) {
          if (!object) continue;
          const call = object[key].bind(object);
          object[key] = (...args) => {
            const attempt = ++writes[key];
            try {return call(...args);}
            catch (error) {writes.errors.push({key,attempt,error:String(error)});throw error;}
          };
        }
      });
      await page.goto(server.url.href);
      const field = page.getByTestId('draft');
      const checkpoints = [];
      const start = performance.now();
      await field.focus();
      for (let count = 1; count <= 150; count++) {
        await Bun.sleep(Math.max(0, start + (count - 1) * 60 - performance.now()));
        await page.keyboard.press('a');
        if (count === 100 || count === 101 || count === 150) {
          checkpoints.push(await page.evaluate((count) => ({
            count, field:document.querySelector('[data-testid="draft"]').value.length,
            turn:Number(document.querySelector('[data-testid="edits"]').textContent),
            visible:document.querySelector('[data-testid="edited"]').textContent.length,
            ...window.historyWrites,
          }), count));
        }
      }
      const ms = Math.round(performance.now() - start);
      console.log(JSON.stringify({publication,webkit:browser.version(),ms,checkpoints,errors}));
      passed &&= ms <= 10_000 && errors.length === 0 && checkpoints.every(({count,field,turn,visible,errors})=>
        count === field && count === turn && count === visible && errors.length === 0);
    } finally {
      await page.close();
      server.stop(true);
    }
  }
} finally {
  await browser.close();
}
assert.ok(passed, 'every keystroke reaches the accepted turn and the presented draft within ten seconds');
