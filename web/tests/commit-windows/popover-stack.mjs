import {expect} from 'bun:test';

// The popover stack's spellings the served document holds.
export const stack = page => page.evaluate(async () => [...new Set(
  ((await (await fetch(location.href)).text()).match(/\bpStack\b|'beforetoggle'|\b_po\b/g) ?? [])
    .map(spelling => spelling.replaceAll("'", '')))].sort());

export function popoverStack(add, {ready, draft, recover, settled, developmentVerdict, modes}) {
  // The same page without a popover ships no popover stack. A patch that detaches the focused
  // field and throws is refused; the dialog closes, the field comes back, and focus with it.
  async function detachedFieldRollback(page, url, mode) {
    await ready(page, url);
    expect(await stack(page)).toEqual([]);
    const saved = await draft(page);
    const verdict = await page.evaluate(() => {
      const pane = probe.by('pane');
      const origRemove = Element.prototype.remove;
      Element.prototype.remove = function () {
        if (this !== pane) return origRemove.call(this);
        Element.prototype.remove = origRemove;
        const parent = pane.parentNode, next = pane.nextSibling;
        origRemove.call(pane);
        probe.openedThenDetached = probe.by('dialog').open && !pane.isConnected;
        // Put the pane back after the turn's rollback, before its abort restores focus.
        const origClear = Set.prototype.clear;
        Set.prototype.clear = function () {
          Set.prototype.clear = origClear;
          const res = origClear.call(this);
          parent.insertBefore(pane, next);
          return res;
        };
        const err = new DOMException('patch threw after detaching the field', 'InvalidStateError');
        probe.faults.push(err.name);
        throw err;
      };
      return probe.press('reveal');
    });
    developmentVerdict(mode, verdict, 'CommitRefused');
    expect(await page.evaluate(() => probe.faults)).toEqual(['InvalidStateError']);
    await settled(page);
    const read = () => page.evaluate(() => {
      const {draftNode, focus, value} = probe.snapshot();
      return {opened: probe.openedThenDetached ?? null, dialogOpen: probe.by('dialog').open,
        draftNode, focus, value};
    });
    const before = {opened: true, dialogOpen: false, draftNode: true, focus: true, value: 'typed draft'};
    const after = await read();
    const recovery = await recover(page, saved);
    return {before, after, extra: {recovery: recovery.fromSavedCount}, detail: {verdict, recovery}};
  }

  const detachedField = 'releaseDialogs detached field refocused without a popover stack';
  add(detachedField, 'interaction', detachedFieldRollback);
  add(detachedField + ' rejects a lost focus', 'interaction', detachedFieldRollback, modes, {
    from: 'try{restoreDialogs(_df);}', to: 'try{restoreDialogs(null);}', failures: ['focus'],
  });
}
