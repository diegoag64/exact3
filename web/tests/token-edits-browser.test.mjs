import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { cdpBrowser } from '../../tools/browser/launch.mjs';
import { fixtureReady } from './support/browser.mjs';

const sizes = [0, 8, 64, 512];
let browser, server, temp, fixture, transform;
beforeAll(async () => {
  temp = mkdtempSync(resolve(tmpdir(), 'exact-token-edits-'));
  const child = Bun.spawn(['cargo', 'test', '-q', '-p', 'exact-static-web', '--test', 'token_edits'], {
    env: { ...process.env, CARGO_INCREMENTAL: '0', EXACT_TOKEN_EDIT_PUBLICATIONS: temp },
    stdout: 'inherit',
    stderr: 'inherit',
  });
  expect(await child.exited).toBe(0);
  server = Bun.serve({
    hostname: '127.0.0.1', port: 0,
    fetch: () => new Response(transform ? transform(readFileSync(fixture, 'utf8')) : Bun.file(fixture), {
      headers: { 'content-type': 'text/html' },
    }),
  });
  browser = await cdpBrowser();
}, 180000);

afterAll(async () => {
  await browser?.close();
  server?.stop(true);
  if (temp) rmSync(temp, { recursive: true, force: true });
});

async function page(size, publication, check, cold = false, { inject, mutate } = {}) {
  const { targetId, sessionId } = await browser.page();
  const send = (method, params) => browser.cdp.send(method, params, sessionId);
  const evaluate = async expression => {
    const answer = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (answer.exceptionDetails) throw Error(JSON.stringify(answer.exceptionDetails));
    return answer.result.value;
  };
  fixture = resolve(temp, String(size), publication, 'index.html');
  transform = mutate;
  const url = server.url.href;
  try {
    if (cold) await send('Emulation.setScriptExecutionDisabled', { value: true });
    if (inject) {
      await send('Page.enable', {});
      await send('Page.addScriptToEvaluateOnNewDocument', { source: inject });
    }
    const navigation = await send('Page.navigate', { url });
    expect(navigation.errorText).toBeUndefined();
    await fixtureReady({ evaluate }, 'edit fixture',
      `location.href===${JSON.stringify(url)}&&document.readyState==='complete'&&!!document.querySelector('[data-testid]')`);
    if (!cold && publication.startsWith('development')) {
      expect(await evaluate('!!document.body.sessionHost'), 'development fixture installed its session surface').toBe(true);
    }
    return await check(evaluate, send);
  } finally {
    transform = undefined;
    await browser.cdp.send('Target.closeTarget', { targetId });
  }
}

const observation = `(() => {
  const node = id => document.querySelector('[data-testid=' + id + ']');
  return {
    opacity: getComputedStyle(node('starter-primary')).opacity,
    count: node('starter-count').textContent,
    retained: document.querySelectorAll('[data-testid^=retained-]').length,
  };
})()`;
const tableFor = size => JSON.parse(readFileSync(resolve(temp, String(size), 'edit.json')));

// Classify against nodes captured before the edit, so the observer adds no attribute reads.
function countEdit(apply) {
  const retained = new Set(document.querySelectorAll('[data-testid^=retained-]'));
  const seen = new Set(), original = Element.prototype.getAttribute;
  const dataset = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'dataset');
  const observer = new MutationObserver(() => {});
  observer.observe(document.body, { subtree: true, attributes: true, attributeFilter: ['style'] });
  const takeRecords = MutationObserver.prototype.takeRecords;
  let reads = 0, attributeReads = 0, drains = 0;
  MutationObserver.prototype.takeRecords = function () {
    if (this !== observer) drains++;
    return takeRecords.call(this);
  };
  Element.prototype.getAttribute = function (name) {
    attributeReads++;
    if (retained.has(this)) {
      seen.add(this);
      reads++;
    }
    return original.call(this, name);
  };
  Object.defineProperty(HTMLElement.prototype, 'dataset', {
    ...dataset,
    get() {
      if (retained.has(this)) seen.add(this);
      return dataset.get.call(this);
    },
  });
  const start = performance.now();
  let records;
  try {
    apply();
  } finally {
    records = observer.takeRecords();
    observer.disconnect();
    MutationObserver.prototype.takeRecords = takeRecords;
    Element.prototype.getAttribute = original;
    Object.defineProperty(HTMLElement.prototype, 'dataset', dataset);
  }
  const writes = records.map(m => m.target.dataset.testid);
  return { visits: seen.size, reads, attributeReads, drains, writes, ms: performance.now() - start };
}

async function apply(size, seed = false) {
  return page(size, 'development', async evaluate => {
    expect(await evaluate(observation)).toEqual({ opacity: '1', count: '0 actions', retained: size });
    const { styles, sites } = tableFor(size);
    const result = await evaluate(`(() => {
      const host = document.body.sessionHost, node = host.node('starter-primary');
      node.click();
      const applied = host.frame().at.applied;
      const work = (${countEdit})(() => {
        host.setTokens(${JSON.stringify(styles)}, ${JSON.stringify(sites)});
        if (${seed}) {
          for (const row of document.querySelectorAll('[data-testid^=retained-]')) row.getAttribute('style');
        }
      });
      return { ...work,
        revision: host.frame().at.applied - applied, same: node === host.node('starter-primary') };
    })()`);
    expect(result.revision).toBe(1);
    expect(result.writes).toEqual(['starter-primary']);
    expect(result.same).toBe(true);
    expect(await evaluate(observation)).toEqual({ opacity: '0.8', count: '1 action', retained: size });
    await evaluate("document.body.sessionHost.node('starter-primary').click()");
    expect(await evaluate(observation)).toEqual({ opacity: '0.8', count: '2 actions', retained: size });
    return { size, ...result };
  });
}

