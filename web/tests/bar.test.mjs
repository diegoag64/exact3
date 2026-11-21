import {test, expect} from 'bun:test';
import {measureBytes, checkReading, codeBytes, codeRequestsFail, routeCodeRequests, pageFor, navigate, summarize, validateCoverage, inputTimings, traceTimes, inputPoint, cacheAccepted, repeatFailures, closureFiles, timingFailures, nominalInputFindings} from './bar-driver.mjs';
import {labHostKey, readBar, readingsPath} from './bar-readings.mjs';

const linuxRecord = () => Object.values(readBar(readingsPath).lab)
  .find(host => host.reading.some(row => row.profile === 'linux_epyc_9454'));

test('paired mobile limits allow measured variation and still refuse slower evaluation', () => {
  const { measures } = readBar();
  const { record, reading } = linuxRecord();
  const route = 'form', profile = 'mobile_lab';
  const previous = reading.find(row => row.route === route && row.profile === profile);
  const ceiling = measures.evaluation[labHostKey(record)].mobile_lab_median_ms[route];
  const row = { route, profile, evaluation_ms: { median: 18.439 } };
  expect(timingFailures(row, previous, measures, record)).toEqual([]);
  expect(timingFailures({ ...row, evaluation_ms: { median: ceiling + 1 } }, previous, measures, record))
    .toEqual([`form/mobile_lab/evaluation_ms: ${ceiling + 1} > ${ceiling}`]);
  expect(timingFailures({ ...row, profile: 'linux_epyc_9454' }, previous, measures, record))
    .toEqual([`form/linux_epyc_9454/evaluation_ms: 18.439 > ${previous.evaluation_ms.ceiling}`]);
});
test('Linux input evidence retains its ceiling and the Mac uses its nominal target', () => {
  const { measures } = readBar();
  const { record, reading } = linuxRecord();
  const route = 'counter', profile = 'linux_epyc_9454';
  const previous = reading.find(row => row.route === route && row.profile === profile);
  const row = { route, profile, 'keyboard-cold': { median: 16.163 } };
  expect(nominalInputFindings(row, measures.inp.mac_target_ms)).toEqual([]);
  expect(nominalInputFindings({ ...row, profile: 'mac' }, measures.inp.mac_target_ms))
    .toEqual(['counter/mac/keyboard-cold: INP 16.163 > 16']);
  expect(timingFailures(row, previous, measures, record)).toEqual([]);
  expect(timingFailures({ ...row, 'keyboard-cold': { median: 34 } }, previous, measures, record))
    .toEqual([`counter/linux_epyc_9454/keyboard-cold: 34 > ${previous['keyboard-cold'].ceiling}`]);
});
test('the recorded bar has a complete set of repeat and Back samples', () => {
  const definition = readBar();
  for (const { reading } of Object.values(readBar(readingsPath).lab)) {
    const profiles = new Set(reading.map(row => row.profile));
    expect(profiles.size).toBe(2);
    expect(profiles.has('mobile_lab')).toBe(true);
    for (const route of definition.route) for (const profile of profiles) {
      const row = reading.find(row => row.route === route.name && row.profile === profile);
      expect(row?.repeat.http_cache, `${route.name}/${profile} HTTP cache`).toHaveLength(definition.measures.lcp.samples);
      expect(row?.repeat.bfcache, `${route.name}/${profile} Back`).toHaveLength(definition.measures.lcp.samples);
    }
  }
});
test('bar counts inline script, all eager assets and one-byte growth through its acceptance path', () => {
  const html = Buffer.from('<script>0</script>');
  const files = new Map([['index.html', html], ['eager.js', Buffer.from('let x=1')], ['style.css', Buffer.from('a{}')], ['state.json', Buffer.from('{}')], ['support.wasm', Buffer.from([0,97,115,109])]]);
  const actual = measureBytes(files, ['index.html', 'eager.js', 'style.css', 'state.json', 'support.wasm']);
  expect(actual.raw).toBe([...files.values()].reduce((n,b) => n+b.length,0));
  expect(actual.script).toBe(8);
  const limits = {...actual};
  expect(checkReading(actual, limits)).toEqual([]);
  files.set('index.html', Buffer.concat([html, Buffer.from(' ')]));
  expect(checkReading(measureBytes(files, [...files.keys()]), limits)).toContain('raw exceeds ceiling');
  expect(checkReading({...actual, brotli:actual.brotli+1}, limits)).toContain('brotli exceeds ceiling');
  expect(checkReading({...actual, raw:actual.raw-1, brotli:actual.brotli-1}, limits)).toEqual([]);
  console.info('bar seed refused: one added delivered byte; moving a byte to an eager file cannot hide it');
});
test('bar refuses missing route/profile samples, missing interactions and wrong effects', () => {
  const definition={route:[{name:'counter', measures:['inp']}], measures:{lcp:{samples:5}}};
  const row={route:'counter', profile:'lab', samples:Array.from({length:5},()=>({lcp:20, cls:0, interactions:['keyboard-cold','pointer-cold','keyboard-warm','pointer-warm'].map(kind=>({kind, duration:16, event_count:1, outcome:true}))}))};
  expect(validateCoverage(definition,['lab'],[row])).toEqual([]);
  expect(validateCoverage(definition,['lab'],[])).toContain('counter/lab: missing reading');
  expect(validateCoverage(definition,['lab'],[{...row,samples:row.samples.slice(1)}])).toContain('counter/lab: expected 5 samples');
  const mutant=structuredClone(row);mutant.samples[0].interactions[0].outcome=false;
  expect(validateCoverage(definition,['lab'],[mutant]).join('\n')).toContain('presented outcome');
  mutant.samples[0].interactions[0].outcome=true;mutant.samples[0].interactions[0].event_count=0;
  expect(validateCoverage(definition,['lab'],[mutant]).join('\n')).toContain('Event Timing');
  console.info('bar seeds refused: missing reading, sample, presented outcome and Event Timing');
});
test('bar median and full spread retain all five readings and reject empty input', () => {
  expect(summarize([5,1,2,4,3])).toEqual({median:3,min:1,max:5,spread:4});
  expect(()=>summarize([])).toThrow('reading');
});

