import {afterAll, beforeAll, expect, test} from 'bun:test';
import {mkdirSync, mkdtempSync, readFileSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady} from './support/browser.mjs';

const root = resolve(import.meta.dir, '../..');
const modes = ['release', 'development'];
const shells = ['standalone', 'scroller', 'one-route', 'two-routes'];
const feature = {orientation:'vertical', offset:480, maskLength:40};
const metrics = {width:1000, height:800, deviceScaleFactor:1, mobile:false, displayFeature:feature};
const {displayFeature, ...oneSegment} = metrics;
const insets = {top:11, right:13, bottom:17, left:19};
let temp, browser, server, matrix, bindings, pages, contexts, writerSeeds;
const documents = new Map();

beforeAll(async () => {
  temp = mkdtempSync(resolve(tmpdir(), 'exact-dimensions-'));
  const matrixPath = resolve(temp, 'matrix.json'), bindingsPath = resolve(temp, 'bindings.json');
  const pagesPath = resolve(temp, 'pages.json'), contextsPath = resolve(temp, 'contexts.json');
  const sheetPath = resolve(temp, 'sheet');
  const seedsPath = resolve(temp, 'writer-seeds.json');
  mkdirSync(sheetPath);
  const env = {...process.env, EXACT_DIMENSION_MATRIX:matrixPath, EXACT_DIMENSION_BINDINGS:bindingsPath,
    EXACT_DIMENSION_PAGES:pagesPath, EXACT_DIMENSION_CONTEXTS:contextsPath, EXACT_DIMENSION_SHEET:sheetPath,
    EXACT_DIMENSION_WRITER_SEEDS:seedsPath};
  for (const args of [['--test', 'dimensions'], ['--lib', 'asynchronous_writers_keep_length_choices_live']]) {
    const child = Bun.spawn(['cargo', 'test', '--locked', '-q', '-p', 'exact-static-web', ...args, '--', '--nocapture'], {
      cwd:root, env, stdout:'inherit', stderr:'inherit',
    });
    expect(await child.exited, 'generated dimension publications for ' + args.join(' ')).toBe(0);
  }
  matrix = JSON.parse(readFileSync(matrixPath, 'utf8'));
  bindings = JSON.parse(readFileSync(bindingsPath, 'utf8'));
  pages = JSON.parse(readFileSync(pagesPath, 'utf8'));
  contexts = JSON.parse(readFileSync(contextsPath, 'utf8'));
  writerSeeds = JSON.parse(readFileSync(seedsPath, 'utf8'));
  server = Bun.serve({hostname:'127.0.0.1',port:0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/reply') return Response.json(request.method === 'POST' ? true : [true]);
    const html = documents.get(path);
    return new Response(html, {
      status:html === undefined ? 404 : 200,
      headers:{'content-type':'text/html; charset=utf-8', 'cache-control':'no-store'},
    });
  }});
  browser = await cdpBrowser({args:['--hide-scrollbars']});
}, 120000);

afterAll(async () => {
  await browser?.close();
  server?.stop(true);
  if (temp) rmSync(temp, {recursive:true, force:true});
});

async function page(html, check, cold = false, geometry = metrics, touch = false) {
  const path = '/';
  documents.set(path, html);
  const {targetId, sessionId} = await browser.page();
  const send = (method, params = {}) => browser.cdp.send(method, params, sessionId);
  const evaluate = async expression => {
    const result = await send('Runtime.evaluate', {expression, returnByValue:true, awaitPromise:true});
    if (result.exceptionDetails) throw Error(JSON.stringify(result.exceptionDetails));
    return result.result.value;
  };
  try {
    await send('Page.enable');
    await send('Emulation.setDeviceMetricsOverride', geometry);
    await send('Emulation.setSafeAreaInsetsOverride', {insets});
    if (touch) await send('Emulation.setTouchEmulationEnabled', {enabled:true});
    await send('Emulation.setScriptExecutionDisabled', {value:cold});
    await send('Page.addScriptToEvaluateOnNewDocument', {source:`
      globalThis.errors=[];
      addEventListener('error',e=>errors.push(e.message));
      globalThis.dimensionWork=0;
      const request = fetch;
      globalThis.fetch = (url, options) => request(url === 'https://dimensions.example/reply' ? '/reply' : url, options);
    `});
    await send('Page.navigate', {url:new URL(path, server.url).href});
    await fixtureReady({evaluate}, path, "document.readyState==='complete' && !!document.querySelector('[data-testid=holder]')");
    return await check(evaluate, send);
  } finally {
    documents.delete(path);
    await browser.cdp.send('Target.closeTarget', {targetId});
  }
}