function law(rows) {
  const extra = rows.filter(({ visits, reads, attributeReads, drains }) => visits || reads || attributeReads || drains > 2);
  expect(extra, 'edit work on unchanged rows').toEqual([]);
}

test('one changed node-style record visits only its mounted readers', async () => {
  const rows = [];
  for (const size of sizes) rows.push(await apply(size));
  console.info('TOKEN_EDIT_WORK=' + JSON.stringify(rows));
  law(rows);
}, 30000);

test('a changed keyed node-style record reaches its mounted readers', async () => {
  const work = [];
  for (const size of [8, 64, 512]) {
    const fixture = 'keyed-' + size, table = tableFor(fixture);
    await page(fixture, 'development', async evaluate => {
      const outcome = await evaluate(`(() => {
        const host = document.body.sessionHost, first = host.node('draft-0'), second = host.node('draft-1');
        const scroller = host.node('scroll-home');
        const click = id => host.node(id).click(), apply = () => host.setTokens(...${JSON.stringify([table.styles, table.sites])});
        const retained = document.querySelectorAll('[data-testid^=retained-]').length;
        click('remove');
        scroller.scrollTop = 4;
        const scrollBefore = scroller.scrollTop;
        const accepted = (${countEdit})(apply);
        const scrollAfter = scroller.scrollTop;
        const after = [first.isConnected, first.style.opacity, second.style.opacity];
        click('restore');
        return {retained, accepted, after, scrollBefore, scrollAfter,
          remounted: host.node('draft-0').style.opacity, same: second===host.node('draft-1')};
      })()`);
      expect(outcome.retained).toBe(size);
      expect(outcome.accepted.writes).toEqual(['draft-1']);
      expect(outcome.after).toEqual([false, '1', '0.8']);
      expect(outcome.scrollBefore).toBeGreaterThan(0);
      expect(outcome.scrollAfter).toBe(outcome.scrollBefore);
      expect(outcome.remounted).toBe('0.8');
      expect(outcome.same).toBe(true);
      work.push({ size, ...outcome.accepted });
    });
    for (const cold of [true, false]) {
      await page(fixture, 'release-edited', async evaluate => {
        const read = `[...document.querySelectorAll('[data-testid^=draft-]')].map(node=>getComputedStyle(node).opacity)`;
        expect(await evaluate(read)).toEqual(['0.8', '0.8']);
        if (!cold) {
          await evaluate("document.querySelector('[data-testid=remove]').click()");
          expect(await evaluate(read)).toEqual(['0.8']);
          await evaluate("document.querySelector('[data-testid=restore]').click()");
          expect(await evaluate(read)).toEqual(['0.8', '0.8']);
        }
      }, cold);
    }
  }
  console.info('TOKEN_EDIT_KEYED=' + JSON.stringify(work));
  law(work);
}, 30000);

test('invalid tables and a real document reload leave the edit unapplied', async () => {
  const { styles, sites } = tableFor(0);
  await page(0, 'development', async (evaluate, send) => {
    const attempts = await evaluate(`(() => {
      const host = document.body.sessionHost, node = host.node('starter-primary');
      const trace = () => host.styleTrace('starter-primary', 'opacity');
      const read = () => ({ applied: host.frame().at.applied, opacity: node.style.opacity, trace: trace() });
      const before = read(), styles = ${JSON.stringify(styles)}, sites = ${JSON.stringify(sites)};
      const attempt = table => {
        try { host.setTokens(table, sites); return { result: 'accepted', after: read() }; }
        catch (error) { return { result: error.message, after: read() }; }
      };
      addEventListener('pagehide', event => {
        sessionStorage.setItem('aborted-edit', JSON.stringify({ persisted: event.persisted, ...attempt(styles) }));
      }, { once: true });
      return { before, invalid: attempt({ ...styles, invalid: false }) };
    })()`);
    expect(attempts.invalid.result).toContain('Invalid development style table');
    expect(attempts.invalid.after).toEqual(attempts.before);
    await send('Page.reload');
    await fixtureReady({ evaluate }, 'reloaded page records aborted edit', "!!sessionStorage.getItem('aborted-edit')");
    const aborted = await evaluate("JSON.parse(sessionStorage.getItem('aborted-edit'))");
    expect(aborted.persisted).toBe(false);
    expect(aborted.result).toContain('The page has gone away');
    expect(aborted.after).toEqual(attempts.before);
  });
}, 30000);

test('an added retained-row walk fails the edit cost law', async () => {
  const row = await apply(64, true);
  expect(row.visits).toBe(64);
  expect(() => law([row])).toThrow('edit work on unchanged rows');
}, 30000);

