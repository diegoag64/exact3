import { identical } from '../support/differential.mjs';

function* changed(wanted, seen) {
  for (const key of new Set([...Object.keys(wanted),...Object.keys(seen)])) {
    if (!identical(wanted[key],seen[key])) yield [key,wanted[key],seen[key]];
  }
}

function nodeCause(id) {
  if (id === 'frame') return 'navigation frame binding';
  if (id.startsWith('tab-')) return 'tab bindings';
  if (id.startsWith('member-')) return 'search row bindings';
  if (id.startsWith('add-')) return 'list row bindings';
  if (id.startsWith('result-') || id === 'pending') return 'resource bindings';
  if (id === 'viewport') return 'viewport binding';
  if (id === 'choice' || id === 'state-dropped' || id === 'state-choice') return 'select binding';
  if (id === 'search' || id === 'state-query') return 'search binding';
  if (id === 'visit-label' || id === 'state-own') return 'visit bindings';
  if (id.startsWith('state-')) return 'shared state bindings';
  return 'action and route bindings';
}

function* bindings(wanted, seen) {
  const groups = new Map();
  for (const [id,expected,actual] of changed(wanted,seen)) {
    const cause = nodeCause(id);
    if (!groups.has(cause)) groups.set(cause,[{},{}]);
    const [left,right] = groups.get(cause);
    left[id] = expected ?? null;
    right[id] = actual ?? null;
  }
  for (const [cause,[expected,actual]] of groups) yield [cause,expected,actual];
}

function* routers(wanted, seen) {
  if (!seen) {
    yield ['missing router value',wanted,seen];
    return;
  }
  const flat = router => router.tabs.flatMap(([,entries])=>entries);
  for (const [cause,read] of [
    ['selected router tab', r=>r.tab],
    ['router stacks', r=>r.tabs.map(([tab,entries])=>[tab,entries.map(([,name,url,owner])=>[name,url,owner])])],
    ['router visit identity', r=>({next:r.next, visits:flat(r).map(([id])=>id)})],
    ['router visit parameters', r=>flat(r).map(entry=>entry.slice(4))],
  ]) if (!identical(read(wanted),read(seen))) yield [cause,read(wanted),read(seen)];
}

function checkpoint(trace, step, cause, expected, actual) {
  return {fixture:trace.fixture,mode:trace.mode,seed:trace.seed,step,prefix:trace.steps.slice(0,step),
    cause,expected,actual};
}

export function* compare(trace, expected) {
  for (const [step, actual] of trace.frames.entries()) {
    const answer = expected[step], previous = trace.frames[step-1];
    const row = (cause, wanted, seen) => checkpoint(trace,step,cause,wanted,seen);
    for (const [field, cause] of [
      ['url','url'], ['lists','list membership'], ['state','accepted state'],
      ['focus','runner focus'], ['mounted','mounted visits'], ['visibleVisits','visible visits'], ['work','resource requests'],
    ]) {
      if (Object.hasOwn(answer,field) && !identical(actual[field],answer[field])) {
        yield row(cause,answer[field],actual[field]);
      }
    }
    if (answer.nodes) for (const facts of bindings(answer.nodes,actual.nodes)) yield row(...facts);
    if (answer.router) for (const facts of routers(answer.router,actual.router)) yield row(...facts);
    if (answer.sections) {
      for (const [name,wanted,seen] of changed(answer.sections,actual.sections)) {
        yield row(name === 'section-search' ? 'search section membership' : 'resource section membership',wanted,seen);
      }
    }
    const caught = (actual.exceptions ?? 0) - (answer.reloaded ? 0 : previous?.exceptions ?? 0);
    const expectedExceptions = answer.accepted === false && answer.turn === 'refuse' ? 1 : 0;
    if (caught > expectedExceptions) yield row('caught turn exception',expectedExceptions,actual.error ?? caught);
    if (answer.accepted === false && trace.instrument && caught !== expectedExceptions) {
      yield row('missing expected turn refusal',expectedExceptions,caught);
    }
    if (answer.accepted === false && previous) {
      const fields = ['url','router','state','nodes','lists','sections','mounted','work'];
      const changes = fields.filter(key=>!identical(previous[key],actual[key]));
      if (changes.length) yield row('refusal changes an accepted record',[],changes);
    }

    if (answer.accepted) {
      const missing = answer.turn && trace.steps[step-1]?.op === 'press' && actual.dispatched === false;
      const refused = actual.refused || caught > 0;
      const ignored = answer.transition && previous
        && identical([actual.url,actual.state],[previous.url,previous.state])
        && !identical([actual.url,actual.state],[answer.url,answer.state]);
      if (missing || refused || ignored) {
        yield row('refused accepted turn',answer.turn ?? true,actual.error ?? actual.url);
      }
    }
    if (answer.delivered === false && trace.steps[step-1]?.aborted === false) {
      yield row('late resource request not aborted',true,false);
    }
  }
}

export function* rebuildDifferences(trace, rebuilt, actual, step, phase) {
  for (const [field,cause] of [
    ['url','url'], ['state','accepted state'], ['lists','list membership'], ['visibleVisits','visible visits'],
  ]) if (!identical(rebuilt[field],actual[field])) {
    yield checkpoint(trace,step,`${phase} / ${cause}`,rebuilt[field],actual[field]);
  }
  for (const facts of bindings(rebuilt.nodes,actual.nodes)) {
    yield checkpoint(trace,step,`${phase} / ${facts[0]}`,facts[1],facts[2]);
  }
  for (const [name,wanted,seen] of changed(rebuilt.sections,actual.sections)) {
    yield checkpoint(trace,step,`${phase} / ${name}`,wanted,seen);
  }
}
