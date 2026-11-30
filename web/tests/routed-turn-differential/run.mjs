import { mkdir, mkdtemp, rm } from 'node:fs/promises';
import assert from 'node:assert/strict';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../../tools/browser/launch.mjs';
import { awaitedPrefixes, identical, groupedFindings, pinnedFindings, selectedSeed, shortest, signature, audit, once } from '../support/differential.mjs';
import { compare, rebuildDifferences } from './compare.mjs';
import { drive, site } from './browser.mjs';
import { contract, defaultSeeds, fixtures, height, initial, modes, reply, schedules, width } from './generate.mjs';
import { apply as routeEvent, topOf, world } from '../routes/model/session.mjs';
import awaited from './awaited.json';

const operations = trace => trace.steps.map(s => s.id ?? s.op);
const frameKey = frame => JSON.stringify([frame.state, frame.answerReady]);
const total = (rows, field) => rows.reduce((n, row) => n + row[field].length, 0);
const seconds = (to, from) => ((to - from) / 1000).toFixed(2);

export async function browserReload(mode) {
  const root = await mkdtemp(resolve(tmpdir(),'exact-routed-reload-'));
  const host = site(root);
  let browser;
  try {
    const pages = (await fixtures()).filter(f=>f.rows && !f.retired);
    const variants = pages.filter(f=>f.tabs === 2).map(f=>({...f,id:f.id+'-no-scroll',scroller:false}));
    const fields = [
      ['password','type','password'],
      ['one-time-code','autocomplete','one-time-code'],
      ['payment','autocomplete','section-shop billing cc-number'],
      ['opt-out','autocomplete','off'],
    ];
    const sensitive = [...pages,...variants].flatMap(f=>fields.map(([name,attribute,value])=>
      ({...f,id:f.id+'-'+name,field:`${attribute}="${value}"`,attribute,value})));
    const resource = {...pages[0],id:'resource-at-boot',bootKey:'late'};
    const deploy = {...resource,id:'new-resource-logic',changedLogic:true};
    const sources = [...sensitive,resource,deploy].map(f=>({...f,source:contract(f,host.origin)}));
    await runner(root,sources);
    browser = await suiteBrowser('chromium',{args:['--host-resolver-rules=MAP *.turn.localhost 127.0.0.1']});
    const act = id => ({op:'press',id});
    const type = {op:'type'}, reload = {op:'reload'}, finish = {op:'finish'};
    const job = (f,seed,steps)=>({fixture:f.id,seed,steps,mode,entry:'/',historyAudit:true});
    const typing = sensitive.map(f=>job(f,'sensitive',[type,act('open'),reload]));
    const jobs = [...typing,
      job(sensitive[0],'foreign',[type,act('add-0'),{...reload,foreign:'yes'},act('add-0')]),
      job(resource,'deploy',[finish,{...reload,deploy:deploy.id},finish,act('add-0')]),
    ];
    const traces = await drive(browser,host,jobs);
    assert.deepEqual([...checks(traces),...host.failures],[]);
    assert.equal(complete(traces,jobs).length,jobs.length,'each published journey reaches its final checkpoint');
    const noAppRecord = bytes => assert.equal(bytes,0,'history writes only route metadata and eligible own slots');
    for (const [index,{fixture,frames:[before,typed,opened,reloaded]}] of traces.slice(0,typing.length).entries()) {
      const {attribute,value} = sensitive[index];
      assert.equal(before.field?.[attribute],value,fixture+' publishes the declared field');
      assert.equal(typed.state.query,'x',fixture+' accepts the typed value');
      assert.equal(opened.url,'/detail/a',fixture+' opens a new history entry');
      noAppRecord(before.appBytes);
      noAppRecord(typed.appBytes-before.appBytes);
      noAppRecord(opened.appBytes-typed.appBytes);
      noAppRecord(reloaded.appBytes);
      assert.equal(reloaded.state.query,'',fixture+' reload uses the initializer');
    }
    const [foreign,deployed] = traces.slice(typing.length);
    const [,edited,pressed,reloaded,usable] = foreign.frames;
    assert.equal(edited.state.query,'x','the field has an accepted edit before reload');
    assert.equal(pressed.state.cart,1,'the cart changes before reload');
    assert.equal(reloaded.state.query,'','activation ignores the foreign checkpoint');
    assert.equal(reloaded.state.cart,0,'the cart starts from its initializer');
    assert.deepEqual(reloaded.router,pressed.router,'reload keeps the router');
    assert.equal(usable.state.cart,1,'the page accepts a new press');

    const [,settled,rebuilt,answered,changed] = deployed.frames;
    assert.equal(settled.work,1,'the original publication makes one request');
    assert.ok(settled.sections['section-resource'].length>0,'the original request settles');
    assert.equal(rebuilt.work,2,'reload requests the resource after the logic deploy');
    assert.deepEqual(answered.sections['section-resource'],settled.sections['section-resource'],'the new request settles');
    assert.equal(changed.state.cart,2,'the rebuilt publication runs the new action');
    assert.equal(changed.work,2,'the two publications make one request each');

    const probes = sensitive.filter(f=>f.scroller === false && f.attribute === 'type').map(f=>({
      ...job(f,'seed:app-history-write',[type,act('open')]),fault:'app-history-write',
      mutate:html=>once(html,'writeRecord({scope:routeScope,router:nav',
        'writeRecord({scope:routeScope,router:nav,accepted:JSON.stringify(read())'),
    }));
    const seeded = await drive(browser,host,probes);
    assert.deepEqual([...checks(seeded),...host.failures],[]);
    assert.equal(complete(seeded,probes).length,probes.length);
    for (const {fixture,frames:[before,typed,opened]} of seeded) {
      assert.equal(typed.state.query,'x','the seeded document accepts the input');
      assert.equal(opened.url,'/detail/a','the seeded document opens a new entry');
      const bytes = opened.appBytes-before.appBytes;
      assert.throws(()=>noAppRecord(bytes),error=>error.code==='ERR_ASSERTION' && error.actual>0
        && error.message.startsWith('history writes only route metadata and eligible own slots'));
      console.info('RELOAD_SEED',JSON.stringify({mode,fixture,appBytes:bytes}));
    }
    console.info('BROWSER_RELOAD',JSON.stringify({mode,traces:traces.length,checkpoints:total(traces,'frames'),
      typing:traces.slice(0,typing.length).map(({fixture,frames:[before,typed,opened]})=>({
        fixture,appBytes:opened.appBytes-before.appBytes,ms:Number(typed.ms.toFixed(2)),
      }))}));

  } finally {
    await browser?.close();
    host.close();
    await rm(root,{recursive:true,force:true});
  }
}