test('edited development and release pages present the rebuilt value before and after activation', async () => {
  for (const size of sizes) {
    for (const publication of ['development-edited', 'release-edited']) {
      for (const cold of [true, false]) {
        await page(size, publication, async evaluate => {
          expect(await evaluate(observation)).toEqual({ opacity: '0.8', count: '0 actions', retained: size });
          if (!cold) {
            await evaluate("document.querySelector('[data-testid=starter-primary]').click()");
            expect(await evaluate(observation)).toEqual({ opacity: '0.8', count: '1 action', retained: size });
          }
        }, cold);
      }
    }
  }
}, 30000);

test('authored table markers survive a kept padding edit and a rebuilt publication', async () => {
  const table = tableFor('marker');
  const read = `(() => {
    const node = id => document.querySelector('[data-testid=' + id + ']');
    return [getComputedStyle(node('main')).paddingTop, node('increment').textContent, node('count').textContent];
  })()`;
  const marker = 'hostSites=authored let hostStyles=authored';
  await page('marker', 'development', async evaluate => {
    expect(await evaluate(read)).toEqual(['12px', marker, '0']);
    await evaluate(`document.body.sessionHost.setTokens(...${JSON.stringify([table.styles, table.sites])})`);
    await evaluate("document.querySelector('[data-testid=increment]').click()");
    expect(await evaluate(read)).toEqual(['16px', marker, '1']);
  });
  for (const cold of [true, false]) {
    await page('marker', 'release-edited', async evaluate => {
      expect(await evaluate(read)).toEqual(['16px', marker, '0']);
      if (!cold) {
        await evaluate("document.querySelector('[data-testid=increment]').click()");
        expect(await evaluate(read)).toEqual(['16px', marker, '1']);
      }
    }, cold);
  }
}, 30000);

function once(html, anchor, replacement) {
  expect(html.split(anchor).length, 'edit seed anchor occurs once').toBe(2);
  return html.replace(anchor, replacement);
}
function probe(html) {
  return once(html, 'r.sessionHost={', `r.tokenProbe={
    patch:hostStyleCommit(rows=>patch(r,rows)), view:()=>view(), turn:()=>turn(()=>{}),
    size:()=>Object.values(hostReaders).reduce((sum,readers)=>sum+readers.size,0),
    checks:()=>readerChecks, observer:mountObserver
  };r.sessionHost={`);
}
const edit = name => {
  const { styles, sites } = tableFor(name);
  return `host.setTokens(${JSON.stringify(styles)},${JSON.stringify(sites)})`;
};
const host = 'const host=document.body.sessionHost,probe=document.body.tokenProbe;';
const coldSession = 'globalThis.exactSessionCold=true;';
const firstOpacity = `getComputedStyle(document.querySelector('[data-testid=first-site]')).opacity`;

async function coldCounter(mutate) {
  const fixture = 'cold-counter';
  const read = `(() => {
    const button = document.querySelector('[data-testid=increment]');
    return [getComputedStyle(button).opacity, document.querySelector('[data-testid=count]').textContent];
  })()`;
  await page(fixture, 'development', async evaluate => {
    expect(await evaluate(read)).toEqual(['1', '0']);
    expect(await evaluate(`(()=>{${host}${edit(fixture)};return host.open('/');})()`)).toEqual({Ok:'/'});
    await evaluate("document.querySelector('[data-testid=increment]').click()");
    expect(await evaluate(read), 'the cold edit installs the click handler').toEqual(['0.8', '1']);
  }, false, { inject: coldSession, mutate });
  for (const cold of [true, false]) {
    await page(fixture, 'release-edited', async evaluate => {
      expect(await evaluate(read)).toEqual(['0.8', '0']);
      if (!cold) {
        await evaluate("document.querySelector('[data-testid=increment]').click()");
        expect(await evaluate(read)).toEqual(['0.8', '1']);
      }
    }, cold);
  }
}

test('a cold standalone edit installs the handlers before the first open', () => coldCounter());

function differingServer(html, extra) {
  const pair = /(<div data-k="n3" data-testid="first-site"[^>]*>First<\/div>)(<div data-k="n4" data-testid="second-site"[^>]*>Second<\/div>)/g;
  expect([...html.matchAll(pair)]).toHaveLength(1);
  return html.replace(pair, (_, first, second) =>
    extra ? first + '<div data-testid="extra">Extra</div>' + second : second + first);
}

const siteRows = `[...document.querySelectorAll('[data-testid="first-site"],[data-testid="second-site"],[data-testid="extra"]')]
  .map(n=>[n.dataset.testid,n.textContent,getComputedStyle(n).opacity])`;
const editedSites = [['first-site', 'First', '0.8'], ['second-site', 'Second', '0.6']];

test('a cold edit repairs misordered siblings and extra server children', async () => {
  for (const extra of [false, true]) {
    await page('index-8', 'development', async evaluate => {
      expect((await evaluate(siteRows)).map(r=>r[0])).toEqual(extra
        ? ['first-site','extra','second-site'] : ['second-site','first-site']);
      await evaluate(`(()=>{${host}${edit('index-8')}})()`);
      expect(await evaluate(siteRows), 'the edit presents the client rows in order').toEqual(editedSites);
    }, false, { inject: coldSession, mutate: html => differingServer(html, extra) });
  }
  for (const cold of [true, false]) {
    await page('index-8', 'release-edited', async evaluate => {
      expect(await evaluate(siteRows)).toEqual(editedSites);
    }, cold);
  }
});