function computed(probes) {
  const holder = document.querySelector('[data-testid=holder]');
  holder.style.position = 'relative';
  holder.style.display = 'block';
  // Some properties keep their percentage in computed CSS. Resolve that
  // computed value against the same definite basis with a native inset probe.
  const ruler = document.createElement('div');
  ruler.style.cssText = 'position:absolute;width:0;height:0;padding:0;border:0;';
  holder.appendChild(ruler);
  const values = probes.map(({id, css, initial}) => {
    const node = document.querySelector('[data-testid="' + id + '"]');
    if (!node) return {id, value:'missing'};
    if (node instanceof HTMLElement) node.style.position = 'absolute';
    const value = getComputedStyle(node).getPropertyValue(css);
    if (initial) {
      const saved = node.style.cssText;
      node.style.setProperty(css, 'initial');
      const browserInitial = getComputedStyle(node).getPropertyValue(css);
      node.style.cssText = saved;
      return {id, value, initial:browserInitial};
    }
    if (/^-?(\d*\.)?\d+px$/.test(value)) return {id, value, pixels:parseFloat(value)};
    ruler.style.left = '';
    ruler.style.left = value;
    return {id, value, pixels:ruler.style.left && value !== 'auto'
      ? ruler.getBoundingClientRect().left - holder.getBoundingClientRect().left : null};
  });
  ruler.remove();
  return values;
}

function differences(probes, values) {
  return probes.flatMap(({id, pixels, initial}, i) => {
    const got = values[i];
    if (initial) {
      return got?.initial && got.value === got.initial ? [] :
        [id + ': expected the row’s initial value, observed ' + JSON.stringify(got)];
    }
    if (typeof got?.pixels === 'number' && Math.abs(got.pixels - pixels) < 0.06) return [];
    return [id + ': expected ' + pixels + 'px, observed ' + JSON.stringify(got)];
  });
}

function once(source, anchor, replacement) {
  const matches = source.split(anchor).length - 1;
  expect(matches, 'dimension seed has one anchor: ' + anchor).toBe(1);
  return source.replace(anchor, replacement);
}

async function matrixValues(html, probes, geometry = metrics) {
  return page(html, e => readMatrix(e, probes), true, geometry);
}

const readMatrix = (e, probes) => e('(' + computed + ')(' + JSON.stringify(probes) + ')');
const settle = e => e('new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>done(true))))');
const click = (e, id) => e(`document.querySelector('[data-testid="${id}"]').click()`);
const read = e => e(`[...document.querySelectorAll('[data-testid^="row-"]')].map(n=>parseFloat(getComputedStyle(n).paddingLeft))`);
const widths = e => e(`[...document.querySelectorAll('[data-testid^="row-"]')].map(n=>parseFloat(getComputedStyle(n).width))`);
const activity = e => e('({writes:styleWrites,evaluations:dimensionWork})');
const reset = e => e('styleWrites.length=dimensionWork=0');

function countDimensions(html) {
  const factories = [...html.matchAll(/function (j\d+)\(([^)]*)\)\{([^{}]*)\}/g)];
  for (const declaration of ['"padding-left:min(', '"width:240px;"']) {
    const matches = factories.filter(([, , , body]) => body.includes(declaration));
    expect(matches, 'one bound length evaluator for ' + declaration).toHaveLength(1);
    const [, name, args] = matches[0];
    const start = `function ${name}(${args}){`;
    html = once(html, start,
      `${start}globalThis.dimensionWork++;globalThis.repeatDimension=()=>${name}(${args});`);
  }
  return html;
}

async function observe(e) {
  await e(`{
    globalThis.styleWrites = [];
    const observer = new MutationObserver(records=>styleWrites.push(...records.map(({target})=>target.dataset.testid)));
    for (const node of document.querySelectorAll('[data-testid^="row-"]')) observer.observe(node,{attributes:true,attributeFilter:['style']});
  }`);
}

async function turn(e, id) {
  await reset(e);
  const start = performance.now();
  await click(e, id);
  await settle(e);
  return {...await activity(e), ms:performance.now() - start};
}

function assertWrites(turn, expected) {
  expect(turn.writes, 'style attribute assignments on nodes with changed bound lengths').toEqual(expected);
}

function assertIdle(observed, event) {
  assertWrites(observed, []);
  expect(observed.evaluations, `bound length evaluations on ${event}`).toBe(0);
}

async function idle(e, event, change) {
  await reset(e);
  const start = performance.now();
  await change?.();
  await settle(e);
  assertIdle(await activity(e), event);
  return (performance.now() - start).toFixed(1);
}