export async function runner(root, fixtures, journeys = []) {
  await Bun.write(resolve(root,'batch.json'), JSON.stringify({fixtures,journeys,reply,width,height}));
  const cargo = Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','routed_turn_differential',
    '--','--ignored','--nocapture'], {
    env:{...process.env,CARGO_INCREMENTAL:'0',EXACT_ROUTED_TURN_DIR:root},stdout:'inherit',stderr:'inherit',
  });
  if (await cargo.exited) throw Error('The routed-turn fixture publication or runner replay failed');
  if (journeys.length) return Bun.file(resolve(root,'answers.json')).json();
}

function checks(traces) {
  return traces.flatMap(trace => {
    const {fixture,mode,seed,frames,steps,errors} = trace;
    const issues = [...new Set(errors)];
    if (frames.length !== steps.length + 1) issues.push('The trace lacks a checkpoint');
    return issues.map(error => `${fixture}/${mode}/${seed}: ${error}`);
  });
}

function complete(traces, jobs) {
  return traces.filter((trace,i) => trace.frames.length === jobs[i].steps.length + 1);
}

function browserRouteAnswers(fixture, trace, frames) {
  if (!fixture.trees) return frames;
  const routes = fixture.trees.flatMap(tree => [
    [tree.name, tree.root],
    [tree.detailName, tree.detail.replace(/\/[ab]$/, '/:id'), tree.name],
    [tree.leafName, tree.leaf.replace(/\/[ab]\//, '/:id/'), tree.detailName],
  ]);
  const next = new Map(fixture.trees.flatMap(tree => [
    [tree.name, tree.detail], [tree.detailName, tree.leaf],
  ]));
  const ownSlots = !fixture.retired;
  const session = world({routes, ownInitial:ownSlots ? {draft:initial.own} : {}});
  routeEvent(session, ['cold', trace.entry]);
  return frames.map((answer, index) => {
    const step = trace.steps[index - 1];
    const top = topOf(session.s.nav);
    let event;
    if (step?.op === 'reload') event = ['reload'];
    if (step?.op === 'browser-back') event = ['traverse', -1];
    if (step?.op === 'browser-forward') event = ['traverse', 1];
    if (step?.op === 'press' && answer.accepted) {
      if (step.id === 'open') event = ['push', next.get(top.route) ?? top.url];
      else if (step.id === 'back') event = ['back'];
      else if (step.id.startsWith('tab-')) event = ['select', step.id.slice(4)];
      else if (step.id === 'touch' && ownSlots) event = ['draft', 1 - session.s.locals[top.id].draft];
    }
    if (event) routeEvent(session, event);

    const {tab,tabs,next:counter} = session.s.nav;
    const router = {tab,next:counter,tabs:tabs.map(({name,stack}) => [name, stack.map(visit => [
      visit.id,visit.route,visit.url,visit.tab,Object.values(session.T.match(visit.url).params),'',
    ])])};
    if (!ownSlots || !Object.hasOwn(answer.state, 'own')) return {...answer,router};
    const own = session.s.locals[topOf(session.s.nav).id].draft;
    const label = answer.nodes['visit-label'].text;
    const suffix = ': ' + answer.state.own;
    assert.ok(label.endsWith(suffix), 'the runner renders the fixture’s own slot in its visit label');
    return {...answer,router,state:{...answer.state,own},nodes:{...answer.nodes,
      'state-own':{...answer.nodes['state-own'],text:String(own)},
      'visit-label':{...answer.nodes['visit-label'],text:label.slice(0, -suffix.length) + ': ' + own},
    }};
  });
}

async function rebuild(root, host, browser, fixtures, traces, answers) {
  const byId = new Map(fixtures.map(f => [f.id,f]));
  const variants = new Map(), points = new Map();
  for (const [i,trace] of traces.entries()) {
    for (const [step,frame] of answers[i].entries()) {
      const f = byId.get(trace.fixture);
      const unchanged = f.source || !frame.answerReady && Object.entries(frame.state).every(([name,value]) =>
        value === initial[name]);
      let id = f.id;
      if (!unchanged) {
        const key = JSON.stringify([f.id,frameKey(frame)]);
        if (!variants.has(key)) {
          const state = {...frame.state,answerReady:frame.answerReady};
          const variant = {id:`cold-${variants.size}`,source:contract(f,host.origin,state),entries:new Set(),release_only:true};
          variants.set(key,variant);
        }
        const variant = variants.get(key);
        variant.entries.add(frame.url);
        id = variant.id;
      }
      const mode = unchanged ? trace.mode : 'release';
      const key = JSON.stringify([id,mode,frame.url]);
      if (!points.has(key)) points.set(key,{id,mode,entry:frame.url,references:[]});
      points.get(key).references.push({trace,step});
    }
  }
  if (variants.size) await runner(root,[...variants.values()].map(v=>({...v,entries:[...v.entries]})));
  const jobs = [...points.values()].flatMap(point => [true,false].map(cold => ({
    fixture:point.id, mode:point.mode, seed:cold?'before':'after', entry:point.entry,
    steps:[],cold,point,
  })));
  const rebuilt = await drive(browser,host,jobs);
  for (const [i,trace] of rebuilt.entries()) {
    if (trace.frames.length) jobs[i].point[trace.cold ? 'before' : 'after'] = trace.frames[0];
  }
  const rows = [];
  for (const point of points.values()) {
    if (!point.before || !point.after) continue;
    for (const {trace,step} of point.references) {
      rows.push(...rebuildDifferences(trace,point.after,trace.frames[step],step,'cold rebuild'));
    }
    const witnesses = new Map();
    for (const reference of point.references) {
      const {trace,step} = reference;
      if (!witnesses.has(trace.mode) || step < witnesses.get(trace.mode).step) witnesses.set(trace.mode,reference);
    }
    const leakedVisit = point.before.visibleVisits.some(id=>!point.after.visibleVisits.includes(id))
      || point.id === 'back-members' && point.before.nodes.home && !point.after.nodes.home;
    for (const {trace,step} of witnesses.values()) {
      for (const row of rebuildDifferences(trace,point.after,point.before,step,'before activation')) {
        if (row.cause.endsWith('viewport binding')) row.cause = 'publication uses the baked viewport before measurement';
        else if (leakedVisit) {
          row.observation = row.cause;
          row.cause = 'covered visit is visible before activation';
        }
        rows.push(row);
      }
    }
  }
  return {rows, problems:checks(rebuilt), variants:variants.size, points:points.size};
}

const traceKey = trace => JSON.stringify([trace.fixture,trace.mode,trace.seed]);
export function diagnosis(trace, answers) {
  let reloaded = false;
  const parameterMarker = url => /\/(?:%3a|:)[a-z][a-z0-9_]*(?=$|[/?#])/i.test(url);
  const parameters = router => router?.tabs.flatMap(([,entries])=>entries.map(entry=>entry[4]));
  return answers.map((answer,i)=>{
    const actual = trace.frames[i];
    reloaded ||= answer.reloaded;
    const rewoundIdentity = reloaded && actual.router?.next < answer.router.next;
    const wrongParent = actual.router?.tabs.some(([,entries])=>entries.some(entry=>parameterMarker(entry[2])));
    const patternAtTop = parameterMarker(actual.url);
    const wrongParameters = !identical(parameters(answer.router),parameters(actual.router));
    const ownChanged = !identical(answer.state?.own,actual.state?.own);
    return row => {
      if (row.cause.startsWith('before activation') || row.observation) return row;
      const cause = row.cause.replace('cold rebuild / ','');
      let reason = row.cause;
      if (cause === 'router stacks' && wrongParent
          || patternAtTop && ['url','visit bindings','router visit parameters','router visit identity'].includes(cause)) {
        reason = 'cold stack keeps a literal parameter marker';
      } else if (cause === 'router visit parameters'
          || cause === 'visit bindings' && wrongParameters && !ownChanged && actual.url === answer.url) {
        reason = 'cold stack binds wrong visit parameters';
      } else if (cause === 'router visit identity' && rewoundIdentity) {
        reason = 'reload rewinds visit identity';
      }
      return reason === row.cause ? row : {...row,observation:row.cause,cause:reason};
    };
  });
}

function observationProblem(frame, maxRecords) {
  if (frame.inspected !== frame.records) return `read ${frame.inspected} times for ${frame.records} records`;
  if (frame.records > maxRecords) return `read ${frame.records} records with a limit of ${maxRecords}`;
  return null;
}

function workEvidence(pages, normal, probes, problems) {
  const fixtures = new Map(pages.map(f=>[f.id,f]));
  const evidence = [];
  for (const {trace,frames} of normal) {
    const f = fixtures.get(trace.fixture);
    const maxRecords = 2 * (f.rows ?? 0) + 32 + 6 * (1 + 3 * Math.max(1,f.tabs));
    for (const [i,frame] of trace.frames.entries()) {
      const commits = i ? frames[i].commits - frames[i-1].commits : frames[i].commits;
      const observation = observationProblem(frame,maxRecords);
      if (observation) problems.push(`${traceKey(trace)}/${i}: ${observation}`);
      if (commits > 1) problems.push(`${traceKey(trace)}/${i}: counted ${commits} runner commits for one input`);
    }
    if (trace.seed === 'single:add-0') {
      const {records,inspected} = trace.frames[1];
      evidence.push({fixture:f.id,mode:trace.mode,records,inspected,ms:trace.elapsed});
    }
  }
  for (const trace of probes) {
    const frame = trace.frames[1];
    const refusal = frame && observationProblem(frame,Infinity);
    if (!refusal || !frame?.records || frame.inspected !== 2 * frame.records) {
      problems.push(`${trace.fixture}: repeated browser observation did not exceed the work bound`);
    }
    evidence.push({fixture:trace.fixture,mode:trace.mode,records:frame?.records,inspected:frame?.inspected,
      ms:trace.elapsed,seed:'repeated browser observation',refusal});
  }
  return evidence;
}

function table(rows) {
  const cell = value => (JSON.stringify(value) ?? 'missing').replaceAll('|','\\|');
  return [
    '| Cause | Fixture | Mode | Seed | Step and prefix | Observation | Expected | Browser |',
    '| --- | --- | --- | --- | --- | --- | --- | --- |',
    ...rows.map(r=>`| ${r.cause} | ${r.fixture} | ${r.mode} | ${r.seed} | ${r.step} ${cell(operations({steps:r.prefix}))} | ${r.observation ?? r.cause} | ${cell(r.expected)} | ${cell(r.actual)} |`),
  ].join('\n');
}

export async function run({generated, seeds, report, seededJobs = [], verifySeeds = () => [], cold = true}) {
  const start = performance.now();
  const root = await mkdtemp(resolve(tmpdir(),'exact-routed-turn-'));
  const host = site(root);
  let browser;
  try {
    const pages = generated ?? await fixtures();
    const sources = pages.map(f=>({...f,source:contract(f,host.origin)}));
    await runner(root,sources);
    const home = Bun.file(resolve(root,'home-actions.json'));
    const discoveries = await home.exists() ? await home.json() : {};
    for (const page of pages.filter(f=>f.discover_home)) page.homeActions = discoveries[page.id];
    const published = performance.now();
    browser = await suiteBrowser('chromium',{args:['--disable-renderer-backgrounding','--disable-background-timer-throttling',
      '--host-resolver-rules=MAP *.turn.localhost 127.0.0.1']});
    const jobs = pages.flatMap(f=>modes.flatMap(mode=>[...schedules(f,seeds)].map(schedule=>({
      ...schedule,fixture:f.id,mode,instrument:mode === 'development',
    }))));
    const workSeeds = pages.filter(f=>f.tabs === 2 && !f.retired && f.rows).map(f=>({
      ...[...schedules(f,0)].find(s=>s.seed === 'single:add-0'),seed:'work:extra observation',
      fixture:f.id,mode:'development',mutateRead:true,
    }));
    const allJobs = [...jobs,...seededJobs,...workSeeds];
    const allTraces = await drive(browser,host,allJobs);
    const drove = performance.now();
    const intact = complete(allTraces,allJobs);
    const problems = checks(allTraces);
    if (intact.length !== allJobs.length) problems.push(`Completed ${intact.length}/${allJobs.length} scheduled browser traces`);
    if (!intact.length) throw Error(problems.join('\n'));
    const answers = await runner(root,sources,intact.map(({fixture,entry,steps})=>({fixture,entry,steps})));
    const replayed = performance.now();
    if (answers.length !== intact.length || answers.some((frames,i)=>frames.length !== intact[i].frames.length)) {
      throw Error('The runner did not replay every browser checkpoint');
    }
    const normal = intact.flatMap((trace,i)=>trace.diagnosticTrial || trace.mutateRead ? [] : [
      {trace,frames:browserRouteAnswers(pages.find(f=>f.id===trace.fixture),trace,answers[i])},
    ]);
    const work = workEvidence(pages,normal,intact.filter(t=>t.mutateRead),problems);
    const traces = normal.map(row=>row.trace), expected = normal.map(row=>row.frames);
    const comparison = normal.flatMap(({trace,frames})=>[...compare(trace,frames)]);
    let rebuilt = {rows:[],problems:[],variants:0,points:0};
    if (cold) {
      try {
        rebuilt = await rebuild(root,host,browser,pages,traces,expected);
      } catch (error) {
        problems.push(error.message);
      }
    }
    const seeded = verifySeeds(intact,answers);
    problems.push(...seeded.flatMap(row=>row.problem ? [row.problem] : []));
    problems.push(...rebuilt.problems,...new Set(host.failures));
    const diagnoses = new Map(normal.map(({trace,frames})=>[traceKey(trace),diagnosis(trace,frames)]));
    const observations = [...comparison,...rebuilt.rows].map(row=>diagnoses.get(traceKey(row))[row.step](row));
    const observed = shortest(observations);
    const pinned = pinnedFindings(observations,defaultSeeds.length);
    const product = new Set([
      'cold stack keeps a literal parameter marker', 'cold stack binds wrong visit parameters',
      'reload rewinds visit identity', 'covered visit is visible before activation',
    ]);
    const inventory = groupedFindings(pinned,awaited,row=>product.has(row.cause) ? 'PRODUCT' : 'UNDECIDED');
    const signatures = pinned.map(signature);
    const expectedPrefixes = awaitedPrefixes(awaited).filter(([, , , seed])=>selectedSeed(seed,seeds));
    problems.push(...audit(signatures,expectedPrefixes,'routed-turn'));
    const lengths = Array.from({length:9},(_,n)=>traces.filter(t=>t.steps.length===n).length);
    const depths = [1,2,3].map(depth=>expected.flat().filter(frame=>
      frame.router.tabs.find(([tab])=>tab === frame.router.tab)?.[1].length === depth).length);
    const summary = {
      fixtures:pages.length,depths, publications:pages.length*modes.length, seeds, traces:traces.length,
      steps:total(traces,'steps'),lengths,checkpoints:total(traces,'frames'),
      variants:rebuilt.variants,coldStates:rebuilt.points, differences:observations.length, shortest:observed.length,
      seconds:seconds(performance.now(),start), publicationSeconds:seconds(published,start),
      browserSeconds:seconds(drove,published), runnerSeconds:seconds(replayed,drove),
      rebuildSeconds:seconds(performance.now(),replayed),
    };
    const back = normal.filter(({trace})=>trace.seed.startsWith('member:')).map(({trace,frames})=>{
      const previous = trace.frames.at(-2), last = trace.frames.at(-1), answer = frames.at(-1);
      const changed = previous.url !== last.url || previous.state.cart !== last.state.cart;
      const passed = previous.url === '/' && last.dispatched && answer.accepted === true
        && changed && last.url === answer.url && last.state.cart === answer.state.cart;
      return {fixture:trace.fixture,mode:trace.mode,seed:trace.seed,passed};
    });
    for (const leg of back.filter(row=>!row.passed)) {
      problems.push(`${leg.fixture}/${leg.mode}/${leg.seed}: a home member did not answer after Back`);
    }
    const replyControl = normal.filter(({trace})=>trace.seed === 'abort').map(({trace,frames})=>({
      fixture:trace.fixture,mode:trace.mode,requests:trace.frames.at(-1).work,
      expected:frames.at(-1).work,aborted:trace.steps[2].aborted,
      delivered:frames[3].delivered,last:trace.frames.at(-1).sections['section-resource'],
    }));
    for (const leg of replyControl) {
      if (leg.expected !== 2 || leg.requests !== 2 || leg.aborted !== true || leg.delivered !== false
          || !identical(leg.last,reply.names.map(name=>`result-${name}`))) {
        problems.push(`${leg.fixture}/${leg.mode}: incomplete real abort and delivery control ${JSON.stringify(leg)}`);
      }
    }
    await mkdir(resolve(report,'..'),{recursive:true});
    await Bun.write(report, [
      '# Routed-turn differential', '', ...Object.entries(summary).map(([key,n])=>`${key} ${JSON.stringify(n)}`),
      '', '## Shortest disagreements', '', table(observed),
      '', '## Back members', '', `${back.filter(row=>row.passed).length}/${back.length} answered.`,
      '', '## Seeded publisher faults', '', ...seeded.map(row=>JSON.stringify(row)),
      '', '## Refusal and abort', '', ...replyControl.map(row=>JSON.stringify(row)),
      '', '## Browser observation work', '', ...work.map(row=>JSON.stringify(row)),
      '', '## Acceptance failures', '', ...new Set(problems), '',
    ].join('\n'));
    await Bun.write(report+'.json', JSON.stringify({summary,observed,inventory,seeded,back,replyControl,work,problems},null,2)+'\n');
    console.log('Routed-turn differential',JSON.stringify(summary),'report',report);
    return {summary,problems,observed,inventory};
  } finally {
    await browser?.close();
    await browser?.browser.close();
    host.close();
    await rm(root,{recursive:true,force:true});
  }
}
