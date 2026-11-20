import assert from 'node:assert/strict';
import { apply, facts, run, stackOf, topOf, visitsOf, world } from './session.mjs';

const routes = [['home', '/'], ['a', '/a', 'home'], ['b', '/b', 'home'], ['sheet', '/sheet', 'home'], ['other', '/other']];
const start = [['cold', '/'], ['focus', 0, 'list-row']];
const open = [...start, ['push', '/a'], ['frame']];
const top = { top: true, shown: true, interactive: true };
const hidden = { top: false, shown: false, interactive: false };
const beside = { top: false, shown: true, interactive: true };
const beneath = { ...beside, interactive: false };
const panes = w => stackOf(w.s.nav).map(({ id }) => facts(w, id));
const rootPosition = w => w.screen.own[0] ?? 0;

function check(seed) {
  const plain = run(world({ routes, width: 900, rules: seed?.rules }), open);
  assert.deepEqual(panes(plain), [hidden, top], 'a plain stack stays covered on a wide window');
  let sequences = 1, words = 0, accepted = 0, fallbacks = 0;
  for (const width of [899, 900]) {
    const wide = width === 900;
    const options = { routes, split: ['home'], width, modal: ['sheet'], rules: seed?.rules };
    const pair = [wide ? beside : hidden, top];
    const cases = [
      ['push from the list', open, w => [panes(w), w.screen.focus.key], [pair, 'heading']],
      ['Back to the list', [...open, ['back']], w => [panes(w), w.screen.focus.key], [[top], 'list-row']],
      ['Back between details', [...open, ['scroll', 0, 64], ['push', '/b'], ['scroll', 0, 112], ['traverse', -1]],
        w => [panes(w), rootPosition(w), w.screen.own[topOf(w.s.nav).id]], [pair, wide ? 112 : 0, 0]],
      ['widen and narrow with a detail', [...open, ['width', 900]], w => {
        const before = panes(w);
        apply(w, ['width', 899]);
        return [before, panes(w)];
      }, [[beside, top], [hidden, top]]],
      ['reload the detail', [...open, ['scroll', 0, 64], ['reload']], w => [panes(w), rootPosition(w)], [pair, wide ? 64 : 0]],
      ['modal above the list', [...start, ['push', '/sheet']], panes, [wide ? beneath : hidden, top]],
    ];
    for (const [name, events, read, expected] of cases) {
      assert.deepEqual(read(run(world(options), events)), expected, name + ' at ' + (wide ? 'wide' : 'narrow'));
      sequences++;
    }
    const alphabet = [['push', '/a'], ['push', '/sheet'], ['traverse', -1], ['traverse', 1],
      ['select', 'other'], ['reload'], ['width', 899], ['width', 900]];
    function walk(prefix) {
      if (prefix.length) {
        const w = run(world(options), start);
        for (const event of prefix) {
          const before = event[0] === 'width' ? [w.s.nav, structuredClone(w.browser.entries), w.turns.delivered] : null;
          const target = event[0] === 'traverse' && w.browser.entries[w.browser.at + event[1]];
          if (target?.rec) target.rec.focus = { pane: -1, key: 'removed', visit: -2 };
          apply(w, event);
          if (before) {
            assert.equal(w.s.nav, before[0], 'a width change alone changes no router');
            assert.deepEqual(w.browser.entries, before[1], 'a width change alone changes no record');
            assert.equal(w.turns.delivered, before[2], 'a width change alone delivers no turn');
            accepted++;
          }
          const visible = visitsOf(w.s.nav).filter(({ id }) => facts(w, id).shown);
          const root = stackOf(w.s.nav)[0], selected = topOf(w.s.nav);
          const expected = w.width === 900 && root.route === 'home' && root !== selected ? [root.id, selected.id] : [selected.id];
          assert.deepEqual(visible.map(({ id }) => id), expected, 'width only shows the selected stack’s declared list beside its top');
          if (target?.rec) {
            assert.deepEqual(w.screen.focus, { pane: selected.id, key: 'heading' },
              'traversal focuses the top pane when saved focus is unusable');
            fallbacks++;
          }
        }
        words++;
      }
      if (prefix.length < 3) for (const event of alphabet) walk([...prefix, event]);
    }
    walk([]);
  }
  assert.ok(accepted >= 800, 'the generated words deliver at least 800 width changes');
  assert.ok(fallbacks >= 64, 'the generated words restore at least 64 unusable focus records');
  return { sequences, words, accepted, fallbacks };
}

export function splitChecks(rules) {
  console.log('Split model', check());
  for (const [seed, reason] of [
    ['split-inferred', 'a plain stack stays covered on a wide window'],
    ['split-stays-covered', 'widen and narrow with a detail at narrow'],
    ['split-top-follows-shown', 'widen and narrow with a detail at narrow'],
    ['split-modal-gestures', 'modal above the list at wide'],
    ['split-forget-position', 'Back between details at wide'],
    ['split-fallback-list', 'traversal focuses the top pane when saved focus is unusable'],
    ['split-width-stamp', 'a width change alone changes no record'],
  ]) {
    assert.throws(() => check({ rules: { ...rules, seed } }),
      error => error.code === 'ERR_ASSERTION' && error.message.startsWith(reason), seed);
    console.info(`SEED ${seed} refused: ${reason}`);
  }
}