test('a reader removed or adopted away takes the current style when it returns', async () => {
  const fixture = 'index-8';
  for (const adopt of [false, true]) {
    for (const remove of [false, true]) {
      await page(fixture, 'development', async evaluate => {
        const result = await evaluate(`(()=>{${host}
          const mount=host.node('index-main'), old=host.node('first-site'), site=old.dataset.site;
          const {styles,sites}=${JSON.stringify(tableFor(fixture))};
          host.setTokens({[site]:'color:#111;opacity:1;'},sites);
          styles[site]='color:#111;'+styles[site];
          if(${remove})styles[site]=styles[site].replace(/opacity:[^;]+;/,'');
          if(${adopt})document.implementation.createHTMLDocument().adoptNode(old);
          else old.remove();
          host.setTokens(styles,sites);
          mount.prepend(old);
          styles[site]='color:#222;'+(${remove}?'':'opacity:0.7;');
          host.setTokens(styles,sites);
          return [...mount.querySelectorAll('[data-testid=first-site]')]
            .map(n=>[n.style.opacity,getComputedStyle(n).color]);
        })()`);
        expect(result, 'the returned reader has only the current declarations').toEqual([[remove?'':'0.7','rgb(34, 34, 34)']]);
      });
    }
  }
});

test('a nested publication with the same style sites receives no outer writes', async () => {
  const fixture = 'marker';
  const nested = readFileSync(resolve(temp,fixture,'development','index.html'),'utf8');
  await page(fixture, 'development', async evaluate => {
    const result = await evaluate(`(()=>{${host}
      const inner=document.createElement('section'), outer=host.node('main');
      const source=new DOMParser().parseFromString(${JSON.stringify(nested)},'text/html');
      const script=document.createElement('script');script.textContent=source.body.querySelector('script').textContent;
      source.body.querySelector('script').remove();
      inner.append(...source.body.children);outer.append(inner);inner.append(script);
      const reader=inner.sessionHost.node('main');
      if(reader.dataset.site!==outer.dataset.site)throw Error('Expected the same style site in both publications');
      ${edit(fixture)};
      return [outer.style.paddingTop,reader.style.paddingTop];
    })()`);
    expect(result).toEqual(['16px','12px']);
  });
});

function commitProbe(html) {
  return once(html, 'function commitView(){', 'function commitView(){fullPasses++;');
}

test('a refused turn leaves pending foreign changes for the next edit', async () => {
  const fixture = 'cold-counter';
  await page(fixture, 'development', async evaluate => {
    const result = await evaluate(`(()=>{${host}
      const root=host.node('main'), extra=document.createElement('aside');
      const button=host.node('increment'), before=host.frame().at.applied, passes=fullPasses;
      root.append(extra);
      host.node('refuse').click();
      const refused=host.frame(), unchanged=extra.isConnected&&button.style.opacity==='1';
      ${edit(fixture)};
      button.click();
      return {verdict:refused.verdict,unchanged,revision:refused.at.applied-before,
        passes:fullPasses-passes,detached:!extra.isConnected,shown:button.style.opacity,count:host.node('count').textContent};
    })()`);
    expect(result).toEqual({verdict:'CommitRefused',unchanged:true,revision:0,passes:2,detached:true,shown:'0.8',count:'1'});
  }, false, { inject: 'self.fullPasses=0;', mutate: commitProbe });
  await page(fixture, 'release-edited', async evaluate => {
    const text = "document.querySelector('[data-testid=count]').textContent";
    await evaluate("document.querySelector('[data-testid=refuse]').click()");
    expect(await evaluate(text)).toBe('0');
    await evaluate("document.querySelector('[data-testid=increment]').click()");
    expect(await evaluate(text)).toBe('1');
  });
});

test('without a mutation observer an edit still uses the full pass', async () => {
  const fixture = 'marker';
  await page(fixture, 'development', async evaluate => {
    expect(await evaluate(`(()=>{${host}const before=fullPasses;${edit(fixture)};
      return [fullPasses-before,host.node('main').style.paddingTop];})()`)).toEqual([1,'16px']);
  }, false, { inject: 'self.MutationObserver=undefined;self.fullPasses=0;', mutate: commitProbe });
});

async function nestedCommit(mutate) {
  const fixture = 'marker';
  await page(fixture, 'development', async evaluate => {
    const result = await evaluate(`(()=>{${host}
      const root=host.node('main'), original=root.setAttribute;
      root.append(document.createElement('aside'));
      let nested;
      root.setAttribute=function(name,value){
        if(name==='style'&&nested===undefined){
          nested='Pending';nested=probe.turn();
        }
        original.call(this,name,value);
      };
      const start=fullPasses;
      try{${edit(fixture)};}finally{root.setAttribute=original;}
      const outer=fullPasses-start, {styles,sites}=${JSON.stringify(tableFor(fixture))};
      styles[root.dataset.site]=styles[root.dataset.site].replace('padding-top:16px','padding-top:17px');
      host.setTokens(styles,sites);
      return {nested,outer,next:fullPasses-start-outer,padding:root.style.paddingTop};
    })()`);
    expect(result, 'a nested commit leaves the next edit on the full path')
      .toEqual({nested:'Accepted',outer:2,next:1,padding:'17px'});
  }, false, { inject: 'self.fullPasses=0;', mutate: html=>commitProbe(probe(mutate(html))) });
}

