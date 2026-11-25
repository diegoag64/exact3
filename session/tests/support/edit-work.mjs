import assert from "node:assert/strict";

export async function measureSelectionReads(page, wholeTree = false, excessiveWrite = false) {
  await page((wholeTree, excessiveWrite) => {
    const original = Element.prototype.querySelectorAll;
    const evaluate = Document.prototype.evaluate;
    const closest = Element.prototype.closest;
    const work = [];
    const writes = [];
    const host = document.body.sessionHost;
    let count;
    const mounted = host.mounted;
    host.mounted = function (sites, elements) {
      if (count?.reader === 'readSelected') {
        count.candidates += elements?.length ?? Infinity;
        count.visited += elements?.length ?? Infinity;
      }
      return mounted.call(this, sites, elements);
    };
    for (const method of ['selectionNode', 'readSelected']) {
      const read = host[method];
      host[method] = function (...args) {
        count = { reader: method, visited: 0, candidates: 0, selectors: 0, xpath: 0 };
        work.push(count);
        try {
          if (wholeTree && method === 'selectionNode') {
            for (const node of document.body.querySelectorAll('[data-site]')) void node.dataset.site;
          }
          return read.apply(this, args);
        } finally { count = null; }
      };
    }
    const setTokens = host.setTokens;
    host.setTokens = function (...args) {
      count = { reader: 'setTokens', visited: 0, candidates: 0, selectors: 0, xpath: 0 };
      writes.push(count);
      try {
        if (excessiveWrite && writes.length === 2) {
          for (const node of document.body.querySelectorAll('[data-site]')) void node.dataset.site;
        }
        return setTokens.apply(this, args);
      } finally { count = null; }
    };
    Document.prototype.evaluate = function (...args) {
      if (count) count.xpath++;
      return evaluate.apply(this, args);
    };
    Element.prototype.closest = function (selector) {
      if (count?.reader === 'selectionNode' && selector === '[hidden],[inert]') {
        count.candidates++;
        count.visited++;
      }
      return closest.call(this, selector);
    };
    Element.prototype.querySelectorAll = function (selector) {
      if (!count || !selector.startsWith('[data-site')) return original.call(this, selector);
      const reading = count;
      reading.selectors++;
      const rows = original.call(this, selector);
      if (selector !== '[data-site]') return rows;
      reading.candidates += rows.length;
      return new Proxy(rows, {
        get(target, key) {
          if (typeof key === 'string' && /^\d+$/.test(key)) reading.visited++;
          const value = Reflect.get(target, key, target);
          return key === Symbol.iterator ? Array.prototype.values : value;
        },
      });
    };
    self.heldEditWork = work;
    self.checkedWrites = writes;
  }, wholeTree, excessiveWrite);
}

export function boundedReads(work, instances) {
  assert.deepEqual(work.map(read => read.reader), ['selectionNode', 'readSelected']);
  for (const { reader, visited, candidates, selectors, xpath } of work) {
    assert.equal(xpath, 0, `${reader} used XPath to enumerate the presentation`);
    assert(visited <= instances && candidates <= instances,
      `${reader} visited ${visited}, returned ${candidates} mounted candidates, bound ${instances}`);
    assert.equal(selectors, 0, `${reader} queried the DOM for mounted candidates`);
  }
}
