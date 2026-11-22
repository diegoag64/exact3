import { expect, test } from 'bun:test';
import { mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../tools/browser/launch.mjs';
import { drive, site } from './routed-turn-differential/browser.mjs';
import { contract, defaultSeeds, fixtures, modes, schedules } from './routed-turn-differential/generate.mjs';
import { runner } from './routed-turn-differential/run.mjs';
import { editActivation, exactlyOne, excludedVisits, guardedVisitInputs, resourceValue } from './support/reply-script.mjs';

function readReplyState() {
  function rows(store) {
    return [...store].sort(([left], [right]) => left.localeCompare(right));
  }
  const dom = document.body.cloneNode(true);
  for (const script of dom.querySelectorAll('script')) script.remove();
  return {
    dom: dom.innerHTML,
    controls: Array.from(document.querySelectorAll('input,select,textarea'), node =>
      [node.value, node.checked, node.selectedIndex, node.selectionStart, node.selectionEnd]),
    locals: typeof routeLocals === 'undefined' ? [] : rows(routeLocals),
    kept: typeof keptRows === 'undefined' ? [] : rows(Object.entries(keptRows)),
    replacements: replyProbeReplacements,
    prefixReplacements: replyProbePrefixReplacements,
  };
}

function publication(html, fullInputs, prefix) {
  return editActivation(html, (nodes,root,source) => {
    const {body} = exactlyOne(nodes.filter(node => node.type === 'FunctionDeclaration' && node.id?.name === 'deliver'),
      'delivery door');
    const guards = fullInputs ? guardedVisitInputs(nodes) : [];
    const prefixSlots = prefix ? guards.filter(dep => {
      if (!resourceValue(dep.alternate, 0)) return false;
      const excluded = excludedVisits(dep.test);
      return excluded.includes('other') && !excluded.includes('home') && !excluded.includes('homeDetail');
    }) : [];
    const edits = guards.map(dep => [dep.start, dep.end, source.slice(dep.alternate.start, dep.alternate.end)]);
    edits.push(
      [root.end, root.end, `const replyProbeReplacements=${guards.length},replyProbePrefixReplacements=${prefixSlots.length};let replyProbeDelivered=0;r.replyProbeDelivered=()=>replyProbeDelivered;r.readReplyState=${readReplyState.toString()};`],
      [body.start+1, body.start+1, 'try{'],
      [body.end-1, body.end-1, '}finally{replyProbeDelivered++;}'],
    );
    return edits;
  });
}

test('every delivered routed fixture reply agrees with full visit dependencies', async () => {
  const root = await mkdtemp(resolve(tmpdir(), 'reply-differential-'));
  const host = site(root);
  let browser;
  try {
    const pages = (await fixtures()).map(f => f.tabs === 2 && f.rows === 8 && !f.retired
      ? {...f, replyPrefix:true} : f);
    await runner(root, pages.map(f => ({...f, source:contract(f, host.origin)})));
    const home = await Bun.file(resolve(root,'home-actions.json')).json();
    const jobs = pages.flatMap(f => {
      const selected = f.discover_home
        ? [{seed:'reply-before-back', entry:'/', steps:[
          {op:'press', id:home[f.id].opens[0]}, {op:'finish'}, {op:'press', id:'back'},
        ]}]
        : [...schedules(f, defaultSeeds.length)].filter(s => s.steps.some(step => step.op === 'finish'));
      if (f.replyPrefix) selected.push({seed:'prefix-reply', entry:'/', steps:[
        {op:'press',id:'open'}, {op:'press',id:'start'}, {op:'finish'}, {op:'press',id:'back'},
      ]});
      return modes.flatMap(mode => selected.map(schedule => ({
        ...schedule, fixture:f.id, mode, auditReplies:true,
        prefix: f.replyPrefix,
      })));
    });
    const engine = process.env.EXACT_REPLY_DIFF_BROWSER ?? 'chromium';
    browser = await suiteBrowser(engine, engine === 'chromium'
      ? {args:['--disable-renderer-backgrounding','--disable-background-timer-throttling']} : {});
    const paired = await drive(browser, host, jobs.flatMap(job => [false,true].map(full => ({
      ...job, fault:full ? 'full-reply-inputs' : 'reply-audit',
      mutate:html => publication(html,full,job.prefix),
    }))));
    expect(host.failures).toEqual([]);
    const expected = paired.filter((_,i) => i%2===0), full = paired.filter((_,i) => i%2===1);
    const failures = [];
    let replies = 0, transportAborts = 0, preserved = 0, witnessed = 0;
    const prefix = {release:0, development:0};
    const covered = new Set();
    for (const [i, job] of jobs.entries()) {
      const a = expected[i], b = full[i];
      const label = `${job.fixture}/${job.mode}/${job.seed}`;
      for (const trace of [a,b]) {
        for (const error of trace.errors) failures.push([label,error]);
        if (trace.frames.length !== job.steps.length+1) failures.push([label,'incomplete schedule']);
      }
      if ((a.replies?.length ?? 0) !== (b.replies?.length ?? 0)) failures.push([label,'different reply counts']);
      for (const [index, after] of (a.replies ?? []).entries()) {
        const {replacements:removed, prefixReplacements, abortPreserved:fullPreserved, ...other} = b.replies[index] ?? {};
        const {replacements, prefixReplacements:_expectedPrefix, abortPreserved, ...clean} = after;
        for (const field of Object.keys(clean)) {
          if (JSON.stringify(clean[field]) !== JSON.stringify(other[field])) {
            failures.push([label,after.step,field]);
          }
        }
        if (after.aborted) {
          transportAborts++;
          if (abortPreserved === true && fullPreserved === true) preserved++;
          if (abortPreserved === false || fullPreserved === false) failures.push([label,after.step,'aborted reply changed the view']);
        } else {
          replies++;
          covered.add(job.fixture);
          if (removed > 0) witnessed++;
          const settled = (frame, visit) => frame?.visibleVisits.includes(visit) &&
            frame.nodes['result-Ready']?.text === 'Ready' && frame.nodes['result-Extra']?.text === 'Extra';
          if (job.seed === 'prefix-reply' && prefixReplacements > 0 && [a,b].every(trace =>
            settled(trace.frames[after.step + 1], 'visit-homeDetail') && settled(trace.frames.at(-1), 'visit-home'))) {
            prefix[job.mode]++;
          }
        }
      }
    }
    console.info('REPLY_DIFFERENTIAL=' + JSON.stringify({engine,replies,transportAborts,preserved,witnessed,prefix,fixtures:covered.size,jobs:jobs.length}));
    expect(failures).toEqual([]);
    expect(covered.size).toBe(pages.length);
    expect(witnessed).toBeGreaterThan(0);
    expect(prefix).toEqual({release:1, development:1});
    expect(transportAborts).toBeGreaterThan(0);
    expect(preserved).toBe(transportAborts);
  } finally {
    await browser?.close();
    host.close();
    await rm(root,{recursive:true,force:true});
  }
}, 180000);