test('only the outer publisher commit drains records during a nested turn', async () => {
  await nestedCommit(html=>html);
  await expect(nestedCommit(html=>once(html,'if(hostPatching){hostForeign=true;', 'if(hostPatching){')))
    .rejects.toThrow('a nested commit leaves the next edit on the full path');
});

async function disconnectCallback(operation, mutate=commitProbe) {
  const fixture = 'marker';
  await page(fixture, 'development', async evaluate => {
    const result = await evaluate(`(()=>{${host}
      const root=host.node('main'), added=document.createElement('aside');
      customElements.define('foreign-removal',class extends HTMLElement{
        disconnectedCallback(){root.append(added);}
      });
      const foreign=document.createElement('foreign-removal'), count=host.node('count');
      if(${JSON.stringify(operation)}==='move'){
        count.attachShadow({mode:'open'}).append(foreign);
        const [row]=probe.view();
        probe.patch([{...row,children:row.children.toReversed()}]);
      }else{
        (${JSON.stringify(operation)}==='text'?count:root).append(foreign);
        ${edit(fixture)};
      }
      const inserted=added.isConnected;
      const before=fullPasses, {styles,sites}=${JSON.stringify(tableFor(fixture))};
      styles[root.dataset.site]=styles[root.dataset.site].replace('padding-top:16px','padding-top:17px');
      host.setTokens(styles,sites);
      return {inserted,passes:fullPasses-before,removed:!added.isConnected,padding:root.style.paddingTop};
    })()`);
    expect(result, 'a disconnect callback leaves the next edit on the full path')
      .toEqual({inserted:true,passes:1,removed:true,padding:'17px'});
  }, false, { inject: 'self.fullPasses=0;', mutate: html=>probe(mutate(html)) });
}

test('a foreign mutation in a native disconnect callback survives the publisher drain', async () => {
  for(const operation of ['remove','move','text']){
    await disconnectCallback(operation);
    await expect(disconnectCallback(operation,html=>commitProbe(once(html,
      'if(mountObserver.takeRecords().length>records)hostForeign=true;',
      'mountObserver.takeRecords();'))))
      .rejects.toThrow('a disconnect callback leaves the next edit on the full path');
  }
});

test('a reader moved into a shadow root is outside the full pass', async () => {
  await page('index-8', 'development', async evaluate => {
    const result = await evaluate(`(()=>{${host}
      const mount=host.node('index-main'), reader=host.node('first-site');
      const shadow=mount.attachShadow({mode:'open'});shadow.append(document.createElement('slot'),reader);
      const before=fullPasses;
      ${edit('index-8')};
      return [fullPasses-before,reader.style.opacity,host.node('first-site')?.style.opacity];
    })()`);
    expect(result).toEqual([1,'1','0.8']);
  }, false, { inject: 'self.fullPasses=0;', mutate: commitProbe });
});

async function viewportReaders(sizes, mutate=commitProbe) {
  const rows = [];
  for (const size of sizes) {
    const fixture = 'viewport-'+size;
    await page(fixture, 'development', async evaluate => {
      const work = await evaluate(`(()=>{${host}
        const mount=host.node('viewport-main'), old=host.node('viewport-row');
        const shadow=mount.attachShadow({mode:'open'});shadow.append(document.createElement('slot'),old);
        const before=fullPasses, start=performance.now();
        ${edit(fixture)};
        const full=fullPasses-before, fresh=host.node('viewport-row');
        const {styles,sites}=${JSON.stringify(tableFor(fixture))};
        const reader=styles[fresh.dataset.site].replace(/opacity:[^;]+;/,'opacity:0.7;');
        let reads=0;
        const read=Element.prototype.getAttribute;
        Element.prototype.getAttribute=function(name){reads++;return read.call(this,name);};
        try{host.setTokens({[fresh.dataset.site]:reader},sites);}
        finally{Element.prototype.getAttribute=read;}
        return {full,fast:fullPasses-before-full,reads,kept:shadow.contains(old),shadow:old.style.opacity,
          live:[...mount.querySelectorAll('[data-testid="viewport-row"]')].map(n=>n.style.opacity),
          ms:performance.now()-start};
      })()`);
      expect(work, 'the publisher replaces a light-DOM reader without writing into the shadow root')
        .toMatchObject({full:1,fast:0,reads:0,kept:true,shadow:'1',live:Array(size).fill('0.7')});
      rows.push({size,full:work.full,fast:work.fast,reads:work.reads,ms:work.ms});
    }, false, { inject: 'self.fullPasses=0;', mutate });
    for (const cold of [true,false]) {
      await page(fixture, 'release-edited', async evaluate => {
        expect(await evaluate(`[...document.querySelectorAll('[data-testid="viewport-row"]')].map(n=>n.style.opacity)`))
          .toEqual(Array(size).fill('0.8'));
      }, cold);
    }
  }
  console.info('TOKEN_STYLE_VIEWPORT='+JSON.stringify(rows));
}

test('a full pass rebuilds the light-DOM readers of viewport ranges', async () => {
  await viewportReaders([8,64,512]);
  await expect(viewportReaders([8],html=>commitProbe(once(html,
    'if(hostFullStyle&&parent._slots)return viewportMounted(parent);',''))))
    .rejects.toThrow('the publisher replaces a light-DOM reader without writing into the shadow root');
}, 30000);

