import { readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { frames, input, inputPoint, pageFor, selector, servePublication, traceStart, until } from './bar-driver.mjs';

const root = resolve(import.meta.dir, '../..');
const offsets = [0, 4, 8, 16, 32];
const profiles = {
  linux_epyc_9454: { cpu_slowdown: 1 },
  mobile_lab: Bun.TOML.parse(readFileSync(resolve(root, 'apps/web-fixture/bar.toml'), 'utf8')).profiles.mobile_lab,
};
const cases = [
  { route: 'counter', url: '/counter', target: 'counter-increment', listeners: ['click'],
    outcome: `${selector('counter-value')}?.textContent === '1'` },
  { route: 'product', url: '/products/fold-box?category=storage', target: 'cart-add', listeners: ['click'],
    outcome: `${selector('cart-value')}?.textContent === '1 object in your cart'` },
  { route: 'form', url: '/form', target: 'form-submit', listeners: ['click', 'input', 'submit', 'submit action'],
    outcome: `!!${selector('form-error')}?.getClientRects().length` },
  { route: 'live', url: '/live', target: 'live-mark', listeners: ['click'],
    outcome: `${selector('live-mark-state')}?.textContent === 'Marked'` },
  { route: 'products', url: '/products', target: 'filter-storage', listeners: [],
    outcome: `location.search === '?category=storage' && !!${selector('product-list')}` },
  { route: 'marketing', url: '/', target: 'shop-link', listeners: [],
    outcome: `location.pathname === '/products' && !!${selector('product-list')}` },
  { route: 'docs', url: '/docs', target: 'article-repeat-link', listeners: [],
    outcome: `location.hash === '#repeat' && ${selector('article-repeat')}?.getBoundingClientRect().bottom > 0 &&
      ${selector('article-repeat')}?.getBoundingClientRect().top < innerHeight` },
  { route: 'notfound', url: '/absent', target: 'missing-home', listeners: [],
    outcome: `location.pathname === '/' && !!${selector('marketing-page')}` },
];

export function activationWindow(reading, required) {
  for (const kind of required) {
    if (!Number.isFinite(reading.listeners[kind])) throw Error(`missing ${kind} attachment`);
  }
  if (!Number.isFinite(reading.paint) || !Number.isFinite(reading.contentful)) throw Error('missing paint');
  if (!required.length) return null;
  const ready = Math.max(...required.map(kind => reading.listeners[kind]));
  return { ready, paint: ready - reading.paint, contentful: ready - reading.contentful };
}

export function pressOutcome(hit, target, visible) {
  if (!hit?.trusted) return 'unverified';
  if (hit.target !== target) return 'unexposed';
  return visible ? 'presented' : 'lost';
}

export function lostPresses(readings) {
  return readings.flatMap(row => {
    const lost = row.presses.filter(press => press.status === 'lost').length;
    return lost ? [`cold-activation/${row.route}/${row.profile}: ${lost}/${row.presses.length} trusted presses lost`] : [];
  });
}

function observe({ target, watchArrival, drawer }, pointFor) {
  const data = globalThis.activationReading = { listeners: {}, origin: performance.timeOrigin };
  const send = (kind, payload) => barActivationSignal(JSON.stringify({ kind, ...payload }));
  const point = () => {
    const node = document.querySelector(`[data-testid="${target}"]`);
    if (!node?.checkVisibility() || node.disabled || node.closest('[inert]')) return null;
    const box = node.getBoundingClientRect(), v = visualViewport;
    if (box.left >= v.offsetLeft + v.width || box.right <= v.offsetLeft ||
        box.top >= v.offsetTop + v.height || box.bottom <= v.offsetTop) return null;
    return pointFor(box, v);
  };
  data.point = point;
  if (drawer) {
    const fill = CanvasRenderingContext2D.prototype.fillRect;
    CanvasRenderingContext2D.prototype.fillRect = function (...args) {
      const result = fill.apply(this, args);
      if (data.firstFill === undefined && this.canvas.parentElement?.dataset.testid === 'line-map') {
        data.firstFill = performance.now();
        performance.mark('bar-first-draw');
        requestAnimationFrame(() => { data.firstDrawFrame = performance.now(); });
      }
      return result;
    };
  }
  for (let proto = HTMLElement.prototype; proto; proto = Object.getPrototypeOf(proto)) {
    const click = Object.getOwnPropertyDescriptor(proto, 'onclick');
    if (!click?.set) continue;
    Object.defineProperty(proto, 'onclick', {
      ...click,
      set(listener) {
        click.set.call(this, listener);
        if (listener && this.dataset?.testid === target) data.listeners.click ??= performance.now();
      },
    });
    break;
  }
  const listen = EventTarget.prototype.addEventListener;
  EventTarget.prototype.addEventListener = function (kind, listener, options) {
    listen.call(this, kind, listener, options);
    if (kind === 'input' && this.dataset?.testid === 'reply-address') data.listeners.input ??= performance.now();
    if (kind === 'submit' && this instanceof Element && this.contains(document.querySelector('[data-testid="reply-address"]')))
      data.listeners.submit ??= performance.now();
    if (kind === 'click' && this.dataset?.testid === target) data.listeners.click ??= performance.now();
  };
  const attr = Element.prototype.setAttribute;
  Element.prototype.setAttribute = function (name, value) {
    attr.call(this, name, value);
    if (name === 'data-submit' && this.dataset.testid === 'reply-address')
      data.listeners['submit action'] ??= performance.now();
  };
  listen.call(document, 'pointerdown', event => {
    send('press', { target: event.target.closest('[data-testid]')?.dataset.testid, time: event.timeStamp,
      epoch: performance.timeOrigin + event.timeStamp, trusted: event.isTrusted });
  }, true);
  if (watchArrival) listen.call(navigation, 'navigate', event => {
    if (new URL(event.destination.url).pathname !== '/products/fold-box') return;
    data.arrival = { start: performance.now() };
    send('navigation', { at: performance.timeOrigin + data.arrival.start, point: null });
    const frame = () => {
      const location = point();
      if (location) {
        data.arrival.firstFrame = performance.now();
        performance.mark('bar-first-arrival');
        send('arrival', { at: data.origin + data.arrival.firstFrame, point: location });
      } else if (performance.now() - data.arrival.start < 2500) requestAnimationFrame(frame);
    };
    requestAnimationFrame(frame);
  });
  new PerformanceObserver(list => {
    for (const event of list.getEntries()) {
      if (event.name === 'first-contentful-paint') data.contentful = event.startTime;
      if (event.name !== 'first-paint') continue;
      data.paint = event.startTime;
      send('paint', { at: data.origin + data.paint, point: point(), observed: performance.now() });
    }
  }).observe({ type: 'paint', buffered: true });
}

async function press(p, point) {
  const options = { ...point, button: 'left', clickCount: 1 };
  await Promise.all(['mousePressed', 'mouseReleased'].map(type => p.call('Input.dispatchMouseEvent', { type, ...options })));
}

async function sample(profile, definition, server, { offset, event = 'paint', point: fallback, chunk } = {}) {
  const p = await pageFor(profile, { observe: false });
  const signals = [], expected = Promise.withResolvers();
  const listener = message => {
    if (message.sessionId !== p.sessionId) return;
    if (event === 'drawer-request' && message.method === 'Network.requestWillBeSent' &&
        new URL(message.params.request.url).pathname.startsWith('/drawers/')) {
      expected.resolve({ at: message.params.wallTime * 1000, pending: message.params.requestId });
    }
    if (message.method !== 'Runtime.bindingCalled' || message.params.name !== 'barActivationSignal') return;
    const signal = JSON.parse(message.params.payload);
    signals.push(signal);
    if (signal.kind === event) expected.resolve(signal);
  };
  p.browser.cdp.listeners.push(listener);
  const watched = definition.route === 'product-region';
  let finishTrace;
  try {
    await p.call('Runtime.enable');
    await p.call('Runtime.addBinding', { name: 'barActivationSignal' });
    if (definition.drawer) await p.call('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-color-scheme', value: 'light' }] });
    await p.call('Page.addScriptToEvaluateOnNewDocument', {
      source: `(${observe})(${JSON.stringify({ target: definition.target, watchArrival: watched, drawer: definition.drawer })}, ${inputPoint})`,
    });
    const url = new URL(definition.url, server.url);
    if (watched) {
      await p.call('Page.navigate', { url: new URL('/counter', url).href });
      await until(p, `!!${selector('counter-increment')}?.onclick`);
      await p.evaluate('self.activationDocument = true');
      await input(p, 'nav-products', false);
      await until(p, `location.pathname === '/products' && !!${selector('product-list')}`);
      signals.length = 0;
      if (offset === undefined) finishTrace = await traceStart(p, ['blink.user_timing']);
      // Do not await the navigation, so the scheduled press can run while the region is pending.
      const transit = input(p, 'product-fold-box', false);
      transit.catch(error => expected.reject(error));
    } else {
      if (definition.drawer && offset === undefined) finishTrace = await traceStart(p, ['blink.user_timing']);
      const response = await p.call('Page.navigate', { url: url.href });
      if (response.errorText) throw Error(response.errorText);
    }
    let deadline;
    const boundary = await Promise.race([
      expected.promise, new Promise((_, reject) => { deadline = setTimeout(() => reject(Error(`missing ${event} signal`)), 8000); }),
    ]).finally(() => clearTimeout(deadline));
    if (offset !== undefined) {
      await Bun.sleep(Math.max(0, boundary.at + offset - Date.now()));
      const coordinate = event === 'drawer-request' ? await p.evaluate('self.activationReading.point()') : boundary.point ?? fallback;
      const completed = () => p.events.some(e => e.method === 'Network.loadingFinished' && e.params.requestId === boundary.pending);
      const drawer_pending = boundary.pending ? !completed() : null;
      if (coordinate) await press(p, coordinate);
      if (event !== 'navigation') {
        const waiting = definition.listeners.map(kind => `self.activationReading?.listeners[${JSON.stringify(kind)}] != null`);
        await until(p, ['document.readyState === "complete"', ...waiting].join(' && '));
      }
      let visible = false;
      try {
        await until(p, definition.outcome, 1200);
        await frames(p);
        visible = await p.evaluate(definition.outcome);
      } catch (error) {
        if (!error.message.startsWith('Deadline:')) throw error;
      }
      const hit = signals.find(signal => signal.kind === 'press' && signal.epoch >= boundary.at &&
        signal.target !== 'product-fold-box');
      const reading = await p.evaluate('self.activationReading');
      return {
        offset, dispatch_ms: hit ? hit.epoch - boundary.at : null, target: hit?.target ?? null,
        status: !coordinate && !hit ? 'unexposed' : pressOutcome(hit, definition.target, visible),
        drawer_pending,
        listener_ready: hit && definition.listeners.length > 0 && reading
          ? definition.listeners.every(kind => reading.listeners[kind] <= hit.time) : null,
      };
    }
    await until(p, watched ? 'self.activationReading?.arrival?.firstFrame != null' :
      'document.readyState === "complete" && self.activationReading?.contentful != null');
    if (definition.drawer) await until(p, 'self.activationReading?.firstDrawFrame != null');
    const reading = await p.evaluate('self.activationReading');
    let delayToPresentation;
    if (finishTrace) {
      await frames(p);
      const trace = await finishTrace();
      finishTrace = null;
      const mark = trace.find(e => e.name === (watched ? 'bar-first-arrival' : 'bar-first-draw'));
      if (!mark) throw Error('missing renderer presentation mark');
      const onRenderer = e => e.pid === mark.pid && e.tid === mark.tid;
      const paint = trace.find(e => onRenderer(e) && e.name === 'Paint' && e.ts >= mark.ts);
      const feedback = paint && trace.filter(e => onRenderer(e) && e.name === 'AnimationFrame::Presentation' &&
        e.ts >= paint.ts && e.args?.begin_frame_id?.sequence_number > 0).sort((a,b) => a.ts - b.ts)[0];
      // Some canvas commits are compositor-only. Keep the first drawing time even without renderer feedback.
      delayToPresentation = feedback ? (feedback.ts - mark.ts) / 1000 : null;
    }
    if (definition.drawer) {
      const carrier = p.events.filter(e => e.method === 'Network.responseReceived')
        .map(e => new URL(e.params.response.url).pathname).filter(path => path.startsWith('/drawers/'));
      if (!carrier.some(path => path.endsWith('.js'))) throw Error('missing drawer carrier transfer');
      return { firstPaint: reading.paint, firstContentfulPaint: reading.contentful,
        firstFill: reading.firstFill, firstDrawFrame: reading.firstDrawFrame, carrier, delayToPresentation,
        paintGap: reading.firstFill - reading.paint, contentfulGap: reading.firstFill - reading.contentful,
        window: activationWindow(reading, definition.listeners) };
    }
    if (watched) {
      const resource = await p.evaluate(`performance.getEntriesByName(${JSON.stringify(new URL(chunk, server.url).href)}).at(-1)?.toJSON()`);
      if (!resource || !await p.evaluate('self.activationDocument === true')) throw Error('missing same-document region transfer');
      const ready = reading.listeners.click;
      if (!Number.isFinite(ready)) throw Error('missing fetched click attachment');
      const shown = delayToPresentation === null ? null : reading.arrival.firstFrame + delayToPresentation;
      return { ready, ...reading.arrival, chunk_start: resource.startTime, chunk_end: resource.responseEnd,
        frame_gap: ready - reading.arrival.firstFrame, presentation_gap: shown === null ? null : ready - shown,
        point: boundary.point };
    }
    return { firstPaint: reading.paint, firstContentfulPaint: reading.contentful,
      window: activationWindow(reading, definition.listeners), listeners: reading.listeners, point: boundary.point };
  } finally {
    if (finishTrace) await finishTrace();
    p.browser.cdp.listeners.splice(p.browser.cdp.listeners.indexOf(listener), 1);
    await p.close();
  }
}

