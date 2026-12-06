import { describe, expect, mock, test } from 'bun:test';

mock.module('./navigation.js', () => ({ inertAncestor: () => false }));
mock.module('./motion-glue.js', () => ({
  motionController: () => ({
    animate: () => {},
    retire: () => {},
    style: () => {},
    commit: () => {},
    followTimelines: () => {},
    heightBinding: () => {},
    attachHeightDrag: () => {},
    attachSwipe: () => {},
    destroy: () => {},
  }),
}));
mock.module('./transform.js', () => ({
  transformDrags: () => ({
    request: () => ({ accepted: false }),
    reconcile: () => [],
    attach: () => {},
    ended: () => {},
    gone: () => {},
  }),
}));
mock.module('./arrange.js', () => ({
  arrangeDrags: () => ({
    controller: { state: () => {} },
    request: () => ({ accepted: false }),
    before: () => {},
    reconcile: () => {},
    handle: () => {},
    gone: () => {},
  }),
}));
mock.module('./drag-target.js', () => ({ dragTarget: () => null }));

const { engine } = await import('./motion.js');

describe('host/web-js/motion.js visibility, layout cause, and stillness wiring (LLP 1214.001)', () => {
  test('forwards IntersectionObserver visibility, environment layout cause, and session stillness to motion.wasm', async () => {
    const calls = [];
    const mem = new WebAssembly.Memory({ initial: 1 });
    const mockExports = {
      memory: mem,
      m_in: () => 0,
      m_out: () => 0,
      m_scratch: () => 0,
      m_transitions: (id, len) => { calls.push(['transitions', id, len]); return 1; },
      m_observe: (id, x, y) => { calls.push(['observe', id, x, y]); return 1; },
      m_observe_cause: (id, x, y, _px, _py, _s, _r, _o, _sup, _vx, _vy, cause) => {
        calls.push(['observe_cause', id, x, y, cause]);
        return 1;
      },
      m_set_visible: (id, visible) => { calls.push(['set_visible', id, visible]); },
      m_set_still: still => { calls.push(['set_still', still]); },
      m_remove: id => { calls.push(['remove', id]); },
      m_lower: () => 0,
      m_settle: () => -1,
      m_gesture: () => 0,
    };

    const observed = new Set();
    let ioCallback = null;
    class FakeIntersectionObserver {
      constructor(cb) { ioCallback = cb; }
      observe(el) { observed.add(el); }
      unobserve(el) { observed.delete(el); }
    }

    const prevFiles = globalThis.__files;
    const prevInstantiate = WebAssembly.instantiate;
    const prevIO = globalThis.IntersectionObserver;
    const prevExact = globalThis.exact;
    try {
      globalThis.__files = () => new Uint8Array([0]);
      WebAssembly.instantiate = async () => ({ instance: { exports: mockExports } });
      globalThis.IntersectionObserver = FakeIntersectionObserver;
      globalThis.exact = { After: [] };

      const el = { id: 'box-7', style: { cssText: '' }, isConnected: true };
      const views = new Map([[7, el]]);
      const hooks = {};
      const m = await engine({
        clock: { agent: true, now: 100 },
        wall: () => 100,
        views,
        viewId: e => (e === el ? 7 : null),
        hooks,
        say: () => {},
        inflight: { n: 0 },
      });

      // First observation subscribes element to IntersectionObserver and calls m_observe.
      m.observe(7, ['10px 20px', 1, 0, 1, 'translate -exact-spring()', null]);
      expect(observed.has(el)).toBe(true);
      expect(calls).toContainEqual(['observe', 7, 10, 20]);

      // IntersectionObserver callbacks forward visibility directly to m_set_visible.
      ioCallback([{ target: el, isIntersecting: false }]);
      ioCallback([{ target: el, isIntersecting: true }]);
      expect(calls).toContainEqual(['set_visible', 7, 0]);
      expect(calls).toContainEqual(['set_visible', 7, 1]);

      // Environment cause routes through m_observe_cause(..., cause = 1).
      m.observe(7, ['40px 50px', 1, 0, 1, 'translate -exact-spring()', null], 'environment');
      expect(calls).toContainEqual(['observe_cause', 7, 40, 50, 1]);

      // Direct setVisible and setStill forward cleanly.
      m.setVisible(7, false);
      m.setStill(true);
      expect(calls).toContainEqual(['set_still', 1]);

      // gone() unobserves the element and calls m_remove.
      m.gone(7);
      expect(observed.has(el)).toBe(false);
      expect(calls).toContainEqual(['remove', 7]);
    } finally {
      globalThis.__files = prevFiles;
      WebAssembly.instantiate = prevInstantiate;
      globalThis.IntersectionObserver = prevIO;
      globalThis.exact = prevExact;
    }
  });
});