test('a pending 5,000-node foreign insertion costs one full pass', async () => {
  await page(64, 'development', async evaluate => {
    const work = await evaluate(`(()=>{${host}
      const subtree=document.createElement('section'), mount=host.node('starter');
      for(let i=0;i<5000;i++)subtree.append(document.createElement('div'));
      const before=fullPasses;
      mount.append(subtree);
      const first=(${countEdit})(()=>{${edit(64)}});
      const after=fullPasses;
      const {styles,sites}=${JSON.stringify(tableFor(64))};
      const button=host.node('starter-primary');
      styles[button.dataset.site]=styles[button.dataset.site].replace(/opacity:[^;]+;/, 'opacity:0.7;');
      const next=(${countEdit})(()=>host.setTokens(styles,sites));
      return {first,next,foreign:after-before,clean:fullPasses-after,children:subtree.childElementCount,
        detached:!subtree.isConnected,opacity:button.style.opacity};
    })()`);
    console.info('TOKEN_STYLE_FOREIGN='+JSON.stringify(work));
    expect(work).toMatchObject({foreign:1,clean:0,children:5000,detached:true,opacity:'0.7'});
    expect(work.first.visits).toBe(64);
    law([work.next]);
  }, false, { inject: 'self.fullPasses=0;', mutate: commitProbe });
});

test('the next full pass drops readers left by removing a 10,000-row list', async () => {
  const fixture = 'index-10000';
  await page(fixture, 'development', async evaluate => {
    const counts = await evaluate(`(async()=>{${host}
      const toggle=host.node('toggle'), click=()=>toggle.click();
      const empty=probe.size(), start=performance.now();
      click();await new Promise(queueMicrotask);const mounted=probe.size();
      click();await new Promise(queueMicrotask);const removed=probe.size();
      host.node('index-main').append(document.createElement('aside'));
      ${edit(fixture)};
      return {empty,mounted,removed,settled:probe.size(),ms:performance.now()-start};
    })()`);
    console.info('TOKEN_STYLE_REMOVED='+JSON.stringify(counts));
    expect(counts.mounted-counts.empty).toBe(10001);
    expect(counts.removed).toBe(counts.mounted);
    expect(counts.settled).toBe(counts.empty);
  }, false, { mutate: probe });
}, 30000);

test('awaited standalone root height edit reaches the release viewport height', async () => {
  const fixture = 'root-height';
  const read = "[document.querySelector('[data-testid=main]').offsetHeight,innerHeight]";
  for (const cold of [true, false]) {
    await page(fixture, 'release-edited', async evaluate => {
      const [height, viewport] = await evaluate(read);
      expect(height).toBe(viewport);
    }, cold);
  }
  await page(fixture, 'development', async evaluate => {
    const [before, viewport] = await evaluate(read);
    expect(before).toBe(80);
    await evaluate(`(()=>{${host}${edit(fixture)}})()`);
    const [after] = await evaluate(read);
    console.info('TOKEN_STYLE_AWAITED='+JSON.stringify({fixture,before,after,viewport}));
    expect(()=>expect(after, 'the kept height reaches the viewport').toBe(viewport))
      .toThrow('the kept height reaches the viewport');
  });
});

async function adoptedReader(mutate) {
  const fixture = 'index-8';
  await page(fixture, 'development', async evaluate => {
    expect(await evaluate(firstOpacity)).toBe('1');
    expect(await evaluate(`(()=>{${host}const node=host.node('first-site');${edit(fixture)};
      return [node===host.node('first-site'),getComputedStyle(node).opacity,host.frame().at.applied];})()`))
      .toEqual([true, '0.8', 1]);
  }, false, { inject: coldSession, mutate });
}
test('adopted style readers take an edit before the first turn', async () => {
  await adoptedReader();
  await expect(adoptedReader(skipForeign))
    .rejects.toThrow(/"0.8"/);
  for (const cold of [true, false]) {
    await page('index-8', 'release-edited', async evaluate => {
      expect(await evaluate(firstOpacity)).toBe('0.8');
    }, cold);
  }
});

function skipForeign(html) {
  return once(html, 'if(hostStyleDirty()){', 'if(false){');
}

async function reusedReader(mutate=probe) {
  const fixture = 'index-8';
  await page(fixture, 'development', async evaluate => {
    const result = await evaluate(`(()=>{${host}
      const first=host.node('first-site'),second=host.node('second-site'),originalKeys=[first.dataset.k,second.dataset.k];
      const [root]=probe.view(), row=root.children.find(row=>row.attrs['data-testid']==='second-site');
      probe.patch([{...root,children:[{...row,key:first.dataset.k}]}]);
      ${edit(fixture)};
      return {same:host.node('second-site')===first,keys:originalKeys,opacity:first.style.opacity};
    })()`);
    expect(result.same).toBe(true);
    expect(new Set(result.keys).size).toBe(2);
    expect(result.opacity, 'the reused node reads the edited new site').toBe('0.6');
  }, false, { mutate });
}
test('a reused key moves its style reader to the current site', async () => {
  await reusedReader();
  await expect(reusedReader(html=>probe(once(html,'if(old)hostDropStyle(old,node);','if(old)return;'))))
    .rejects.toThrow('the reused node reads the edited new site');
  await page('index-8', 'release-edited', async evaluate => {
    expect(await evaluate(`getComputedStyle(document.querySelector('[data-testid=second-site]')).opacity`)).toBe('0.6');
  });
});

