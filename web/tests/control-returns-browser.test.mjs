import {afterAll, beforeAll, expect, test} from 'bun:test';
import {spawnSync} from 'node:child_process';
import {mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {suiteBrowser} from '../../tools/browser/launch.mjs';
import {tool} from '../../tools/browser/paths.mjs';

const exact = process.env.EXACT_BIN === undefined
  ? tool(resolve(import.meta.dir, '../..'), 'exact', ['-p', 'exact-cli', '--bin', 'exact'])
  : resolve(process.env.EXACT_BIN);
const config = readFileSync('apps/hello/app.json');
const states = {
  controlled: 'input value=draft input=edit',
  unbound: 'input input=edit',
  change: 'input value=draft change=observe',
  both: 'input value=draft input=edit change=observe',
  editable: 'input value=draft readonly=false',
  readonly: 'input value=draft',
};
const discrete = {
  select: 'select value=choice testId="discrete" aria-label="Choice"\n        option "A" value="a"\n        option "B" value="b"',
  checkbox: 'input type="checkbox" checked=checked testId="discrete" aria-label="Check"',
  reader: 'input type="checkbox" checked=checked input=mark testId="discrete" aria-label="Check"',
  switch: 'input type="checkbox" role="switch" checked=checked testId="discrete" aria-label="Switch"',
  range: 'input type="range" value=amount min=0 max=9 step=3 change=slide testId="discrete" aria-label="Range"',
  none: '',
};
function fixture(kind, sibling, {key = false, timer = false, field = true} = {}) {
  return `component App
  state draft = "A"
  state checked = false
  state choice = "b"
  state amount = 2
  state seen = "none"
  state changes = "none"
  state reads = 0
  state ticks = 0
  action edit(v: string)
    ${kind === 'unbound' ? 'seen = v' : 'draft = v'}
    reads = reads + 1
  action observe(v: string)
    changes = v
    ${kind === 'change' ? 'draft = v' : 'seen = v'}
  action mark(v: bool)
    checked = v
  action slide(v: number)
    amount = v
    reads = reads + 1
  action write
    draft = "D"
    ticks = ticks + 1
  action tick
    ticks = ticks + 1
  action round
    amount = 3
  action missing
    choice = "missing"
  action keyed(key: string)
    seen = key
${timer ? '  task once mount\n    after(300,write)\n' : ''}  view
    column
${field ? `      ${states[kind]} testId="field" aria-label="Draft"\n` : ''}      column testId="ancestor"
        text "Control"
${sibling === 'none' ? '' : `        ${discrete[sibling].replaceAll('\n        option', '\n          option')}\n`}      button press=write${key ? ' keyup=keyed' : ''} testId="write"
        text "Write"
      button press=tick testId="tick"
        text "Tick"
      button press=round testId="round"
        text "Round"
      button press=missing testId="missing"
        text "Missing"
      text draft testId="draft"
      text seen testId="seen"
      text changes testId="changes"
      text \`${'${reads}'}\` testId="reads"
      text \`${'${ticks}'}\` testId="ticks"
`;
}

let root, server, chromium, firefox;
const publications = new Map();
beforeAll(async () => {
  root = mkdtempSync(join(tmpdir(), 'exact-control-returns-'));
  server = Bun.serve({hostname:'127.0.0.1',port:0, fetch(request) {
    const url = new URL(request.url);
    if (url.pathname === '/away') return new Response('<title>Away</title>');
    const file = publications.get(url.pathname);
    return file ? new Response(Bun.file(file), {headers:{'content-type':'text/html'}})
      : new Response(null, {status:404});
  }});
  chromium = await suiteBrowser('chromium', {needs:['bfcache'], ignoreDefaultArgs:['--disable-back-forward-cache']});
  firefox = await suiteBrowser('firefox');
}, 30000);
afterAll(async () => {
  await chromium?.close();
  await firefox?.close();
  server?.stop(true);
  if (root) rmSync(root, {recursive:true, force:true});
});
function publish(name, mode, source) {
  const app = join(root, name + '-' + mode);
  const out = join(app, 'site');
  if (!publications.has('/' + name + '-' + mode)) {
    mkdirSync(app);
    writeFileSync(join(app, 'app.json'), config);
    writeFileSync(join(app, 'app.contract'), source);
    const build = spawnSync(exact, ['--static-web','build',app,'--out',out,'--json',...(mode === 'development' ? ['--dev'] : [])], {encoding:'utf8'});
    expect(build.status, build.stdout + build.stderr).toBe(0);
    publications.set('/' + name + '-' + mode, join(out, 'index.html'));
    return {url:new URL('/' + name + '-' + mode, server.url).href, findings:JSON.parse(build.stdout).findings};
  }
  return {url:new URL('/' + name + '-' + mode, server.url).href};
}
function seed(source, anchor, replacement) {
  expect(source.split(anchor)).toHaveLength(2);
  return source.replace(anchor, replacement);
}
async function drive(browser, {url}, run, mutate) {
  const page = await browser.newPage();
  const faults = [];
  page.on('pageerror', error => faults.push(error.message));
  try {
    await page.addInitScript(() => {
      window.shows = [];
      addEventListener('pageshow', e => {
        shows.push(e.persisted);
        window.restoredField = document.querySelector('[data-testid=field]')?.value;
      });
      window.inputs = [];
      for (const type of ['compositionstart','compositionend','input','change'])
        addEventListener(type, e => inputs.push([type,e.isTrusted,e.target.value]), true);
    });
    if (mutate) await page.route(url, async route => {
      const original = await route.fetch();
      await route.fulfill({response:original, body:mutate(await original.text())});
    });
    await page.goto(url);
    await page.waitForFunction(() => shows.length);
    await run(page);
  } finally {
    await page.context().close();
    expect(faults).toEqual([]);
  }
}
const field = page => page.getByTestId('field');
const text = (page, id) => page.getByTestId(id).textContent();
async function replace(page, letters) {
  await field(page).selectText();
  await page.keyboard.type(letters);
}
async function compose(cdp, value) {
  await cdp.send('Input.imeSetComposition', {text:value,selectionStart:value.length,selectionEnd:value.length});
}
for (const mode of ['release','development']) {
  test(`1 ${mode} key wiring crosses the control classes`, async () => {
    const failures = [];
    for (const [kind, sibling] of [
      ['controlled','select'], ['both','select'], ['change','range'], ['controlled','checkbox'],
      ['controlled','reader'], ['controlled','range'], ['controlled','none'], ['readonly','select'],
      ['controlled','switch'], ['change','select'], ['editable','checkbox'], ['unbound','reader'],
    ]) for (const key of [false,true]) {
      const id = ['keys',kind,sibling,key].join('-');
      try {
        await drive(chromium, publish(id, mode, fixture(kind,sibling,{key})), async page => {
          if (kind === 'controlled' || kind === 'both') {
            await replace(page, 'B');
            expect(await text(page,'draft')).toBe('B');
          }
          if (key) {
            await page.getByTestId('write').focus();
            await page.keyboard.press('X');
            expect((await text(page,'seen')).toLowerCase()).toBe('x');
          }
        });
      } catch (error) { failures.push([id,String(error)]); }
    }
    expect(failures).toEqual([]);
  }, 30000);
  test(`2 ${mode} unbound fields retain each trusted edit`, async () => {
    await drive(chromium, publish('unbound',mode,fixture('unbound','reader')), async page => {
      await field(page).pressSequentially('abc');
      expect(await page.evaluate(() => inputs)).toEqual(['a','ab','abc'].map(v => ['input',true,v]));
      expect([await field(page).inputValue(),await text(page,'seen'),await text(page,'reads')]).toEqual(['abc','abc','3']);
    });
  });
  test(`3 ${mode} a recreated document delivers restored text`, async () => {
    await drive(chromium, publish('history',mode,fixture('controlled','select')), async page => {
      await replace(page,'B');
      expect(await text(page,'draft')).toBe('B');
      await recreate(page);
      expect(await page.evaluate(() => restoredField)).toBe('B');
      expect([await field(page).inputValue(),await text(page,'draft'),await text(page,'reads')]).toEqual(['B','B','1']);
    });
  });
  test(`3 ${mode} a restored edit whose reader refuses leaves the cold record`, async () => {
    const source = seed(fixture('controlled','select'), '    draft = v\n    reads = reads + 1\n',
      '    draft = v\n    reads = (reads + 1) / ticks\n');
    await drive(chromium, publish('history-refused',mode,source), async page => {
      await page.getByTestId('tick').click();
      await replace(page,'B');
      expect(await text(page,'draft')).toBe('B');
      await recreate(page);
      expect(await page.evaluate(() => restoredField)).toBe('B');
      expect([await field(page).inputValue(),await text(page,'draft'),await text(page,'reads')]).toEqual(['A','A','0']);
      expect(await field(page).evaluate(n => n.model)).toBe('A');
    });
  });
  test(`3 ${mode} the history snapshot delivers the focused field last`, async () => {
    const names = ['alpha','beta','gamma'];
    const source = `component App
  state choice = "b"
  state order = ""
` + names.map(name => `  state ${name} = "A"
`).join('') + names.map(name => `  action edit_${name}(v: string)
    ${name} = v
    order = \`${'${order}'}${name[0]}\`
`).join('') + `  view
    column
      select value=choice aria-label="Choice"
        option "B" value="b"
` + names.map(name => `      input value=${name} input=edit_${name} aria-label="${name}" testId="${name}"
`).join('') + '      text order testId="order"\n';
    await drive(chromium, publish('history-order',mode,source), async page => {
      await page.addInitScript(() => {
        if (performance.getEntriesByType('navigation')[0]?.type === 'back_forward')
          addEventListener('DOMContentLoaded', () => document.querySelector('[data-testid=alpha]').focus());
      });
      for (const name of names) {
        await page.getByTestId(name).selectText();
        await page.keyboard.type(name[0]);
      }
      expect(await text(page,'order')).toBe('abg');
      await recreate(page);
      expect(await page.evaluate(() => document.activeElement.dataset.testid)).toBe('alpha');
      expect(await text(page,'order')).toBe('bga');
      expect(await Promise.all(names.map(name=>page.getByTestId(name).inputValue()))).toEqual(['a','b','g']);
    });
  });
  test(`4 ${mode} a newer composition survives an older timer write`, async () => {
    await drive(chromium, publish('owed',mode,fixture('both','reader',{timer:true})), async page => {
      await field(page).selectText();
      const cdp = await page.context().newCDPSession(page);
      await compose(cdp,'B');
      expect(await text(page,'draft')).toBe('B');
      await page.waitForFunction(() => document.querySelector('[data-testid=draft]').textContent === 'D');
      expect(await field(page).inputValue()).toBe('B');
      await compose(cdp,'C');
      await cdp.send('Input.insertText',{text:'C'});
      await page.keyboard.press('Tab');
      expect(await page.evaluate(() => inputs.filter(([type])=>type==='change'))).toEqual([['change',true,'C']]);
      expect([await text(page,'draft'),await text(page,'reads'),await text(page,'changes')]).toEqual(['C','2','C']);
    });
  });
  for (const engine of ['chromium','firefox']) test(`4 ${mode} ${engine} commits a composition once per editor selection`, async () => {
    for (const sibling of ['select','reader','none']) {
      await drive(engine === 'firefox' ? firefox : chromium,
        publish('commit-' + sibling,mode,fixture('controlled',sibling)), page => compositionOnce(page, engine, sibling));
    }
  });
  for (const engine of ['chromium','firefox']) test(`5 ${mode} ${engine} an overwritten draft does not poison the next edit`, async () => {
    await drive(engine === 'firefox' ? firefox : chromium, publish('edit-number',mode,fixture('change','reader')), async page => {
      await replace(page,'B');
      // A timer or a non-pointer turn writes while the field still holds focus.
      await page.getByTestId('write').evaluate(button=>button.click());
      await page.keyboard.press('Tab');
      expect(await text(page,'changes')).toBe('none');
      // Firefox and Chromium both send a trusted blur change when a capture listener
      // ends propagation of input before the field. The receiving field sees a bare change.
      await field(page).evaluate(n => n.addEventListener('input', e => e.stopImmediatePropagation(), {capture:true,once:true}));
      await replace(page,'C');
      await page.keyboard.press('Tab');
      expect(await page.evaluate(() => inputs.filter(([type])=>type==='change'))).toEqual([['change',true,'D'],['change',true,'C']]);
      expect([await field(page).inputValue(),await text(page,'changes')]).toEqual(['C','C']);
    });
  });
  test(`6a ${mode} editable unread text keeps its marked text until composition ends`, async () => {
    await drive(chromium, publish('editable',mode,fixture('editable','reader',{timer:true})), async page => {
      await field(page).selectText();
      const cdp = await page.context().newCDPSession(page);
      await compose(cdp,'B');
      await page.waitForFunction(() => document.querySelector('[data-testid=draft]').textContent === 'D');
      expect(await field(page).inputValue()).toBe('B');
      await cdp.send('Input.insertText',{text:'B'});
      expect(await field(page).inputValue()).toBe('D');
    });
  });
  test(`6a ${mode} an unread composition with no debt keeps its native value`, async () => {
    await drive(chromium, publish('editable-quiet',mode,fixture('editable','checkbox')), async page => {
      await field(page).selectText();
      const cdp = await page.context().newCDPSession(page);
      await compose(cdp,'B');
      await cdp.send('Input.insertText',{text:'B'});
      expect([await field(page).inputValue(),await text(page,'draft')]).toEqual(['B','A']);
    });
  });
  test(`6b ${mode} a readonly default reports the field and both fixes`, async () => {
    const source = fixture('readonly','reader');
    const line = source.split('\n').findIndex(row => row.includes('testId="field"')) + 1;
    const published = publish('readonly',mode,source);
    await drive(chromium, published, async page => {
      expect(await field(page).getAttribute('readonly')).not.toBeNull();
      await field(page).pressSequentially('B');
      expect(await field(page).inputValue()).toBe('A');
    });
    expect(published.findings).toHaveLength(1);
    expect(published.findings[0].severity).toBe('warning');
    expect(JSON.stringify(published.findings[0])).toContain('add a reader');
    expect(JSON.stringify(published.findings[0])).toContain('readonly=false');
    expect(published.findings[0].range?.line).toBe(line);
  });
  test(`7 ${mode} a stopped bubble cannot hide a checkbox edit`, async () => {
    await drive(chromium, publish('capture',mode,fixture('controlled','checkbox')), settlesStoppedCheckbox);
  });
  test(`7 ${mode} the bubble-only seed misses the checkbox edit`, async () => {
    await expect(drive(chromium, publish('capture',mode,fixture('controlled','checkbox')), settlesStoppedCheckbox,
      html => seed(html, "r.addEventListener('input',controlObserve,true)", "r.addEventListener('input',controlObserve)")))
      .rejects.toThrow('settled checkbox');
  });
  test(`8 ${mode} a kept page visits only its open offers`, async () => {
    for (const count of [8,512]) {
      const source = fixture('controlled','range') + `      for i in range(${count}) key=i
        input type="checkbox" checked=checked aria-label="Retained" testId="retained"
`;
      await drive(chromium, publish('kept-' + count,mode,source), page => keptOffer(page, mode, count));
    }
  });
  test(`8 ${mode} a domain-wide pagehide sweep or missing repair fails the same check`, async () => {
    const source = fixture('controlled','range') + `      for i in range(8) key=i
        input type="checkbox" checked=checked aria-label="Retained" testId="retained"
`;
    const visited = "r.querySelectorAll('input,select')";
    await expect(drive(chromium, publish('kept-8',mode,source), page => keptOffer(page, mode, 8),
      html => seed(html, 'of controlOffers)', 'of ' + (mode === 'development' ? visited : '[]') + ')')))
      .rejects.toThrow(mode === 'development' ? 'kept offer visits' : 'settled kept value');
  });
  test(`9 ${mode} range stepping and a missing select match persist over the next turn`, async () => {
    await drive(chromium, publish('range-normal',mode,fixture('controlled','range')), async page => {
      const range = page.getByTestId('discrete');
      expect(await range.inputValue()).toBe('3');
      expect(await range.evaluate(n=>n.model)).toBe('2');
      await page.getByTestId('round').click();
      expect([await range.inputValue(),await range.evaluate(n=>n.model)]).toEqual(['3','3']);
      await page.getByTestId('tick').click();
      expect([await range.inputValue(),await range.evaluate(n=>n.model)]).toEqual(['3','3']);
    });
    await drive(chromium, publish('select-normal',mode,fixture('controlled','select')), async page => {
      const choice = page.getByTestId('discrete');
      await page.getByTestId('missing').click();
      expect([await choice.inputValue(),await choice.evaluate(n=>n.model)]).toEqual(['','missing']);
      await page.getByTestId('tick').click();
      expect([await choice.inputValue(),await choice.evaluate(n=>n.model)]).toEqual(['','missing']);
    });
  });
  test(`9 ${mode} a changed option projects over an unchanged source list`, async () => {
    const source = `component App
  state keys = ["left","right"]
  state left = "a"
  state choice = "b"
  state ticks = 0
  action swap
    left = "b"
  action remove
    left = "a"
  action tick
    ticks = ticks + 1
  view
    column
      select value=choice aria-label="Choice" testId="discrete"
        for key in keys key=key
          option key value=(key == "left" ? left : "c")
      button press=swap testId="swap"
        text "Swap"
      button press=remove testId="remove"
        text "Remove"
      button press=tick testId="tick"
        text \`${'${ticks}'}\`
`;
    await drive(chromium, publish('stable-options',mode,source), async page => {
      const choice = page.getByTestId('discrete');
      await choice.evaluate(n => {
        window.option = n.options[1];
        window.options = n.options;
        window.optionRows = n._options ?? n._row?.children;
      });
      const read = () => choice.evaluate(n => [n.value,n.model,n.options===window.options,n.options[1]===window.option]);
      expect(await read()).toEqual(['','b',true,true]);
      await page.getByTestId('swap').click();
      expect(await read()).toEqual(['b','b',true,true]);
      console.info(JSON.stringify({mode, retainedOptionRows:await choice.evaluate(n =>
        Array.isArray(window.optionRows) ? (n._options ?? n._row?.children) === window.optionRows : null)}));
      await page.getByTestId('tick').click();
      expect(await read()).toEqual(['b','b',true,true]);
      await page.getByTestId('remove').click();
      expect(await read()).toEqual(['','b',true,true]);
    });
  });
  test(`10 ${mode} the accepted record differs from the normalized startup value`, async () => {
    await drive(chromium, publish('normalized-record',mode,fixture('controlled','range')), normalizedRecord);
  });
  test(`10 ${mode} recording the normalized DOM value skips a later publication`, async () => {
    await expect(drive(chromium, publish('normalized-record',mode,fixture('controlled','range')), normalizedRecord,
      html => seed(html, 'n._painted=n.value;', 'n._painted=n.value;if(n._control===undefined)n.model=n.value;')))
      .rejects.toThrow('later accepted publication');
  });
  test(`10 ${mode} unrelated turns and removals count control searches`, async () => {
    for (const count of [8,512]) {
      const source = seed(fixture('change','reader'), '  view\n', `  state visible = true
  action dismiss
    visible = false
  view
`) + `      if visible
        column testId="removed"
          text "Static content"
          text "More content"
      button press=dismiss testId="dismiss"
        text "Dismiss"
      for i in range(${count}) key=i
        input type="checkbox" checked=checked aria-label="Retained" testId="retained"
`;
      await drive(chromium, publish('removed-' + count,mode,source), page => removedSearches(page, mode, count));
    }
  });
  test(`4 ${mode} the trailing-input seed delivers twice`, async () => {
    await expect(drive(firefox, publish('commit-select',mode,fixture('controlled','select')),
      page => compositionOnce(page, 'firefox', 'select'),
      html => seed(html, 'n._ending=true;', 'n._ending=false;')))
      .rejects.toThrow('composition reader count');
  });
}

async function settlesStoppedCheckbox(page) {
  await page.getByTestId('ancestor').evaluate(n => n.addEventListener('input', e => e.stopPropagation()));
  await page.getByTestId('discrete').click();
  expect(await page.evaluate(() => inputs.filter(([type])=>type==='input').map(([,trusted])=>trusted))).toEqual([true]);
  await page.getByTestId('tick').click();
  expect(await page.getByTestId('discrete').isChecked(), 'settled checkbox').toBe(false);
}

async function recreate(page) {
  await page.evaluate(() => { addEventListener('unload', () => {}); window.oldDocument = true; });
  await page.goto(new URL('/away',server.url).href);
  await page.goBack({waitUntil:'commit',timeout:3000});
  await page.waitForFunction(() => shows.length);
  expect(await page.evaluate(() => [window.oldDocument ?? false,shows.at(-1),performance.getEntriesByType('navigation')[0].type])).toEqual([false,false,'back_forward']);
}

async function normalizedRecord(page) {
  const range = page.getByTestId('discrete');
  expect(await range.inputValue()).toBe('3');
  await range.evaluate(n => { n.value = '9'; });
  expect(await range.inputValue()).toBe('9');
  await page.getByTestId('round').click();
  expect([await range.inputValue(),await range.evaluate(n => n.model)], 'later accepted publication').toEqual(['3','3']);
  await page.getByTestId('tick').click();
  expect([await range.inputValue(),await range.evaluate(n => n.model)]).toEqual(['3','3']);
}

async function removedSearches(page, mode, count) {
  expect(await page.getByTestId('retained').count()).toBe(count);
  await page.evaluate(() => {
    window.controlSearches = [];
    window.start = performance.now();
    const query = Element.prototype.querySelectorAll;
    Element.prototype.querySelectorAll = function(selector) {
      if (/^(?:input|select)(?:, *(?:input|select))*$/.test(selector))
        controlSearches.push(this.dataset.testid ?? this.localName);
      return query.call(this,selector);
    };
  });
  await page.getByTestId('tick').click();
  expect(await page.evaluate(() => controlSearches)).toEqual([]);
  await page.getByTestId('dismiss').click();
  expect(await page.getByTestId('removed').count()).toBe(0);
  const reading = await page.evaluate(() => ({scans:controlSearches,ms:performance.now()-start}));
  expect(reading.scans).toEqual(['removed']);
  console.info(JSON.stringify({mode,retained:count,...reading}));
}

async function keptOffer(page, mode, count) {
  const range = page.getByTestId('discrete');
  expect(await page.getByTestId('retained').count()).toBe(count);
  await range.evaluate(n => {
    let start;
    addEventListener('pagehide', () => start = performance.now(), true);
    addEventListener('pagehide', e => {
      window.kept = [e.persisted,n.value,n._offer == null];
      window.freezeMs = performance.now() - start;
    });
  });
  const {x,y,width,height} = await range.boundingBox();
  const cdp = await page.context().newCDPSession(page);
  const touch = (type, ratio) => cdp.send('Input.dispatchTouchEvent', {type,touchPoints:[{x:x+width*ratio,y:y+height/2}]});
  await touch('touchStart',.35);
  await touch('touchMove',.85);
  expect(await range.inputValue()).toBe('9');
  expect(await page.evaluate(() => inputs.filter(([type])=>type==='input').at(-1))).toEqual(['input',true,'9']);
  await page.goto(new URL('/away',server.url).href);
  await page.goBack({waitUntil:'commit',timeout:3000});
  await page.waitForFunction(() => shows.length > 1, undefined, {timeout:3000});
  expect(await page.evaluate(() => shows.at(-1))).toBe(true);
  expect(await page.evaluate(() => kept), 'settled kept value').toEqual([true,'3',true]);
  expect([await range.inputValue(),await text(page,'reads')]).toEqual(['3','0']);
  const {visits,ms} = await page.evaluate(() => ({visits:document.body.turnWork?.controlFreezeVisits ?? null,ms:freezeMs}));
  expect(visits, 'kept offer visits').toBe(mode === 'development' ? 1 : null);
  console.info(JSON.stringify({mode,retained:count,offers:1,visits,ms}));
}

async function compositionOnce(page, engine, sibling) {
  await field(page).selectText();
  if (engine === 'chromium') {
    const cdp = await page.context().newCDPSession(page);
    await compose(cdp,'B');
    await cdp.send('Input.insertText',{text:'B'});
  } else {
    await page.keyboard.insertText('B');
  }
  const events = await page.evaluate(() => inputs.filter(([type]) => type !== 'change'));
  expect(events.filter(([type]) => type === 'input').every(([,trusted]) => trusted), sibling).toBe(true);
  expect(events.some(([type]) => type === 'compositionend'), sibling).toBe(true);
  if (engine === 'firefox') {
    expect(events.map(([type]) => type), sibling).toEqual(['compositionstart','compositionend','input']);
    expect(events.every(([,trusted]) => trusted), sibling).toBe(true);
  }
  expect([await field(page).inputValue(),await text(page,'reads')], sibling + ' composition reader count').toEqual(['B','1']);
  await page.keyboard.type('C');
  expect([await field(page).inputValue(),await text(page,'reads')], sibling).toEqual(['BC','2']);
}

test('3 development visits the restored controls in one scan at both sizes', async () => {
  for (const count of [8,512]) {
    const source = fixture('controlled','select') + `      for i in range(${count}) key=i
        input type="checkbox" checked=checked aria-label="Retained" testId="retained"
`;
    const published = publish('restore-scan-' + count,'development',source);
    await drive(chromium, published, page => historyScans(page, count));
    if (count === 8) {
      const scan = "r.querySelectorAll('input,select')";
      await expect(drive(chromium, published, page => historyScans(page, count),
        html => seed(html, scan, '(' + scan + ',' + scan + ')')))
        .rejects.toThrow('history control scans');
    }
  }
});

async function historyScans(page, count) {
  await page.addInitScript(() => {
    if (performance.getEntriesByType('navigation')[0]?.type !== 'back_forward') return;
    window.historyReads = [];
    let started;
    addEventListener('pageshow', () => started = performance.now(), true);
    const query = Element.prototype.querySelectorAll;
    Element.prototype.querySelectorAll = function(selector) {
      const nodes = query.call(this, selector);
      if (selector === 'input,select') historyReads.push(nodes.length);
      return nodes;
    };
    addEventListener('DOMContentLoaded', () => addEventListener('pageshow', () => {
      window.historyMs = performance.now() - started;
    }));
  });
  await replace(page,'B');
  expect(await text(page,'draft')).toBe('B');
  await recreate(page);
  expect([await field(page).inputValue(),await text(page,'draft'),await text(page,'reads')]).toEqual(['B','B','1']);
  const reading = await page.evaluate(() => ({scans:historyReads,ms:historyMs}));
  expect(reading.scans, 'history control scans').toEqual([count + 2]);
  console.info(JSON.stringify({retained:count, ...reading}));
}

test('6b repository publications enumerate the fields that default to readonly', async () => {
  const list = [];
  const counts = {};
  const apps = [...new Bun.Glob('**/app.json').scanSync({cwd:'apps'})].sort();
  expect(apps.length).toBeGreaterThanOrEqual(47);
  for (const mode of ['release','development']) {
    let published = 0;
    for (const [i, manifest] of apps.entries()) {
      const app = join('apps',manifest.slice(0,-'/app.json'.length));
      const out = join(root, `inventory-${mode}-${i}`);
      const build = spawnSync(exact, ['--static-web','build',app,'--out',out,'--json',...(mode === 'development' ? ['--dev'] : [])], {encoding:'utf8'});
      const receipt = JSON.parse(build.stdout);
      if (receipt.exit_code) continue;
      published++;
      for (const finding of receipt.findings.filter(d => d.id === 'web.control-readonly')) {
        expect(finding.range?.line, app).toBeGreaterThan(0);
        list.push(`${mode} ${finding.range.file}:${finding.range.line}:${finding.range.column}`);
      }
    }
    counts[mode] = published;
    expect(published, mode).toBeGreaterThanOrEqual(47);
  }
  expect(new Set(list).size).toBe(list.length);
  console.info(JSON.stringify({readonly:list.sort(), apps:apps.length, published:counts}));
}, 120000);