test('bar attributes Event Timing and compilation to the measured document', () => {
  const data={frame:'measured',interactionId:3,timeStamp:20,duration:7};
  const event=data=>({name:'EventTiming',ph:'b',args:{data}});
  expect(inputTimings([event(data),event({...data,frame:'other'}),event({...data,interactionId:0}),event({...data,timeStamp:1})],'measured',10)).toEqual([data]);
  const slice=(name,url,dur)=>({name,ph:'X',dur,args:{data:{url}}});
  expect(traceTimes([slice('v8.compile','http://127.0.0.1:1/counter',1000),slice('EvaluateScript','http://127.0.0.1:1/counter',2000),slice('EvaluateScript','chrome-extension://fixture',90000)])).toEqual({parse_ms:1,evaluation_ms:2});
  console.info('bar seeds refused: unrelated frame, noninteraction, old input and browser-extension evaluation');
});

test('real input coordinates follow the visual viewport after mobile overflow scroll', () => {
  const rect={left:0,right:390,top:722,bottom:742},viewport={offsetLeft:0,offsetTop:310,width:390,height:844};
  expect(inputPoint(rect,viewport)).toEqual({x:195,y:422});
  expect(inputPoint(rect,{...viewport,offsetTop:0})).not.toEqual({x:195,y:422});
});

test('cache evidence allows disk lookup time and refuses real network waits or owned history blockers', () => {
  const timing={transfer:0,encoded:100,request_ms:0.25};
  expect(cacheAccepted(timing,0)).toBe(true);
  expect(cacheAccepted(timing,1)).toBe(false);
  expect(cacheAccepted({...timing,transfer:1},0)).toBe(false);
  expect(cacheAccepted({...timing,encoded:0},0)).toBe(false);
  const reading={second:{cache:true},back:{restored:false,cdp_reasons:[{reason:'HTTPStatusNotOK'}],exact_owned_reasons:[]}};
  expect(repeatFailures(reading)).toEqual([]);
  expect(repeatFailures({...reading,back:{...reading.back,exact_owned_reasons:[{reason:'UnloadHandler'}]}})).toContain('Exact-owned bfcache blocker');
  expect(repeatFailures(null)).toContain('missing bfcache reading');
});