async function clonedReader(mutate) {
  const fixture = 'index-8';
  await page(fixture, 'development', async evaluate => {
    const result = await evaluate(`(()=>{${host}
      const mount=host.node('index-main'),before=host.node('first-site'),clone=before.cloneNode(true);
      const at=host.frame().at.applied;
      mount.replaceChildren(clone);
      ${edit(fixture)};
      return [host.node('first-site')===clone,before.style.opacity,clone.style.opacity,host.frame().at.applied-at];
    })()`);
    expect(result, 'the mounted clone receives the edit').toEqual([true, '1', '0.8', 1]);
  }, false, { mutate });
}
test('replacing a mounted row with its clone preserves the next style edit', async () => {
  await clonedReader();
  await expect(clonedReader(skipForeign))
    .rejects.toThrow('the mounted clone receives the edit');
  await page('index-8', 'release-edited', async evaluate => {
    expect(await evaluate(firstOpacity)).toBe('0.8');
  });
});

async function replacedReaders(mutate=probe) {
  const fixture = 'index-8';
  await page(fixture, 'development', async evaluate => {
    const result = await evaluate(`(async()=>{${host}
      const [root]=probe.view(), subtree=root.children.find(row=>row.attrs['data-testid']==='subtree');
      const replace=()=>{host.node('subtree').textContent='Replacement';};
      const restore=()=>probe.patch([{...root,children:root.children.map(row=>row===subtree?{...row,children:[...row.children]}:row)}]);
      const initial=probe.size();
      const toggle=host.node('toggle');
      for(let i=0;i<1000;i++){
        toggle.click();toggle.click();
        await new Promise(queueMicrotask);
      }
      const entries=probe.size();
      const before=host.node('index-row-0');
      replace();
      ${edit(fixture)};
      const detached=before.style.paddingTop;
      restore();
      return {initial,entries,settled:probe.size(),detached,live:host.node('index-row-0').style.paddingTop};
    })()`);
    console.info('TOKEN_STYLE_TOGGLES='+JSON.stringify(result));
    expect(result.entries, 'the reader index stays bounded across replacements').toBeLessThanOrEqual(2 * result.initial);
    expect(result.detached).toBe('2px');
    expect(result.live).toBe('4px');
  }, false, { mutate });
}
test('publisher toggles cannot retain a growing set of detached style readers', async () => {
  await replacedReaders();
  await expect(replacedReaders(html=>probe(once(html,'function hostPruneStyle(){','function hostPruneStyle(){hostCredits=0;return;'))))
    .rejects.toThrow('the reader index stays bounded across replacements');
}, 30000);

async function hiddenReaders(sizes, mutate) {
  const costs = [];
  const measure = html=>once(probe(mutate?mutate(html):html), 'function hostWrite(records,write){',
    'self.removalWrites=0;function hostWrite(records,write){if(hostPatching)removalWrites++;');
  for (const size of sizes) {
    const fixture = 'index-'+size;
    await page(fixture, 'development', async evaluate => {
      const result = await evaluate(`(()=>{${host}
        const subtree=host.node('subtree'),targets=new Set([subtree,...subtree.querySelectorAll('*')]);
        const getter=Object.getOwnPropertyDescriptor(HTMLElement.prototype,'dataset');
        let visits=0,drains=0;Object.defineProperty(HTMLElement.prototype,'dataset',{...getter,get(){
          const data=getter.get.call(this);
          return targets.has(this)?new Proxy(data,{get(target,key){
            if(key==='site')visits++;
            return Reflect.get(target,key,target);
          }}):data;
        }});
        const takeRecords=MutationObserver.prototype.takeRecords;
        MutationObserver.prototype.takeRecords=function(){
          if(this===probe.observer)drains++;
          return takeRecords.call(this);
        };
        const start=performance.now();
        removalWrites=0;
        try {host.node('toggle').click();}
        finally {
          MutationObserver.prototype.takeRecords=takeRecords;
          Object.defineProperty(HTMLElement.prototype,'dataset',getter);
        }
        return {visits,drains,writes:removalWrites,ms:performance.now()-start,shown:subtree.isConnected};
      })()`);
      costs.push({size, ...result});
    }, false, { mutate:measure });
  }
  console.info('TOKEN_STYLE_HIDE='+JSON.stringify(costs));
  expect(costs.map(({visits,shown})=>({visits,shown})), 'hiding visits no removed style descendants')
    .toEqual(sizes.map(()=>({visits:0,shown:false})));
  expect(costs.filter(({drains,writes})=>writes>2||drains>2*writes+2),
    'hiding takes at most two drains per reentrant write plus two per turn').toEqual([]);
}
test('hiding a subtree does not visit its style readers', async () => {
  await hiddenReaders([8,64,512]);
  await expect(hiddenReaders([64],html=>once(html,'for(const node of old.values())hostRemove(node);',
    'for(const node of old.values()){for(const child of node.querySelectorAll("[data-site]"))void child.dataset.site;hostRemove(node);}')))
    .rejects.toThrow('hiding visits no removed style descendants');
  await expect(hiddenReaders([64],html=>once(html,'if(mountObserver.takeRecords().length>records)hostForeign=true;',
    'if(mountObserver.takeRecords().length>records)hostForeign=true;mountObserver.takeRecords();')))
    .rejects.toThrow('hiding takes at most two drains per reentrant write plus two per turn');
  for (const size of [8,64,512]) {
    const fixture = 'index-'+size;
    await page(fixture, 'release-edited', async evaluate => {
      expect(await evaluate(`document.querySelectorAll('[data-testid^=index-row-]').length`)).toBe(size);
      await evaluate(`document.querySelector('[data-testid=toggle]').click()`);
      expect(await evaluate(`document.querySelectorAll('[data-testid^=index-row-]').length`)).toBe(0);
    });
  }
}, 30000);

