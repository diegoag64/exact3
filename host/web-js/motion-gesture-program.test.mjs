import { describe, expect, mock, test } from 'bun:test';

const animateOps = [];
mock.module('./navigation.js', () => ({ inertAncestor: () => false }));
mock.module('./motion-glue.js', () => ({
  motionController: () => ({
    animate: op => animateOps.push({ op, translateAtCall: op._elRef?.style?.translate }),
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

describe('host/web-js/motion.js GestureProgram attachProgram wiring (LLP 1215.001)', () => {
  test('applies touch-action, streams live Present DOM writes, persists committed detent BEFORE api.animate, filters child lostpointercapture, and detaches on gone()', async () => {
    animateOps.length = 0;
    const mem = new WebAssembly.Memory({ initial: 2 });
    const f64InPtr = 256; // 8-byte aligned
    const gpOutPtr = 1024; // 8-byte aligned, disjoint from opsOutPtr
    const opsOutPtr = 2048; // 8-byte aligned
    let gpOutLen = 0;
    let opsOutLen = 0;
    const pointerCalls = [];
    const removedPrograms = [];

    const writeGp = arr => {
      new Float64Array(mem.buffer, gpOutPtr, arr.length).set(arr);
      gpOutLen = arr.length;
    };
    const writeOps = arr => {
      new Float64Array(mem.buffer, opsOutPtr, arr.length).set(arr);
      opsOutLen = arr.length;
    };

    const el = {
      id: 'sheet-7',
      style: { cssText: '', touchAction: 'auto', translate: '0px 0px' },
      isConnected: true,
      listeners: new Map(),
      addEventListener(t, fn) { this.listeners.set(t, fn); },
      removeEventListener(t, fn) { if (this.listeners.get(t) === fn) this.listeners.delete(t); },
      dispatch(e) { this.listeners.get(e.type)?.(e); },
    };

    let translateWhenSpringAnimated = null;
    const prevAnimatePush = animateOps.push.bind(animateOps);
    animateOps.push = item => {
      if (item.op.values && item.op.values.length > 0) {
        translateWhenSpringAnimated = el.style.translate;
      }
      return prevAnimatePush(item);
    };

    const mockExports = {
      memory: mem,
      m_in: () => 0,
      m_in_f64: len => (len <= 64 ? f64InPtr : 0),
      m_out: () => opsOutPtr,
      m_scratch: () => 0,
      m_transitions: () => 1,
      m_observe: () => 1,
      m_remove: () => {},
      m_lower: () => opsOutLen,
      m_settle: () => -1,
      m_gesture: () => 0,
      m_gp_events: () => gpOutLen,
      m_gp_events_out: () => gpOutPtr,
      m_gp_register_detents: (node, prop, count) => {
        const detents = Array.from(new Float64Array(mem.buffer, f64InPtr, count));
        expect(node).toBe(7);
        expect(prop).toBe(0);
        expect(detents).toEqual([0, 300, 600]);
        return 42;
      },
      m_gp_remove: pid => { removedPrograms.push(pid); gpOutLen = 0; return 1; },
      // PAN_LEFT | PAN_RIGHT | PINCH_ZOOM = 0b010011 => 'pan-x pinch-zoom'
      m_gp_touch_action: () => 0x13,
      m_gp_pointer: (pid, phase, x, y, timeS, lead, trail, hitLen) => {
        const hit = phase === 0 ? Array.from(new Float64Array(mem.buffer, f64InPtr, hitLen)) : [];
        pointerCalls.push({ pid, phase, x, y, timeS, lead, trail, hit });
        if (phase === 1 && y === 120) {
          // Began + live Present
          writeGp([
            1, 42, 7, 0, 0, 0, 0, 0, 0, 0,
            2, 42, 7, 0, 0, 120,
          ]);
          return 1 | 2;
        }
        if (phase === 2) {
          // Ended with committed detent [0, 300] + spring op ready in m_lower
          writeGp([
            1, 42, 7, 0, 2, 1, 0, 300, 0, 450,
            3, 7, 0,
          ]);
          writeOps([
            1, 7, 0, timeS, 0, 0.3, 2,
            0, 120, 0, 0,
            0, 300, 0, 0,
          ]);
          return 1 | 2 | 4;
        }
        gpOutLen = 0;
        return 1;
      },
    };

    const prevFiles = globalThis.__files;
    const prevInstantiate = WebAssembly.instantiate;
    const prevExact = globalThis.exact;
    try {
      globalThis.__files = () => new Uint8Array([0]);
      WebAssembly.instantiate = async () => ({ instance: { exports: mockExports } });
      globalThis.exact = { After: [] };

      const views = new Map([[7, el]]);
      const m = await engine({
        clock: { agent: true, now: 100 },
        wall: () => 100,
        views,
        viewId: e => (e === el ? 7 : null),
        hooks: {},
        say: () => {},
        inflight: { n: 0 },
      });

      const pid = m.gestureProgram.registerDetents(7, 'translate', [0, 300, 600], 0.2);
      expect(pid).toBe(42);
      expect(m.gestureProgram.touchAction(7)).toBe('pan-x pinch-zoom');

      const seenEvents = [];
      const seenPresent = [];
      const seenHaptics = [];
      m.gestureProgram.attachProgram(el, pid, {
        onEvent: ev => seenEvents.push(ev),
        onPresent: ev => seenPresent.push(ev),
        onHaptic: ev => seenHaptics.push(ev),
      });
      expect(el.style.touchAction).toBe('pan-x pinch-zoom');

      // 1. Child bubbling lostpointercapture MUST be ignored!
      const child = { id: 'child-btn' };
      el.dispatch({ type: 'lostpointercapture', target: child, pointerId: 1, clientX: 50, clientY: 50, timeStamp: 100 });
      expect(pointerCalls.length).toBe(0);

      // 2. Down + Move (Began + Tag 2.0 live DOM Present write + WAAPI cancel on Began)
      el.dispatch({ type: 'pointerdown', target: el, pointerId: 1, clientX: 50, clientY: 100, timeStamp: 100 });
      expect(pointerCalls[0].hit).toEqual([7]);
      el.dispatch({ type: 'pointermove', target: el, pointerId: 1, clientX: 50, clientY: 120, timeStamp: 116 });
      expect(el.style.translate).toBe('0px 120px');
      expect(seenPresent.length).toBe(1);
      // Began cancels any in-flight WAAPI spring (values: [])
      expect(animateOps.some(a => a.op.id === 7 && a.op.property === 'translate' && a.op.values.length === 0)).toBe(true);

      // 3. Up (Ended): committed target '0px 300px' MUST be written BEFORE api.animate(spring) runs!
      el.dispatch({ type: 'pointerup', target: el, pointerId: 1, clientX: 50, clientY: 120, timeStamp: 132 });
      expect(el.style.translate).toBe('0px 300px');
      expect(translateWhenSpringAnimated).toBe('0px 300px');
      expect(seenHaptics).toEqual([{ type: 'haptic', node: 7, kind: 'selection' }]);
      expect(seenEvents.map(e => e.kind)).toEqual(['began', 'ended']);

      // 4. gone(7) auto-detaches listeners, restores touchAction, and unregisters program 42!
      m.gone(7);
      expect(el.style.touchAction).toBe('auto');
      expect(el.listeners.size).toBe(0);
      expect(removedPrograms).toEqual([42]);
    } finally {
      globalThis.__files = prevFiles;
      WebAssembly.instantiate = prevInstantiate;
      globalThis.exact = prevExact;
    }
  });

  test('wires m.gesture(el, dsl) via m_gp_register_dsl and migrates m.swipe(el) onto GestureProgram (LLP 1215.002)', async () => {
    const mem = new WebAssembly.Memory({ initial: 2 });
    const textPtr = 64;
    const f64InPtr = 256;
    const gpOutPtr = 1024;
    const opsOutPtr = 2048;
    let gpOutLen = 0;
    const registeredDsls = [];
    const registeredSwipes = [];
    const writeGp = arr => {
      new Float64Array(mem.buffer, gpOutPtr, arr.length).set(arr);
      gpOutLen = arr.length;
    };

    const swipeEl = {
      id: 'row-9',
      style: { cssText: '', touchAction: '', translate: '0px 0px' },
      isConnected: true,
      listeners: new Map(),
      addEventListener(t, fn) { this.listeners.set(t, fn); },
      removeEventListener(t, fn) { if (this.listeners.get(t) === fn) this.listeners.delete(t); },
      dispatch(e) { this.listeners.get(e.type)?.(e); },
    };
    let swipeFired = 0;
    swipeEl.$swipe = () => { swipeFired += 1; };

    const mockExports = {
      memory: mem,
      m_in: () => textPtr,
      m_in_f64: len => (len <= 64 ? f64InPtr : 0),
      m_out: () => opsOutPtr,
      m_scratch: () => 0,
      m_transitions: () => 1,
      m_observe: () => 1,
      m_remove: () => {},
      m_lower: () => 0,
      m_settle: () => -1,
      m_gesture: i => (i === 0 ? 64 : i === 1 ? 0.2 : 0),
      m_gp_events: () => gpOutLen,
      m_gp_events_out: () => gpOutPtr,
      m_gp_register_dsl: (node, len) => {
        const text = new TextDecoder().decode(new Uint8Array(mem.buffer, textPtr, len));
        registeredDsls.push({ node, text });
        return 77;
      },
      m_gp_register_swipe: (node, dir, knee, res) => {
        registeredSwipes.push({ node, dir, knee, res });
        return 88;
      },
      m_gp_remove: () => 1,
      m_gp_touch_action: () => 0x1c, // pan-y pinch-zoom
      m_gp_pointer: (_pid, phase, x) => {
        if (phase === 1) {
          writeGp([1, 88, 9, 0, 0, 0, 0, 0, 0, 0, 2, 88, 9, 0, x, 0]);
          return 1 | 2;
        }
        if (phase === 2) {
          writeGp([1, 88, 9, 0, 2, 0, 0, 0, 200, 0, 4, 9, 9, 0, 0, 0, 0, 0, 0]);
          return 1 | 2 | 4;
        }
        gpOutLen = 0;
        return 1;
      },
    };

    const prevFiles = globalThis.__files;
    const prevInstantiate = WebAssembly.instantiate;
    const prevExact = globalThis.exact;
    try {
      globalThis.__files = () => new Uint8Array([0]);
      WebAssembly.instantiate = async () => ({ instance: { exports: mockExports } });
      globalThis.exact = { After: [] };

      const views = new Map([[9, swipeEl]]);
      const m = await engine({
        clock: { agent: true, now: 0 },
        wall: () => 0,
        views,
        viewId: e => (e === swipeEl ? 9 : null),
        hooks: {},
        say: () => {},
        inflight: { n: 0 },
      });

      // 1. Contract DSL registration via m.gesture(el, dsl)
      m.gesture(swipeEl, 'detents(translate, 0, 300)');
      expect(registeredDsls).toEqual([{ node: 9, text: 'detents(translate, 0, 300)' }]);

      // 2. Unified m.swipe(el) routes through GestureProgram and triggers el.$swipe past knee!
      m.swipe(swipeEl);
      expect(registeredSwipes).toEqual([{ node: 9, dir: 0, knee: 64, res: 0.2 }]);
      expect(swipeEl.style.touchAction).toBe('pan-y pinch-zoom');
      swipeEl.dispatch({ type: 'pointerdown', target: swipeEl, pointerId: 1, clientX: 0, clientY: 0, timeStamp: 0 });
      swipeEl.dispatch({ type: 'pointermove', target: swipeEl, pointerId: 1, clientX: 80, clientY: 0, timeStamp: 16 });
      swipeEl.dispatch({ type: 'pointerup', target: swipeEl, pointerId: 1, clientX: 80, clientY: 0, timeStamp: 32 });
      expect(swipeFired).toBe(1);
    } finally {
      globalThis.__files = prevFiles;
      WebAssembly.instantiate = prevInstantiate;
      globalThis.exact = prevExact;
    }
  });
});