test('prepared imports and preloads count before delivery, including CSS, state and wasm', () => {
  const files=new Map(Object.entries({'index.html':'<script type="module">import "./eager.js"</script><link rel="preload" href="state.json"><link rel="preload" href="support.wasm"><link rel="stylesheet" href="style.css">','eager.js':'import("./later.js");const text="import(\\\"ignored.js\\\")";','later.js':'0','state.json':'{}','support.wasm':'wasm','style.css':'@import "extra.css";','extra.css':'a{}'}).map(([n,s])=>[n,Buffer.from(s)]));
  const closure=closureFiles(files,'index.html','https://example.test/');
  expect(closure.sort()).toEqual([...files.keys()].sort());
  const baseline=measureBytes(files,closure);files.set('later.js',Buffer.from('0 '));
  expect(checkReading(measureBytes(files,closureFiles(files,'index.html','https://example.test/')),baseline)).toContain('raw exceeds ceiling');
  files.delete('support.wasm');expect(()=>closureFiles(files,'index.html','https://example.test/')).toThrow('Missing prepared closure file');
});

test('bar refuses a cold counter over its target and a static list with script', () => {
  const good={raw:10,brotli:5,script:10,script_brotli:5};
  expect(checkReading({...good,script_brotli:3073},{...good,script_brotli:3072})).toContain('script_brotli exceeds ceiling');
  expect(checkReading(good,{...good,script:0,script_brotli:0})).toContain('script exceeds ceiling');
});

test('all deferred code stays in the app ledger and repeated transfers refuse', () => {
  const files=new Map([['cold.js',Buffer.from('0')],['later.js',Buffer.from('1')]]);
  const regions={continuation:'/cold.js',templates:{counter:'/later.js'}};
  const rows=codeBytes(files,regions);expect(rows.length).toBe(2);
  const cap={...rows[1]};files.set('later.js',Buffer.from('1 '));
  expect(checkReading(codeBytes(files,regions)[1],cap)).toContain('raw exceeds ceiling');
  const transfer={url:'https://example.test/regions/a.js',document:'first',status:200,bytes:1};
  const hit={...transfer,bytes:0};
  expect(codeRequestsFail([transfer,hit])).toEqual([]);
  expect(codeRequestsFail([transfer,hit,transfer])).toHaveLength(1);
});

test('route code counts delivered bodies even when Chrome omits its cache flags', async () => {
  const path = '/regions/template.js', served = [];
  const server = Bun.serve({port: 0, hostname: '127.0.0.1', fetch(request) {
    if (new URL(request.url).pathname !== path) {
      return new Response('<p>Fixture</p>', {headers: {'content-type': 'text/html'}});
    }
    const status = request.headers.has('if-none-match') ? 304 : 200;
    served.push(status);
    return new Response(status === 200 ? '42' : null, {
      status, headers: {'cache-control': 'public, max-age=3600', etag: '"template"'},
    });
  }});
  let page;
  try {
    page = await pageFor({cpu_slowdown: 1});
    await navigate(page, server.url.href);
    const fetchCode = cache => page.evaluate(`fetch(${JSON.stringify(path)},{cache:${JSON.stringify(cache)}}).then(r=>r.text())`);
    const failures = () => codeRequestsFail(routeCodeRequests(page.events
      .filter(e => e.method !== 'Network.requestServedFromCache')
      .map(e => e.method === 'Network.responseReceived'
        ? {...e, params: {...e.params, response: {...e.params.response, fromDiskCache: false}}} : e)));
    for (const cache of ['default', 'force-cache', 'no-cache']) {
      expect(await fetchCode(cache)).toBe('42');
    }
    expect(served).toEqual([200, 304]);
    expect(failures()).toEqual([]);
    expect(await fetchCode('reload')).toBe('42');
    expect(served).toEqual([200, 304, 200]);
    expect(failures()).toEqual([`route code transferred twice: ${path}`]);
    console.info('bar seed refused: a second route body with two server 200s');
    await navigate(page, server.url.href);
    expect(await fetchCode('reload')).toBe('42');
    expect(failures()).toEqual([`route code transferred twice: ${path}`]);
  } finally {
    await page?.close();
    server.stop(true);
  }
}, 15000);