test('cold adoption reads no styles and an edit checks only its mounted readers', async () => {
  const measure = html=>probe(once(html,'function hostCurrent(entry,node){',
    'let readerChecks=0;function hostCurrent(entry,node){readerChecks++;'));
  const inject = coldSession + `
    self.styleReads=0;
    const readStyle=Element.prototype.getAttribute;
    Element.prototype.getAttribute=function(name){
      if(name==='style')styleReads++;
      return readStyle.call(this,name);
    };
  `;
  const counts = [];
  for (const size of [8,64,512]) {
    const fixture = 'index-'+size;
    await page(fixture,'development',async evaluate=>{
      const result = await evaluate(`(()=>{${host}
        const cold={entries:probe.size(),reads:styleReads,checks:probe.checks(),ms:performance.now()};
        host.open('/');
        const warm={entries:probe.size(),reads:styleReads,checks:probe.checks()};
        const observer=new MutationObserver(()=>{});
        observer.observe(document.body,{subtree:true,attributes:true,attributeFilter:['style']});
        const start=performance.now();
        ${edit(fixture)};
        const writes=observer.takeRecords().length;observer.disconnect();
        return {cold,warm,edit:{reads:styleReads-warm.reads,checks:probe.checks()-warm.checks,writes,ms:performance.now()-start}};
      })()`);
      counts.push({size,...result});
      expect(result.cold).toMatchObject({entries:0,reads:0,checks:0});
      expect(result.warm.entries).toBe(size+6);
      expect(result.edit).toMatchObject({reads:0,checks:size+2,writes:size+2});
    },false,{inject,mutate:measure});
  }
  console.info('TOKEN_STYLE_INDEX='+JSON.stringify(counts));
}, 30000);

test('a shared style edit checks each changed node-style record', async () => {
  const read = "[...document.querySelectorAll('[data-testid^=shared-]')].map(node=>getComputedStyle(node).paddingTop)";
  const measure = html=>once(html,'const readers=hostReaders[site];','siteLookups++;const readers=hostReaders[site];');
  const counts=[];
  for (const size of [8,64,512]) {
    const fixture = 'shared-'+size;
    await page(fixture,'development',async evaluate=>{
      expect(await evaluate(read)).toEqual(Array(size).fill('12px'));
      const work = await evaluate(`(()=>{${host}const start=performance.now();${edit(fixture)};
        return {lookups:siteLookups,ms:performance.now()-start};})()`);
      expect(await evaluate(read)).toEqual(Array(size).fill('16px'));
      counts.push({size,...work});
    },false,{inject:'self.siteLookups=0;',mutate:measure});
    for (const cold of [true,false]) {
      await page(fixture,'release-edited',async evaluate=>{
        expect(await evaluate(read)).toEqual(Array(size).fill('16px'));
      },cold);
    }
  }
  console.info('TOKEN_STYLE_SHARED='+JSON.stringify(counts));
  expect(counts.map(row=>row.lookups)).toEqual([8,64,512]);
},30000);

async function awaitedStyle(fixture, id, original, rebuilt) {
  const read = `getComputedStyle(document.querySelector('[data-testid=${id}]')).color`;
  const observe = evaluate => evaluate(`[matchMedia('(pointer: none)').matches,${read}]`);
  for (const cold of [true,false]) {
    await page(fixture,'release-edited',async evaluate=>{
      const [pointer,colour] = await observe(evaluate);
      expect(colour).toBe(rebuilt(pointer));
    },cold);
  }
  await page(fixture,'development',async evaluate=>{
    const [pointer,before] = await observe(evaluate);
    expect(before).toBe(original(pointer));
    await evaluate(`(()=>{${host}${edit(fixture)}})()`);
    const after = await evaluate(read);
    console.info('TOKEN_STYLE_AWAITED='+JSON.stringify({fixture,before,after,rebuilt:rebuilt(pointer)}));
    expect(after).toBe(original(pointer));
    expect(()=>expect(after,'a kept edit reaches the rendered colour').toBe(rebuilt(pointer)))
      .toThrow('a kept edit reaches the rendered colour');
  });
}
test('awaited conditional token reaches the edited colour', () =>
  awaitedStyle('conditional-token','awaited-color',()=> 'rgb(29, 78, 216)',()=> 'rgb(185, 28, 28)'));
test('awaited kept edit replaces a pointer stylesheet rule', () =>
  awaitedStyle('pointer-rule','pointer-style',
    none=>none?'rgb(255, 0, 0)':'rgb(0, 0, 255)',
    none=>none?'rgb(0, 128, 0)':'rgb(128, 0, 128)'));