const readSheet = e => e("getComputedStyle(document.getElementById('note-sheet')).height");
const sheet = (mode, name) => readFileSync(resolve(temp, 'sheet', `${mode}-${name}.html`), 'utf8');

async function watchSheet(e) {
  await e(`{
    globalThis.styleWrites = [];
    new MutationObserver(records => styleWrites.push(...records.map(r => r.target.dataset.testid)))
      .observe(document.querySelector('[data-testid=holder]'), {subtree:true, attributes:true, attributeFilter:['style']});
  }`);
}

async function checkSheetTurn(e, action, expected, writes, seed = false) {
  await reset(e);
  const start = performance.now();
  await click(e, action);
  if (seed) {
    await e("{const node=document.getElementById('note-sheet');node.setAttribute('style',node.getAttribute('style'));}");
  }
  await settle(e);
  expect(await readSheet(e), 'computed sheet height').toBe(expected);
  expect(await e('styleWrites'), 'sheet style writes').toEqual(writes);
  return (performance.now() - start).toFixed(1);
}

for (const mode of modes) {
  test(`${mode} an unbound sheet writer leaves the cold height in place`, async () => {
    const document = contexts[`${mode}-unbound-sheet`];
    expect(await page(document, readSheet, true)).toBe('400px');
    expect(await page(document, readSheet)).toBe('400px');
  });

  test(`${mode} the sheet settles at both cold heights with one style write per change`, async () => {
    const short = await page(sheet(mode, '200'), readSheet, true);
    const tall = await page(sheet(mode, '400'), readSheet, true);
    expect([short, tall]).toEqual(['200px', '400px']);
    expect(await page(sheet(mode, '200'), readSheet)).toBe(short);
    const check = async (e, size) => {
      expect(await readSheet(e)).toBe(tall);
      expect(await e("document.querySelectorAll('[data-testid^=retained-]').length")).toBe(size);
      await watchSheet(e);
      const collapse = await checkSheetTurn(e, 'collapse', short, ['note-sheet']);
      const refuse = await checkSheetTurn(e, 'refuse', short, []);
      expect(await e("document.querySelector('[data-testid=turns]').textContent")).toBe('0');
      await reset(e);
      const dropStart = performance.now();
      await e(`{
        const button=document.querySelector('[data-testid=expand]');
        const parent=button.parentNode, next=button.nextSibling;
        button.remove();
        button.click();
        parent.insertBefore(button,next);
      }`);
      await settle(e);
      expect(await readSheet(e)).toBe(short);
      expect(await e('styleWrites')).toEqual([]);
      const dropped = (performance.now() - dropStart).toFixed(1);
      const quiet = await checkSheetTurn(e, 'quiet', short, []);
      expect(await e("document.querySelector('[data-testid=turns]').textContent")).toBe('1');
      const expand = await checkSheetTurn(e, 'expand', tall, ['note-sheet']);
      const repeat = await checkSheetTurn(e, 'expand', tall, []);
      return {collapse, refuse, dropped, quiet, expand, repeat};
    };
    await page(sheet(mode, '400'), e => check(e, 0));
    await page(sheet(mode, 'imported'), e => check(e, 0));
    await page(sheet(mode, '350'), async e => {
      expect(await readSheet(e)).toBe('350px');
      await watchSheet(e);
      await checkSheetTurn(e, 'quiet', '350px', []);
      await checkSheetTurn(e, 'collapse', short, ['note-sheet']);
    });
    for (const shell of shells) {
      for (const size of [8, 64]) {
        const ms = await page(sheet(mode, `${shell}-${size}`), e => check(e, size));
        console.info(`SHEET_WORK ${mode} ${shell} retained=${size} writes=1/0/0/0/1/0 ms=${JSON.stringify(ms)}`);
      }
    }
    await page(sheet(mode, 'wrong-stop'), async e => {
      await watchSheet(e);
      await expect(checkSheetTurn(e, 'collapse', short, ['note-sheet'])).rejects.toThrow('computed sheet height');
      expect(await readSheet(e)).toBe('240px');
      console.info(`SHEET_SEED ${mode} expected 200px, observed 240px`);
    });
    await page(sheet(mode, '400'), async e => {
      await watchSheet(e);
      await expect(checkSheetTurn(e, 'collapse', short, ['note-sheet'], true)).rejects.toThrow('sheet style writes');
      expect(await e('styleWrites')).toEqual(['note-sheet', 'note-sheet']);
      console.info(`SHEET_SEED ${mode} expected one style write, observed two`);
    });
  }, 30000);

  test(`${mode} schema dimensions agree with the kernel in Chromium`, async () => {
    const forms = new Map();
    let accepted = 0;
    const mismatch = [];
    for (const {form, segmented, html, probes} of matrix[mode]) {
      if (!forms.has(form)) forms.set(form, []);
      forms.get(form).push(segmented);
      accepted += probes.length;
      mismatch.push(...differences(probes, await matrixValues(html, probes, segmented ? metrics : oneSegment)));
      if (form === 'segment') {
        expect(html).toContain('env(viewport-segment-left 1 0)');
      }
      expect(html.includes('--exact-safe-area-inset-left:env(')).toBe(form === 'local' || form === 'fallback-local');
    }
    for (const [form, geometries] of forms) {
      expect(geometries, `${form} must run with the segment present and absent`).toEqual([true, false]);
    }
    expect(accepted).toBeGreaterThanOrEqual(1050);
    expect(mismatch).toEqual([]);
    console.info(`DIMENSION_CHROMIUM ${mode} accepted=${accepted}`);
  }, 120000);

  test(`${mode} a style end tag cannot escape pointer CSS or an attribute`, async () => {
    const document = pages[`${mode}-pointer`];
    const tags = 'html head meta title meta link style body div div div div div div';
    await page(document, async e => {
      expect(await e("matchMedia('(pointer: coarse)').matches")).toBe(true);
      const result = await e(`({
        tags:[...document.querySelectorAll('*')].map(node=>node.localName).join(' '),
        children:[...document.querySelector('[data-testid=holder]').children].map(n=>n.dataset.testid),
        widths:['comment','string','tokens','attribute','pointer-inset'].map(
          id=>parseFloat(getComputedStyle(document.querySelector('[data-testid='+id+']')).width)),
        height:parseFloat(getComputedStyle(document.querySelector('[data-testid=tokens]')).height),
        literal:document.querySelector('[data-testid=attribute]').getAttribute('style').includes('</style>'),
      })`);
      expect(result).toEqual({
        tags:tags + (mode === 'development' ? ' script' : ''),
        children:['comment','string','tokens','attribute','pointer-inset'],
        widths:[19,19,19,19,27], height:20, literal:true,
      });
    }, true, metrics, true);
    const escaped = '\\3c /style>\\3c probe id=intruder>\\3c /probe>';
    const seeded = once(document, '/* ' + escaped, '/* </style><probe id=intruder></probe>');
    await page(seeded, async e => {
      expect(await e("document.querySelector('probe#intruder')?.tagName")).toBe('PROBE');
    }, true);

  });

  test(`${mode} a length at end of input preserves the following declaration`, async () => {
    for (const css of ['width','height','min-width','padding-left']) {
      for (const bound of [false,true]) {
        const document = contexts[`${mode}-eof-${css}-comment-${bound}`];
        const sibling = css === 'height' ? 'padding-left' : 'height';
        const message = `${css} from ${bound ? 'bound writer' : 'style attribute'} with the following ${sibling}`;
        const read = e => e(`(()=>{const style=getComputedStyle(document.querySelector('[data-testid=eof]'));
          return [style.getPropertyValue('${css}'),style.getPropertyValue('${sibling}') ]})()`);
        const check = html => page(html, async e => {
          if (bound) {
            expect(await read(e)).toEqual(['30px', '31px']);
            await click(e, 'toggle');
          }
          expect(await read(e), message).toEqual(['19px', '37px']);
        }, !bound);
        await check(document);
        if (css === 'height') {
          const lead = bound ? '?"' : 'style="';
          const seeded = once(document, lead + 'height:env(safe-area-inset-left, 8px) /* open*/;', lead);
          await expect(check(seeded)).rejects.toThrow(message);
        }
      }
    }
  });

  test(`${mode} removing a length's comment terminator consumes the following height`, async () => {
    for (const bound of [false,true]) {
      const document = contexts[`${mode}-eof-width-comment-${bound}`];
      const lead = bound ? '?"' : 'style="';
      const seeded = once(document, lead + 'width:env(safe-area-inset-left, 8px) /* open*/;',
        lead + 'width:env(safe-area-inset-left, 8px) /* open;');
      await page(seeded, async e => {
        if (bound) await click(e, 'toggle');
        const height = await e("getComputedStyle(document.querySelector('[data-testid=eof]')).height");
        expect(height).toBe('0px');
      }, !bound);
    }
  });

  const readWidth = (e, id) => e(`document.querySelector('[data-testid=${id}]')?.getBoundingClientRect().width ?? null`);

  test(`${mode} an ordinary loop renders its immutable width`, async () => {
    const read = e => e(`[...document.querySelectorAll('[data-testid=fixed-row]')].map(n=>n.getBoundingClientRect().width)`);
    const document = contexts[`${mode}-fixed-repeat`];
    const cold = await page(document, read, true);
    expect(cold).toEqual([30, 30]);
    expect(await page(document, read)).toEqual(cold);
  });

  test(`${mode} arithmetic over an unwritten slot renders the same width cold and live`, async () => {
    const read = e => readWidth(e, 'length');
    for (const live of [false,true]) {
      const document = contexts[`${mode}-arithmetic-${live}`];
      expect(await page(document, read, true)).toBe(13);
      await page(document, async e => {
        if (live) await fixtureReady({evaluate:e}, 'timer', "document.querySelector('[data-testid=tick]').textContent === '1'");
        expect(await read(e)).toBe(13);
      });
    }
  });

  test(`${mode} a known option constructor selects its own length arm`, async () => {
    const read = e => readWidth(e, 'length');
    for (const kind of ['arithmetic','writable','derived','interpolated','trapping']) {
      const initial = contexts[`${mode}-option-${kind}-0`];
      const rebuilt = contexts[`${mode}-option-${kind}-1`];
      const cold = [await page(initial, read, true), await page(rebuilt, read, true)];
      expect(cold).toEqual([30,60]);
      await page(initial, async e => {
        expect(await read(e)).toBe(cold[0]);
        await click(e, 'toggle');
        expect(await read(e)).toBe(cold[1]);
        if (kind === 'trapping') {
          await click(e, 'refuse');
          await settle(e);
          expect(await e("document.querySelector('[data-testid=count]').textContent")).toBe('1');
          expect(await read(e)).toBe(cold[1]);
        }
      });
    }
  });

  test(`${mode} an alias shares the enclosing length choice`, async () => {
    const query = e => readWidth(e, 'length');
    for (const prefix of ['alias', 'alias-equality']) {
      const documents = [false,true].map(flag => contexts[`${mode}-${prefix}-true-${flag}`]);
      const cold = [];
      for (const document of documents) cold.push(await page(document, query, true));
      expect(cold).toEqual([20,12]);
      await page(documents[0], async e => {
        expect(await query(e)).toBe(cold[0]);
        await click(e, 'toggle');
        expect(await query(e)).toBe(cold[1]);
        await click(e, 'toggle');
        expect(await query(e)).toBe(cold[0]);
      });
    }
  });

  for (const writer of ['handler','timer','continuation','result','resource']) {
    test(`${mode} a length follows its ${writer} writer`, async () => {
      const document = pages[`${mode}-writer-${writer}`];
      const refusal = `${writer} changed the state without changing the width`;
      const follow = html => page(html, async e => {
        expect(await readWidth(e, 'length')).toBe(30);
        await click(e, 'start');
        await fixtureReady({evaluate:e}, writer, "document.querySelector('[data-testid=state]').textContent === 'true'");
        expect(await e('errors')).toEqual([]);
        expect(await readWidth(e, 'length'), refusal).toBe(60);
      });
      expect(await page(document, e => readWidth(e, 'length'), true)).toBe(30);
      await follow(document);
      if (['timer','continuation','result'].includes(writer)) {
        await expect(follow(writerSeeds[`${mode}-writer-${writer}`])).rejects.toThrow(refusal);
      }
    }, 30000);
  }

  test(`${mode} enclosing choices and immutable lengths agree with cold publications`, async () => {
    for (const [kind, count] of [['immutable',1],['enclosing',1],['enclosing',3]]) {
      const allOn = (1 << count) - 1;
      for (const written of kind === 'immutable' ? [false] : [false,true]) {
        for (const css of ['width','padding-left']) {
          const publication = mask => contexts[kind === 'immutable'
            ? `${mode}-immutable-${Boolean(mask)}-${css}`
            : `${mode}-enclosing-${count}-${mask}-${written}-${css}`];
          const read = e => e(`parseFloat(getComputedStyle(document.querySelector('[data-testid=length]')).getPropertyValue('${css}'))`);
          const cold = [];
          for (let mask = 0; mask <= allOn; mask++) {
            const expected = mask !== allOn ? 20 : kind === 'immutable' ? 12 : Number('1'.repeat(count));
            cold.push(await page(publication(mask), read, true));
            expect(cold[mask]).toBe(expected);
          }
          for (let mask = 0; mask <= allOn; mask++) {
            await page(publication(mask), async e => {
              expect(await read(e)).toBe(cold[mask]);
              if (written) {
                await click(e, 'toggle');
                expect(await read(e)).toBe(cold[allOn ^ mask]);
                await click(e, 'toggle');
                expect(await read(e)).toBe(cold[mask]);
              }
            });
          }
        }
      }
    }
  }, 60000);

  test(`${mode} dead constant arms stay unmounted`, async () => {
    for (const kind of ['when','each','match-some','match-none']) {
      await page(contexts[`${mode}-dead-${kind}`], async e => {
        expect(await e("document.querySelector('[data-testid=unselected]')?.outerHTML ?? null")).toBe(null);
        if (kind.startsWith('match')) {
          expect(await e("document.querySelector('[data-testid=selected]').textContent")).toBe('Selected');
        }
        await e("document.querySelector('button').click()");
        expect(await e("document.querySelector('button').textContent")).toBe('1');
        expect(await e("document.querySelector('[data-testid=unselected]')?.outerHTML ?? null")).toBe(null);
      });
    }
  });

  test(`${mode} percentage fallback uses the containing box at each region depth`, async () => {
    for (const {depth, html, heights} of contexts[`${mode}-percentages`]) {
      const id = depth === 0 ? 'holder' : 'percent';
      const read = e => e(`document.querySelector('[data-testid=${id}]')?.getBoundingClientRect().height ?? null`);
      for (const [index, geometry] of [oneSegment, metrics].entries()) {
        expect(await page(html, read, true, geometry)).toBe(heights[index]);
        await page(html, async e => {
          const rules = await e(`[...document.styleSheets].flatMap(sheet=>[...sheet.cssRules])
            .filter(rule=>['html','body'].includes(rule.selectorText) && rule.style.height)
            .map(rule=>rule.selectorText)`);
          expect(rules).toEqual(depth === 0 ? ['html','body'] : []);
          expect(await read(e)).toBe(heights[index]);
          if (depth > 0) {
            await click(e, 'toggle');
            expect(await read(e)).toBe(null);
            await click(e, 'toggle');
            expect(await read(e)).toBe(heights[index]);
          }
        }, false, geometry);
      }
    }
  });

  test(`${mode} a flat or windowed list row updates its length`, async () => {
    const read = e => readWidth(e, 'list-row');
    const failures = [];
    for (const kind of ['flat','window','wrapped-window','projected','projected-row']) {
      const initial = contexts[`${mode}-list-${kind}-false`];
      const cold = await page(initial, read, true);
      const rebuilt = await page(contexts[`${mode}-list-${kind}-true`], read, true);
      if (cold !== 30 || rebuilt !== 60) {
        failures.push(`${kind} cold row widths should be 30px and 60px, observed ${cold} and ${rebuilt}`);
        continue;
      }
      await page(initial, async e => {
        expect(await read(e)).toBe(cold);
        await click(e, 'toggle');
        expect(await read(e)).toBe(rebuilt);
        expect(rebuilt).toBe(60);
        await click(e, 'toggle');
        expect(await read(e)).toBe(30);
      });
    }
    expect(failures).toEqual([]);
  });

  test(`${mode} an initially hidden bound length agrees with a fresh publication`, async () => {
    const width = e => readWidth(e, 'hidden-length');
    const closed = pages[`${mode}-hidden-false`], open = pages[`${mode}-hidden-true`];
    const coldClosed = await page(closed, width, true);
    const coldOpen = await page(open, width, true);
    const coldWide = await page(pages[`${mode}-hidden-wide`], width, true);
    expect([coldClosed, coldOpen, coldWide]).toEqual([null, 30, 70]);
    for (const [document, initial, next] of [[closed, coldClosed, coldOpen], [open, coldOpen, coldClosed]]) {
      await page(document, async e => {
        expect(await width(e)).toBe(initial);
        await click(e, 'reveal');
        expect(await width(e)).toBe(next);
        if (next === null) await click(e, 'reveal');
        await click(e, 'resize');
        expect(await width(e)).toBe(coldWide);
        await click(e, 'reveal');
        expect(await width(e)).toBe(coldClosed);
        await click(e, 'reveal');
        expect(await width(e)).toBe(coldWide);
        expect(await e('errors')).toEqual([]);
      });
    }
  });

  test(`${mode} shared interpolation choices agree with both cold publications`, async () => {
    const width = e => readWidth(e, 'shared-length');
    for (const count of [1, 8]) {
      const first = pages[`${mode}-shared-${count}-false`];
      const second = pages[`${mode}-shared-${count}-true`];
      const coldFirst = await page(first, width, true);
      const coldSecond = await page(second, width, true);
      expect([coldFirst, coldSecond]).toEqual([20, 10 + count]);
      await page(first, async e => {
        expect(await width(e)).toBe(coldFirst);
        await click(e, 'toggle');
        expect(await width(e)).toBe(coldSecond);
        await click(e, 'toggle');
        expect(await width(e)).toBe(coldFirst);
        expect(await e('errors')).toEqual([]);
      });
    }
  });

  test(`${mode} precedence and raw inset seeds fail their computed-value checks`, async () => {
    for (const [form, id, name, css] of [
      ['gutter','width-gutter','width','max(0px, calc(100% - 480px / 2))'],
      ['safe','width-safe','width','calc(env(-exact-safe-area-corners-inset-top) + 8px)'],
    ]) {
      const fixture = matrix[mode].find(row => row.form === form);
      const probes = fixture.probes.filter(probe => probe.id === id);
      expect(probes).toHaveLength(1);
      const declaration = fixture.html.match(new RegExp(`data-testid="${id}"[^>]*style="[^"]*"`))?.[0]
        ?? fixture.html.match(new RegExp(`style="[^"]*"[^>]*data-testid="${id}"`))?.[0];
      expect(declaration).toBeDefined();
      const authored = declaration.match(new RegExp(`(?:[;" ])(${name}:[^;"]+)`))?.[1];
      expect(authored).toBeDefined();
      const seeded = once(fixture.html, declaration, once(declaration, authored, name + ':' + css));
      const failures = differences(probes, await matrixValues(seeded, probes));
      expect(failures).toEqual([expect.stringContaining(id + ': expected ')]);
      console.info(`DIMENSION_SEED ${mode} ${form} ${failures[0]}`);
    }
  }, 60000);

  test(`${mode} each schema dimension accepts a bound interpolation`, async () => {
    const initial = bindings[`${mode}-schema-false`], fresh = bindings[`${mode}-schema-true`];
    expect(initial.probes.length).toBeGreaterThanOrEqual(43);
    const cold = await matrixValues(initial.html, initial.probes);
    const rebuilt = await matrixValues(fresh.html, fresh.probes);
    expect(differences(initial.probes, cold)).toEqual([]);
    expect(differences(fresh.probes, rebuilt)).toEqual([]);
    await page(initial.html, async e => {
      expect(await readMatrix(e, initial.probes)).toEqual(cold);
      await click(e, 'toggle');
      await settle(e);
      expect(await readMatrix(e, fresh.probes)).toEqual(rebuilt);
    });
    console.info(`DIMENSION_BOUND_CHROMIUM ${mode} rows=${initial.probes.length}`);
  }, 60000);

  for (const shell of shells) for (const n of [8,64]) {
    test(`${mode} ${shell} ${n} retained rows write only nodes with changed lengths`, async () => {
      const initial = bindings[`${mode}-${shell}-${n}-false`];
      const rebuilt = await page(bindings[`${mode}-${shell}-${n}-true`], read, true);
      const cold = await page(initial, read, true);
      expect(cold).toEqual([27, ...Array(n - 1).fill(29)]);
      expect(rebuilt).toEqual([60, ...Array(n - 1).fill(29)]);
      await page(countDimensions(initial), async (e, send) => {
        expect(await read(e)).toEqual(cold);
        expect(await e("document.querySelector('[data-testid=marker]').textContent")).toBe('authored env( and calc(');
        await observe(e);
        const changed = await turn(e, 'toggle');
        expect(await read(e)).toEqual(rebuilt);
        assertWrites(changed, ['row-0']);
        expect(changed.evaluations).toBeGreaterThan(0);
        expect(changed.evaluations).toBeLessThanOrEqual(n);
        const stretched = await turn(e, 'stretch');
        expect(await widths(e)).toEqual([240, ...Array(n - 1).fill(200)]);
        expect(await read(e)).toEqual(rebuilt);
        assertWrites(stretched, ['row-0']);
        expect(stretched.evaluations).toBeGreaterThan(0);
        expect(stretched.evaluations).toBeLessThanOrEqual(n);
        const quiet = await turn(e, 'quiet');
        expect(await read(e)).toEqual(rebuilt);
        expect(await e("document.querySelector('[data-testid=turns]').textContent")).toBe('1');
        assertWrites(quiet, []);
        expect(quiet.evaluations).toBeLessThanOrEqual(n);
        const refused = await turn(e, 'refuse');
        expect(await read(e)).toEqual(rebuilt);
        expect(await e("document.querySelector('[data-testid=turns]').textContent")).toBe('1');
        assertWrites(refused, []);
        await reset(e);
        const dropStart = performance.now();
        await e(`{
          const button=document.querySelector('[data-testid=toggle]');
          const parent=button.parentNode, next=button.nextSibling;
          button.remove();
          button.click();
          parent.insertBefore(button,next);
        }`);
        await settle(e);
        expect(await read(e)).toEqual(rebuilt);
        assertIdle(await activity(e), 'dropped dispatch');
        const droppedMs = (performance.now() - dropStart).toFixed(1);
        const geometryMs = {frame:await idle(e, 'animation frame')};
        if (shell === 'scroller') {
          geometryMs.scroll = await idle(e, 'scroll', async () => {
            const scrolled = await e("(()=>{const node=document.querySelector('[data-testid=holder]');node.scrollTop=150;return node.scrollTop})()");
            expect(scrolled).toBeGreaterThan(0);
          });
        }
        geometryMs.resize = await idle(e, 'resize', () => send('Emulation.setDeviceMetricsOverride', {...metrics,width:1100}));
        geometryMs.inset = await idle(e, 'inset change', () => send('Emulation.setSafeAreaInsetsOverride', {insets:{...insets,left:37}}));
        expect(await read(e)).toEqual([60, ...Array(n-1).fill(47)]);
        expect(await e('errors')).toEqual([]);
        console.info(`DIMENSION_COST ${mode} ${shell} N=${n} writes/evals padding=${changed.writes.length}/${changed.evaluations} (${changed.ms.toFixed(1)} ms) width=${stretched.writes.length}/${stretched.evaluations} (${stretched.ms.toFixed(1)} ms) quiet=${quiet.writes.length}/${quiet.evaluations} (${quiet.ms.toFixed(1)} ms) refused=${refused.writes.length}/${refused.evaluations} (${refused.ms.toFixed(1)} ms) dropped=0/0 (${droppedMs} ms) geometry=0/0 ${JSON.stringify(geometryMs)} ms`);
      });
    }, 60000);
  }

  for (const n of [8,64]) {
    test(`${mode} ${n} retained rows reject a lost write and repeated writes`, async () => {
      const initial = bindings[`${mode}-standalone-${n}-false`];
      const anchor = 'for(const [name,value]of Object.entries(row.attrs)){';
      const rowStyle = "name==='style'&&row.attrs['data-testid']?.startsWith('row-')";
      const missed = once(initial, anchor, anchor +
        `if(${rowStyle}&&row.attrs['data-testid']==='row-0'&&!String(value).includes('env(safe-area-inset-left)'))continue;`);
      await page(missed, async e => {
        expect((await read(e))[0]).toBe(27);
        await observe(e);
        const changed = await turn(e, 'toggle');
        expect((await read(e))[0]).toBe(27);
        expect(() => assertWrites(changed, ['row-0'])).toThrow('style attribute assignments');
        expect(await e('errors')).toEqual([]);
        console.info(`DIMENSION_SEED ${mode} N=${n} dropped write kept 27px instead of 60px`);
      });
      const excess = once(initial, anchor, anchor + `if(${rowStyle})node.setAttribute('style',node.getAttribute('style'));`);
      await page(excess, async e => {
        await observe(e);
        const quiet = await turn(e, 'quiet');
        expect(await e("document.querySelector('[data-testid=turns]').textContent")).toBe('1');
        console.info(`DIMENSION_SEED ${mode} N=${n} unchanged turn wrote ${quiet.writes.length} lengths`);
        expect(quiet.writes).toHaveLength(n);
        expect(() => assertWrites(quiet, [])).toThrow('style attribute assignments');
        expect(await e('errors')).toEqual([]);
      });
      const repeated = once(countDimensions(initial), '})();</script>',
        'addEventListener("resize",()=>globalThis.repeatDimension());})();</script>');
      await page(repeated, async (e, send) => {
        await observe(e);
        await turn(e, 'toggle');
        await reset(e);
        await send('Emulation.setDeviceMetricsOverride', {...metrics,width:1100});
        await settle(e);
        const observed = await activity(e);
        expect(observed.writes).toEqual([]);
        expect(observed.evaluations).toBeGreaterThan(0);
        expect(() => assertIdle(observed, 'resize')).toThrow('bound length evaluations on resize');
        expect(await e('errors')).toEqual([]);
        console.info(`DIMENSION_SEED ${mode} N=${n} resize evaluated ${observed.evaluations} lengths and wrote zero`);
      });
    }, 60000);
  }
}