async function run(site, output, filter, repeats) {
  if (!Number.isSafeInteger(repeats) || repeats < 1) throw Error('Activation samples must be a positive integer');
  const drawer = { route: 'drawer', url: '/', target: 'scheme-dark', listeners: ['click'], drawer: true,
    outcome: "getComputedStyle(document.documentElement).colorScheme === 'dark'" };
  const receipt = filter === 'drawer' ? {} : await Bun.file(resolve(site, 'reading.json')).json();
  const { server } = servePublication(site);
  const routed = { ...cases.find(row => row.route === 'product'), route: 'product-region' };
  const readings = [], failures = [];
  try {
    for (const [name, profile] of Object.entries(profiles)) {
      for (const definition of filter === 'drawer' ? [drawer] : receipt.regions ? [...cases, routed] : cases) {
        if (filter === 'static' ? definition.listeners.length > 0 : filter && definition.route !== filter) continue;
        const fetched = definition === routed;
        if ((fetched || definition.drawer) && name !== 'mobile_lab') continue;
        const row = { route: definition.route, profile: name, windows: [], presses: [], in_flight: [] };
        readings.push(row);
        const event = fetched ? 'arrival' : 'paint', chunk = receipt.regions?.templates.product;
        const probe = async (into, options) => {
          try { into.push(await sample(profile, definition, server, { event, chunk, ...options })); }
          catch (error) { failures.push(`${name}/${definition.route}/${into.length}: ${error.message}`); }
        };
        for (let n = 0; n < repeats; n++) await probe(row.windows);
        for (const offset of offsets) for (let n = 0; n < repeats; n++) {
          await probe(row.presses, { offset, event: definition.drawer ? 'drawer-request' : event });
          if (fetched && row.windows[0]?.point) {
            await probe(row.in_flight, { offset, event: 'navigation', point: row.windows[0].point });
          }
        }
        const unverified = [...row.presses, ...row.in_flight].filter(press => press.status === 'unverified').length;
        if (unverified) failures.push(`cold-activation/${row.route}/${row.profile}: ${unverified} attempts lack trusted input evidence`);
        console.info(JSON.stringify({
          route: row.route, profile: name, windows: row.windows.length, presses: row.presses.length,
          lost: row.presses.filter(press => press.status === 'lost').length,
          unexposed: row.presses.filter(press => press.status === 'unexposed').length,
          unverified, failures,
        }));
        writeFileSync(output, JSON.stringify({ readings, failures, findings: lostPresses(readings) }, null, 2));
      }
    }
  } finally { server.stop(true); }
  if (!readings.length) failures.push(`missing activation case ${filter}`);
  for (const finding of lostPresses(readings)) console.info(finding);
  return [...failures, ...lostPresses(readings)];
}

if (import.meta.main) {
  const [site, output, filter, repeats] = process.argv.slice(2);
  if (!site || !output) throw Error('Pass the release publication directory and output JSON path');
  const failures = await run(site, output, filter, repeats === undefined ? 5 : Number(repeats));
  process.exitCode = failures.length ? 1 : 0;
}
