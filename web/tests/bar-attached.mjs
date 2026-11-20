// Contributor-only browser attachment and phone measurements.
import { createHash } from 'node:crypto';
import { mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  buildPublication, frames, input, inputPoint, navigate, outcomeFor, pageFor, presented, repeat,
  selector, servePublication, summarize, until,
} from './bar-driver.mjs';

const barPath = fileURLToPath(new URL('../../apps/web-fixture/bar.toml', import.meta.url));
const timeout = 15000;

export async function openDevTools(url) {
  const socket = new WebSocket(url);
  const opened = Promise.withResolvers();
  const pending = new Map(), listeners = [];
  let next = 0;
  const failed = () => {
    opened.reject(Error('DevTools websocket could not connect'));
    for (const request of pending.values()) request.reject(Error(`DevTools websocket closed during ${request.method}`));
  };
  socket.addEventListener('error', failed);
  socket.addEventListener('close', failed);
  socket.addEventListener('open', opened.resolve, { once: true });
  socket.addEventListener('message', ({ data }) => {
    const message = JSON.parse(data);
    if (!message.id) {
      for (const listener of [...listeners]) listener(message);
      return;
    }
    const request = pending.get(message.id);
    if (message.error) request?.reject(Object.assign(Error(`${request.method}: ${message.error.message}`), { protocol: true }));
    else request?.resolve(message.result);
  });
  const timer = setTimeout(() => opened.reject(Error('Deadline opening the DevTools websocket')), timeout);
  try { await opened.promise; }
  catch (error) { socket.close(); throw error; }
  finally { clearTimeout(timer); }
  return {
    listeners,
    async send(method, params = {}, sessionId) {
      const id = ++next, request = Promise.withResolvers();
      pending.set(id, { ...request, method });
      const deadline = setTimeout(() => request.reject(Error(`Deadline waiting for ${method}`)), timeout);
      try {
        if (socket.readyState !== WebSocket.OPEN) throw Error(`DevTools websocket closed before ${method}`);
        socket.send(JSON.stringify({ id, method, params, sessionId }));
        return await request.promise;
      } finally {
        clearTimeout(deadline);
        pending.delete(id);
      }
    },
    close() { socket.close(); },
  };
}

function httpOrigin(value, flag) {
  let url;
  try { url = new URL(value); } catch {}
  if (!url || !['http:', 'https:'].includes(url.protocol) || url.pathname !== '/' ||
      url.search || url.hash || url.username || url.password) throw Error(`Pass an HTTP origin after ${flag}`);
  return url;
}

export function attachedOptions(args) {
  const value = flag => {
    const index = args.indexOf(flag);
    return index >= 0 && !args[index + 1]?.startsWith('--') ? args[index + 1]?.trim() : undefined;
  };
  const device = value('--device');
  if (!device) throw Error('Pass --device with the name of the browser device');
  const endpoint = httpOrigin(value('--attach'), '--attach');
  const origin = httpOrigin(value('--origin'), '--origin');
  const output = value('--output');
  if (!output) throw Error('Pass --output with a JSON receipt path');
  if (resolve(output) === barPath) throw Error('Pass a JSON receipt path separate from bar.toml');
  const profile = args.includes('--profile') ? value('--profile') : 'phone';
  if (!['phone', 'unthrottled'].includes(profile)) throw Error('Choose --profile phone or --profile unthrottled for the local comparison');
  const record = args.includes('--record');
  if (args.includes('--bytes-only') || args.includes('--repeat-only') || args.includes('--journeys-only')) {
    throw Error('Attached mode reads the full bar. Use --route to select a single route for diagnosis');
  }
  const route = value('--route');
  if (args.includes('--route') && !route) throw Error('Pass a route name after --route');
  if (record && (profile !== 'phone' || route)) throw Error('Run the full phone profile to use --record');
  const build = args.includes('--build'), site = value('--site');
  if (args.includes('--site') && !site) throw Error('Pass a publication directory after --site');
  if (build && site) throw Error('Choose --build or --site');
  return { device, endpoint, origin, output, profile, record, route, build, site };
}

async function http(endpoint, path, method = 'GET') {
  const response = await fetch(new URL(path, endpoint), { method, redirect: 'error', signal: AbortSignal.timeout(timeout) });
  if (!response.ok) throw Error(`DevTools ${method} ${path}: HTTP ${response.status}`);
  return response;
}

function forwardedSocket(endpoint, advertised) {
  const { pathname, search, protocol } = new URL(advertised);
  if (!['ws:', 'wss:'].includes(protocol) || !pathname.startsWith('/devtools/')) throw Error('Invalid DevTools websocket address');
  const socket = new URL(pathname + search, endpoint);
  socket.protocol = endpoint.protocol === 'https:' ? 'wss:' : 'ws:';
  return socket;
}

function networkSettings(profile) {
  if (profile.rtt_ms === undefined) return null;
  const { rtt_ms, down_kbps, up_kbps } = profile;
  if (![rtt_ms, down_kbps, up_kbps].every(value => Number.isFinite(value) && value > 0)) {
    throw Error('Specify positive rtt_ms, down_kbps and up_kbps for the phone profile');
  }
  return { offline: false, latency: rtt_ms, downloadThroughput: down_kbps * 1000 / 8,
    uploadThroughput: up_kbps * 1000 / 8, connectionType: 'cellular3g' };
}

const storageTypes = 'file_systems,indexeddb,local_storage,service_workers,cache_storage,storage_buckets';
const cachePolicy = 'Network.clearBrowserCache is browser-wide and is never called. Cold loads bypass the tab cache and clear only origin-keyed storage. Cookies can span origins and are retained. Repeat loads enable the tab cache and read fromDiskCache.';

function coldControls(page, origin, network) {
  return {
    settings: {
      'Emulation.setCPUThrottlingRate': { rate: 1 },
      'Emulation.setDeviceMetricsOverride': null,
      'Network.emulateNetworkConditions': network,
      'Network.setCacheDisabled': { cold: true, repeat: false },
      'Storage.clearDataForOrigin': { origin: origin.origin, storageTypes },
      cache_policy: cachePolicy,
    },
    async cold() {
      await page.call('Network.setCacheDisabled', { cacheDisabled: true });
      await page.call('Storage.clearDataForOrigin', { origin: origin.origin, storageTypes });
    },
    enableCache() { return page.call('Network.setCacheDisabled', { cacheDisabled: false }); },
  };
}

const androidDevice = ua => typeof ua === 'string' && /\bAndroid\b/i.test(ua);

export async function withAttachedPage(config, profile, observation, read) {
  if (profile.cpu_slowdown !== 1) throw Error('Attached measurements require cpu_slowdown = 1');
  const network = networkSettings(profile);
  if (config.profile === 'phone' && !network) throw Error('The phone profile must declare its network settings');
  const version = await (await http(config.endpoint, '/json/version')).json();
  const { Browser: product, 'User-Agent': user_agent, webSocketDebuggerUrl } = version;
  if (!product || !user_agent) throw Error('DevTools /json/version must report Browser and User-Agent');
  if (config.profile !== 'phone' && androidDevice(user_agent)) throw Error('Use the phone profile for Android');
  const browser = await openDevTools(forwardedSocket(config.endpoint, webSocketDebuggerUrl));
  let targetId, tab, failure;
  async function closeTarget() {
    try {
      const { success } = await browser.send('Target.closeTarget', { targetId });
      if (!success) throw Error('Target.closeTarget refused the owned tab');
    } catch (error) {
      const response = await fetch(new URL('/json/close/' + encodeURIComponent(targetId), config.endpoint),
        { redirect: 'error', signal: AbortSignal.timeout(timeout) });
      if (!response.ok && response.status !== 404) throw Error(`Could not close the owned tab: HTTP ${response.status}`, { cause: error });
    }
    // The close reply acknowledges the request before Chrome destroys the target.
    for (const end = Date.now() + timeout; Date.now() < end; await Bun.sleep(20)) {
      const targets = await (await http(config.endpoint, '/json/list')).json();
      if (!targets.some(target => target.id === targetId)) return;
    }
    throw Error('DevTools did not close the owned tab before the deadline');
  }
  try {
    let sessionId, cdp = browser;
    try {
      ({ targetId } = await browser.send('Target.createTarget', { url: 'about:blank' }));
    } catch (error) {
      if (!error.protocol) throw error;
      const created = await (await http(config.endpoint, '/json/new?about:blank', 'PUT')).json();
      targetId = created.id;
      if (!targetId) throw Error('DevTools /json/new did not name the created target');
      cdp = tab = await openDevTools(forwardedSocket(config.endpoint, created.webSocketDebuggerUrl));
    }
    if (!targetId) throw Error('DevTools Target.createTarget did not name the created target');
    if (!tab) ({ sessionId } = await browser.send('Target.attachToTarget', { targetId, flatten: true }));
    const events = [];
    cdp.listeners.push(message => {
      if (message.sessionId === sessionId) events.push(message);
    });
    const page = {
      browser: { cdp }, sessionId, targetId, events,
      identity: { device: config.device, browser: product, user_agent },
      call(method, params = {}) { return cdp.send(method, params, sessionId); },
      async evaluate(expression) {
        const reply = await this.call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
        if (reply.exceptionDetails) throw Error(reply.exceptionDetails.exception?.description ?? reply.exceptionDetails.text);
        return reply.result.value;
      },
    };
    Object.assign(page, coldControls(page, config.origin, network));
    await page.call('Page.enable');
    await page.call('Network.enable');
    await page.call('Emulation.setCPUThrottlingRate', { rate: 1 });
    if (network) await page.call('Network.emulateNetworkConditions', network);
    if (observation) await page.call('Page.addScriptToEvaluateOnNewDocument', { source: observation });
    return await read(page);
  } catch (error) {
    failure = error;
    throw error;
  } finally {
    try {
      if (targetId) {
        await closeTarget();
      }
    } catch (error) {
      if (!failure) throw error;
      throw new AggregateError([failure, error], `${failure.message}. Cleanup: ${error.message}`);
    } finally {
      tab?.close();
      browser.close();
    }
  }
}

const notRead = reason => `not read: ${reason}`;
const noTrace = 'browser-wide tracing would include unrelated attached tabs';
const noEvent = 'no matching Event Timing entry was reported; the observer exposes the first input and entries at or above 16 ms';
const contextExpression = `({
  hardware_concurrency: navigator.hardwareConcurrency,
  device_memory_gb: navigator.deviceMemory ?? null,
  device_pixel_ratio: devicePixelRatio,
  viewport: { width: innerWidth, height: innerHeight, visual_width: visualViewport.width,
    visual_height: visualViewport.height, scale: visualViewport.scale }
})`;

async function measurementContext(page) {
  return { ...page.identity, ...await page.evaluate(contextExpression), applied: page.settings };
}

async function press(page, point, touch) {
  if (touch) {
    // Send both messages before waiting, so a protocol round trip does not lengthen the gesture.
    await Promise.all([
      page.call('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [point] }),
      page.call('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] }),
    ]);
  } else {
    const mouse = { ...point, button: 'left', clickCount: 1 };
    await Promise.all([
      page.call('Input.dispatchMouseEvent', { type: 'mousePressed', ...mouse }),
      page.call('Input.dispatchMouseEvent', { type: 'mouseReleased', ...mouse }),
    ]);
  }
}

function pageEventTiming() {
  for (const type of ['event', 'first-input']) {
    const report = entries => {
      for (const entry of entries) {
        self.barAttachedEventTiming(JSON.stringify({
          ...entry.toJSON(), kind: type, time_origin: performance.timeOrigin,
          target: entry.target?.getAttribute('data-testid') ?? null,
        }));
      }
    };
    const observer = new PerformanceObserver(list => report(list.getEntries()));
    observer.observe({ type, buffered: true, durationThreshold: 16 });
    addEventListener('pagehide', () => report(observer.takeRecords()));
  }
}

export async function armEventTiming(page) {
  await page.call('Runtime.enable');
  await page.call('Runtime.addBinding', { name: 'barAttachedEventTiming' });
  await page.call('Page.addScriptToEvaluateOnNewDocument', { source: `(${pageEventTiming})()` });
}

export async function readInteraction(page, route, keyboard, touch, warm) {
  const step = route.interaction.find(step => step.measure === 'inp');
  if (route.name === 'live' && !warm) await until(page, `!!${selector('live-item-0')}`, 8000);
  const target = route.name === 'products' && warm ? 'filter-light' : step.target;
  const type = step.op === 'type' ? warm ? 'parcel@example.invalid' : step.value : undefined;
  const element = selector(target);
  await page.evaluate(`${element}.scrollIntoView({block:'center',inline:'nearest'});true`);
  await frames(page);
  const before = await page.evaluate('({ time: performance.now(), origin: performance.timeOrigin })');
  const beforeEvent = page.events.length;
  if (keyboard) await input(page, target, true, type);
  else {
    const point = await page.evaluate(`(${inputPoint})(${element}.getBoundingClientRect(), visualViewport)`);
    await press(page, point, touch);
    if (type !== undefined) await input(page, target, true, type);
  }
  const outcome = await presented(page, step, outcomeFor(route, Number(warm)));
  const outcomeOrigin = await page.evaluate('performance.timeOrigin');
  await Bun.sleep(150);
  // Send timing out of the source document before a native link replaces it.
  const events = page.events.slice(beforeEvent)
    .filter(message => message.method === 'Runtime.bindingCalled' && message.params.name === 'barAttachedEventTiming')
    .map(message => JSON.parse(message.params.payload))
    .filter(entry => entry.time_origin === before.origin && entry.startTime >= before.time &&
      ['pointerdown', 'pointerup', 'click', 'keydown', 'keyup'].includes(entry.name) &&
      (entry.kind === 'first-input' || entry.interactionId > 0));
  return {
    kind: `${keyboard ? 'keyboard' : touch ? 'touch' : 'pointer'}-${warm ? 'warm' : 'cold'}`,
    duration: events.length ? Math.max(...events.map(event => event.duration)) : notRead(noEvent),
    event_count: events.length, events,
    presented_ms: (outcomeOrigin - before.origin) + (outcome.time - before.time), outcome,
    context: await measurementContext(page),
  };
}

async function interactionPair(page, route, base, keyboard, touch) {
  const url = new URL(route.entry_url, base).href;
  await page.cold();
  await page.call('Network.setExtraHTTPHeaders', { headers: { 'X-Bar-Code-Delay': '200' } });
  try { await navigate(page, url, route.ready); }
  finally { await page.call('Network.setExtraHTTPHeaders', { headers: {} }); }
  return [await readInteraction(page, route, keyboard, touch, false),
    await readInteraction(page, route, keyboard, touch, true)];
}

function activationControl(route) {
  const inp = route.interaction.find(step => step.measure === 'inp');
  const target = inp?.op === 'tap' ? inp.target : route.interaction.find(step => step.op === 'tap')?.target;
  const clicked = ['counter', 'product', 'form', 'live'].includes(route.name);
  const required = route.name === 'form' ? ['click', 'input', 'submit', 'submit action'] : clicked ? ['click'] : [];
  const outcomes = {
    marketing: "location.pathname === '/products' && !!" + selector('product-list'),
    docs: `location.hash === '#repeat' && ${selector('article-repeat')}?.getBoundingClientRect().bottom > 0 &&
      ${selector('article-repeat')}?.getBoundingClientRect().top < innerHeight`,
    notfound: "location.pathname === '/' && !!" + selector('marketing-page'),
    form: `!!${selector('form-error')}?.getClientRects().length`,
  };
  return { target, required, outcome: outcomes[route.name] ?? outcomeFor(route, 0) };
}

function activationObserver(target, pointFor, getContext, signal) {
  const reading = self.barActivation = { listeners: {}, paints: {}, tasks: [] };
  const remember = kind => { reading.listeners[kind] ??= performance.now(); };
  const notify = (kind, detail) => self.barAttachedSignal(JSON.stringify({ kind, ...detail }));
  const point = () => {
    const node = document.querySelector(`[data-testid="${target}"]`);
    if (!node?.checkVisibility() || node.disabled || node.closest('[inert]')) return null;
    const box = node.getBoundingClientRect(), v = visualViewport;
    if (box.left >= v.offsetLeft + v.width || box.right <= v.offsetLeft ||
        box.top >= v.offsetTop + v.height || box.bottom <= v.offsetTop) return null;
    return pointFor(box, v);
  };
  const listen = EventTarget.prototype.addEventListener;
  if (signal) listen.call(document, 'pointerdown', event => notify('press', {
    target: event.target.closest('[data-testid]')?.dataset.testid, trusted: event.isTrusted,
    epoch: performance.timeOrigin + event.timeStamp, time: event.timeStamp,
  }), true);
  for (let proto = HTMLElement.prototype; proto; proto = Object.getPrototypeOf(proto)) {
    const click = Object.getOwnPropertyDescriptor(proto, 'onclick');
    if (!click?.set) continue;
    Object.defineProperty(proto, 'onclick', {
      ...click, set(listener) {
        click.set.call(this, listener);
        if (listener && this.dataset?.testid === target) remember('click');
      },
    });
    break;
  }
  EventTarget.prototype.addEventListener = function (kind, listener, options) {
    listen.call(this, kind, listener, options);
    if (kind === 'click' && this.dataset?.testid === target) remember('click');
    if (kind === 'input' && this.dataset?.testid === 'reply-address') remember('input');
    if (kind === 'submit' && this instanceof Element && this.contains(document.querySelector('[data-testid="reply-address"]')))
      remember('submit');
  };
  const attribute = Element.prototype.setAttribute;
  Element.prototype.setAttribute = function (name, value) {
    attribute.call(this, name, value);
    if (name === 'data-submit' && this.dataset.testid === 'reply-address') remember('submit action');
  };
  new PerformanceObserver(list => {
    for (const event of list.getEntries()) {
      reading.paints[event.name] = event.startTime;
      if (signal && event.name === 'first-paint') notify('paint', {
        epoch: performance.timeOrigin + event.startTime, point: point(), context: getContext(),
      });
    }
  }).observe({ type: 'paint', buffered: true });
  if (PerformanceObserver.supportedEntryTypes.includes('longtask')) {
    new PerformanceObserver(list => {
      for (const event of list.getEntries()) reading.tasks.push({ start_ms: event.startTime, duration_ms: event.duration });
    }).observe({ type: 'longtask', buffered: true });
  } else reading.tasks = null;
}

async function withActivation(page, control, signal, read) {
  const { identifier } = await page.call('Page.addScriptToEvaluateOnNewDocument', {
    source: `(${activationObserver})(${JSON.stringify(control.target)}, ${inputPoint}, () => ${contextExpression}, ${signal})`,
  });
  try { return await read(); }
  finally { await page.call('Page.removeScriptToEvaluateOnNewDocument', { identifier }); }
}

function activationBoundary(reading, required) {
  const first_paint_ms = reading.paints['first-paint'];
  const first_contentful_ms = reading.paints['first-contentful-paint'];
  if (![first_paint_ms, first_contentful_ms].every(Number.isFinite)) throw Error('Missing first paint evidence');
  for (const kind of required) if (!Number.isFinite(reading.listeners[kind])) throw Error(`Missing ${kind} listener for activation`);
  const last_listener_ms = required.length ? Math.max(...required.map(kind => reading.listeners[kind])) : null;
  return { first_paint_ms, first_contentful_ms, last_listener_ms,
    listener_after_first_paint_ms: last_listener_ms === null ? null : last_listener_ms - first_paint_ms };
}

async function vitals(page, route, base, control) {
  await page.cold();
  return withActivation(page, control, false, async () => {
    await navigate(page, new URL(route.entry_url, base).href, route.ready);
    const activation = await page.evaluate(`({ ...barActivation,
      dom_ready_ms: performance.getEntriesByType('navigation')[0].domContentLoadedEventEnd })`);
    const boundary = activationBoundary(activation, control.required);
    const end = Math.max(activation.dom_ready_ms, boundary.first_paint_ms, boundary.last_listener_ms ?? 0);
    const startup = activation.tasks === null ? notRead('the page does not expose the Long Tasks API') : {
      start_ms: 0, activation_end_ms: end,
      tasks: activation.tasks.filter(task => task.start_ms <= end && task.duration_ms > 50),
    };
    if (route.name === 'live') await until(page, `!!${selector('live-item-4')}`, 10000);
    const sample = await page.evaluate('({ lcp: bar.lcp, cls: bar.cls, shifts: bar.shifts, errors: bar.errors })');
    if (!Number.isFinite(sample.lcp) || sample.lcp <= 0 || !Number.isFinite(sample.cls)) throw Error('Missing LCP or CLS observation');
    if (sample.errors.length) throw Error(sample.errors.join('\n'));
    return { ...sample, activation: { ...boundary, listeners: activation.listeners },
      startup, context: await measurementContext(page) };
  });
}

async function earlyPress(page, route, base, control, offset, touch) {
  await page.cold();
  return withActivation(page, control, true, async () => {
    const painted = Promise.withResolvers();
    let hit, timer;
    const listener = message => {
      if (message.sessionId !== page.sessionId || message.method !== 'Runtime.bindingCalled' ||
          message.params.name !== 'barAttachedSignal') return;
      const signal = JSON.parse(message.params.payload);
      if (signal.kind === 'paint') painted.resolve(signal);
      if (signal.kind === 'press') hit ??= signal;
    };
    const { listeners } = page.browser.cdp;
    listeners.push(listener);
    try {
      const url = new URL(route.entry_url, base).href;
      const response = await page.call('Page.navigate', { url });
      if (response.errorText) throw Error(response.errorText);
      timer = setTimeout(() => painted.resolve(null), 8000);
      const paint = await painted.promise;
      if (!paint) throw Error('Missing first paint signal');
      const context = { ...page.identity, ...paint.context, applied: page.settings };
      if (!paint.point) return { offset_ms: offset, status: 'unexposed', context };
      await Bun.sleep(Math.max(0, paint.epoch + offset - Date.now()));
      await press(page, paint.point, touch);
      let visible = false;
      try {
        await until(page, control.outcome, 1200);
        await frames(page);
        visible = await page.evaluate(control.outcome);
      } catch (error) {
        if (!error.message.startsWith('Deadline:')) throw error;
      }
      const status = !hit?.trusted ? 'unverified' : hit.target !== control.target ? 'unexposed' : visible ? 'presented' : 'lost';
      return { offset_ms: offset, dispatch_ms: hit ? hit.epoch - paint.epoch : null,
        target: hit?.target ?? null, status, context };
    } finally {
      clearTimeout(timer);
      listeners.splice(listeners.indexOf(listener), 1);
    }
  });
}

async function readRepeat(page, route, base, requests) {
  await page.cold();
  await page.enableCache();
  page.events.length = 0;
  const reading = await repeat(page, route, base, () => requests.filter(url => url === route.entry_url).length);
  reading.second.cache &&= reading.second.from_disk_cache;
  return { ...reading, context: await measurementContext(page) };
}

function skipped(row) {
  const result = new Set();
  function visit(value) {
    if (typeof value === 'string' && value.startsWith('not read:')) result.add(value);
    else if (value && typeof value === 'object') for (const child of Object.values(value)) visit(child);
  }
  visit(row);
  return [...result];
}

async function readRoute(page, route, base, requests, count, touch, failures, findings) {
  const control = activationControl(route);
  const row = { route: route.name, samples: [], repeats: [], interactions: [], early_presses: [] };
  async function measure(series, label, operation) {
    try { series.push(await operation()); }
    catch (error) { failures.push(`${route.name}/${label}: ${error.message}`); }
    finally { page.events.length = 0; }
  }
  for (let sample = 0; sample < count; sample++) {
    await measure(row.samples, `vitals/${sample + 1}`, () => vitals(page, route, base, control));
    await measure(row.repeats, `repeat/${sample + 1}`, () => readRepeat(page, route, base, requests));
    if (route.measures.includes('inp')) for (const keyboard of [false, true]) {
      const pair = [];
      await measure(pair, `${keyboard ? 'keyboard' : touch ? 'touch' : 'pointer'}/${sample + 1}`,
        () => interactionPair(page, route, base, keyboard, touch));
      row.interactions.push(...pair.flat());
    }
  }
  for (const offset of [0, 4, 8, 16, 32]) for (let n = 0; n < count; n++) {
    await measure(row.early_presses, `early/${offset}/${n + 1}`, () => earlyPress(page, route, base, control, offset, touch));
  }
  if (row.samples.length) {
    for (const metric of ['lcp', 'cls']) row[metric] = summarize(row.samples.map(sample => sample[metric]));
  }
  for (const kind of new Set(row.interactions.map(input => input.kind))) {
    const inputs = row.interactions.filter(input => input.kind === kind);
    const durations = inputs.map(input => input.duration).filter(Number.isFinite);
    row[kind] = { event_timing: durations.length ? summarize(durations) : notRead(noEvent),
      event_timing_count: durations.length, presented: summarize(inputs.map(input => input.presented_ms)) };
  }
  if (row.repeats.some(reading => !reading.second.cache)) findings.push(`${route.name}: repeat did not hit the disk cache without network wait`);
  for (const reading of row.repeats) {
    if (reading.back.exact_owned_reasons.length) findings.push(`${route.name}: Back refused: ${JSON.stringify(reading.back.exact_owned_reasons)}`);
    if (!reading.back.restored && !reading.back.cdp_reasons?.length) failures.push(`${route.name}: Back lacks restoration or a CDP refusal reason`);
  }
  const lost = row.early_presses.filter(press => press.status === 'lost').length;
  if (lost) findings.push(`${route.name}: ${lost}/${row.early_presses.length} trusted early presses lost`);
  if (row.early_presses.some(press => press.status === 'unverified')) failures.push(`${route.name}: early press lacks trusted input evidence`);
  return row;
}

const milliseconds = value => Number(value.toFixed(3));
const phoneModalities = ['touch-cold', 'touch-warm', 'keyboard-cold', 'keyboard-warm'];

function readingRange({ median, min, max }) {
  return [median, min, max].map(milliseconds);
}

function routeSummary(row, route, measures) {
  const { samples, repeats, interactions, early_presses } = row;
  const lcp = summarize(samples.map(sample => sample.lcp));
  const cls = summarize(samples.map(sample => sample.cls)).max;
  const clsLimit = Math.min(measures.cls.max, route.cls_max,
    route.client_structural_branch ? measures.cls.max : measures.cls.no_client_structural_branch_max);
  const disk = repeats.filter(visit => visit.second.cache && visit.second.from_disk_cache).length;
  const restored = repeats.filter(visit => visit.back.restored).length;
  const refusals = repeats.filter(visit => !visit.back.restored);
  const intentional404 = route.ratchet_document === '404.html' && refusals.length > 0 &&
    refusals.every(visit => visit.back.cdp_reasons?.some(({ reason }) => reason === 'HTTPStatusNotOK'));
  const hasExactRefusal = repeats.some(visit => visit.back.exact_owned_reasons.length);
  const tasks = samples.flatMap(sample => sample.startup.tasks ?? []).filter(task => task.duration_ms > 50);
  const startup = samples.every(sample => Array.isArray(sample.startup.tasks))
    ? [tasks.length, milliseconds(tasks.reduce((max, task) => Math.max(max, task.duration_ms), 0))]
    : 'not read';
  const listeners = samples.map(sample => sample.activation.listener_after_first_paint_ms).filter(Number.isFinite);
  const presses = ['presented', 'lost', 'unexposed']
    .map(status => early_presses.filter(press => press.status === status).length);

  let missingEventTiming = false;
  const modalities = route.measures.includes('inp') ? phoneModalities.map(kind => {
    const inputs = interactions.filter(input => input.kind === kind);
    if (inputs.length !== samples.length) throw Error(`Re-read ${route.name}: incomplete ${kind} inputs`);
    const durations = inputs.map(input => input.duration).filter(Number.isFinite);
    const presented = summarize(inputs.map(input => input.presented_ms));
    missingEventTiming ||= durations.length !== inputs.length;
    if (!durations.length) return ['not read', 'not read', milliseconds(presented.median), milliseconds(presented.max)];
    const event = summarize(durations);
    return [event.median, event.max, presented.median, presented.max].map(milliseconds);
  }) : [];

  const misses = [
    ['lcp', lcp.median > measures.lcp.max_ms],
    ['cls', cls > clsLimit],
    ['inp', interactions.some(input => input.duration > measures.inp.phone_max_ms)],
    ['repeat', disk !== repeats.length || (refusals.length > 0 && !intentional404) || hasExactRefusal],
  ].filter(([, missed]) => missed).map(([name]) => name);
  const verdict = misses.length ? 'fail: ' + misses.join(', ') : missingEventTiming ? 'not read: inp' : 'pass';

  return [route.name, readingRange(lcp), cls, `${disk}/${repeats.length}`,
    `${restored}/${repeats.length}${intentional404 ? ' (HTTPStatusNotOK)' : ''}`,
    startup, listeners.length ? readingRange(summarize(listeners)) : 'native link', presses, modalities, verdict];
}

function phoneSummary(receipt, bar) {
  const { readings, date, device, browser, build_digest, applied, not_read } = receipt;
  const samples = bar.measures.lcp.samples;
  if (receipt.profile !== 'phone' || receipt.publication !== 'release' ||
      receipt.route_count !== bar.route.length || readings.length !== bar.route.length ||
      receipt.samples_per_route !== samples) throw Error('Record a full phone receipt from a release publication');
  const rows = bar.route.map(route => {
    const row = readings.find(row => row.route === route.name);
    if (!row || row.samples.length !== samples || row.repeats.length !== samples) {
      throw Error(`Record a full phone receipt: re-read ${route.name}`);
    }
    return routeSummary(row, route, bar.measures);
  });

  const context = readings[0].samples[0].context;
  const { visual_width, visual_height, scale } = context.viewport;
  const network = applied['Network.emulateNetworkConditions'];
  const cache = applied['Network.setCacheDisabled'];
  const storage = applied['Storage.clearDataForOrigin'];
  const cpu = applied['Emulation.setCPUThrottlingRate'].rate;
  const override = applied['Emulation.setDeviceMetricsOverride'];
  const metrics = override === null ? '"none"' :
    `{ width = ${override.width}, height = ${override.height}, pixel_ratio = ${override.deviceScaleFactor}, mobile = ${override.mobile} }`;
  const quote = JSON.stringify;
  return [
    '[profiles.phone.reading]',
    `date = ${quote(date)}`,
    `device = ${quote(device.trim())}`,
    `browser = ${quote(browser)}`,
    `build_digest = ${quote(build_digest)}`,
    `hardware_threads = ${context.hardware_concurrency}`,
    `memory_gb = ${context.device_memory_gb ?? '"not read"'}`,
    `pixel_ratio = ${context.device_pixel_ratio}`,
    `visual_viewport_css_px = ${quote([milliseconds(visual_width), milliseconds(visual_height)])}`,
    `visual_viewport_scale = ${scale}`,
    `applied_cpu_slowdown = ${cpu}`,
    `applied_device_metrics_override = ${metrics}`,
    `applied_network = { rtt_ms = ${network.latency}, down_kbps = ${network.downloadThroughput * 8 / 1000}, up_kbps = ${network.uploadThroughput * 8 / 1000} }`,
    `applied_connection = ${quote(network.connectionType)}`,
    `applied_offline = ${network.offline}`,
    `applied_cache_disabled = { cold = ${cache.cold}, repeat = ${cache.repeat} }`,
    `applied_origin_storage_cleared = ${quote(storage.storageTypes)}`,
    'not_read = [',
    ...not_read.map(reason => '  ' + quote(reason) + ','),
    ']',
    '',
    '# Route, LCP [median,min,max], CLS max, disk hits, Back restores, tasks >50 ms [count,worst],',
    '# last listener minus first paint [median,min,max], early presses [presented,lost,unexposed],',
    '# input [touch cold, touch warm, keyboard cold, keyboard warm], verdict (404 is an expected Back refusal).',
    '# Each input is [Event Timing median,max, presented median,max]. Times are milliseconds.',
    'routes = [',
    ...rows.map(row => '  [' + row.map(value => Array.isArray(value?.[0])
      ? '[ ' + value.map(input => quote(input)).join(',') + ' ]' : quote(value)).join(', ') + '],'),
    ']',
  ];
}

export function recordPhone(path, receipt, record) {
  if (!record || !androidDevice(receipt.user_agent)) return false;
  if (typeof receipt.device !== 'string' || !receipt.device.trim()) throw Error('Pass --device with the name of the Android phone');
  if (receipt.failures.length) throw Error('Cannot record the phone receipt: ' + receipt.failures.join('; '));
  const source = readFileSync(path, 'utf8');
  const bar = Bun.TOML.parse(source);
  const addition = phoneSummary(receipt, bar);
  if (addition.length > 60 || addition.some(line => line.length > 200)) {
    throw Error('Phone summary exceeds 60 lines or 200 characters per line; shorten the summary before recording');
  }

  const lines = source.trimEnd().split('\n');
  const nextTable = start => lines.findIndex((line, i) => i > start && /^\[[^\]]+\]/.test(line));
  const profile = lines.indexOf('[profiles.phone]');
  const profileEnd = nextTable(profile);
  const status = lines.findIndex((line, i) => i > profile && (profileEnd < 0 || i < profileEnd) && line.startsWith('status = '));
  if (profile < 0 || status < 0) throw Error('bar.toml must declare a status in [profiles.phone]');
  lines[status] = `status = ${JSON.stringify('read on ' + receipt.device.trim())}`;

  const previous = lines.indexOf('[profiles.phone.reading]');
  const start = previous < 0 ? profileEnd : previous;
  const end = previous < 0 ? start : nextTable(previous);
  if (start < 0) lines.push('', ...addition);
  else lines.splice(start, (end < 0 ? lines.length : end) - start, ...addition, '');
  const result = lines.join('\n').trimEnd() + '\n';
  Bun.TOML.parse(result);
  if (result !== source) writeAtomically(path, result);
  return true;
}

export function recordFromMain(args) {
  if (args.length !== 2 || args[0] !== '--record-from' || !args[1] || args[1].startsWith('--')) {
    throw Error('Run --record-from <receipt> with the JSON receipt from a full phone run');
  }
  const receipt = JSON.parse(readFileSync(args[1], 'utf8'));
  const recorded = recordPhone(barPath, receipt, true);
  console.info(recorded ? `Recorded phone summary on ${receipt.device.trim()}`
    : 'not read: the receipt User-Agent does not say Android');
  return 0;
}

function writeAtomically(path, content) {
  const target = path instanceof URL ? fileURLToPath(path) : resolve(path);
  const temporary = mkdtempSync(resolve(dirname(target), '.bar-write-'));
  try {
    const file = resolve(temporary, 'reading');
    writeFileSync(file, content);
    renameSync(file, target);
  } finally { rmSync(temporary, { recursive: true, force: true }); }
}

function attachReceipt(config, table, files, runSource) {
  const digest = createHash('sha256');
  for (const [name, file] of [...files].sort(([a], [b]) => a.localeCompare(b))) digest.update(name).update('\0').update(file);
  const readings = [], failures = [], findings = [];
  return {
    date: new Date().toISOString(), publication: 'release', source: runSource,
    profile: config.profile, origin: config.origin.origin, build_digest: digest.digest('hex'),
    route_count: table.length, readings, failures, findings,
  };
}

export async function readAttached(config, site, { launched = false } = {}) {
  const bar = Bun.TOML.parse(readFileSync(barPath, 'utf8'));
  const routes = bar.route.filter(route => !config.route || route.name === config.route);
  if (!routes.length) throw Error(`Unknown bar route ${config.route}`);
  const profile = config.profile === 'phone' ? bar.profiles.phone : { cpu_slowdown: 1 };
  if (config.origin.protocol !== 'http:') throw Error('Use an HTTP --origin for the publication server');
  const port = Number(config.origin.port || 80);
  const { server, files, requests } = servePublication(site, port);
  const result = attachReceipt(config, routes, files, launched ? 'launched' : 'attached');
  async function read(page) {
    const touch = config.profile === 'phone';
    Object.assign(result, page.identity, { applied: page.settings, samples_per_route: bar.measures.lcp.samples,
      parse_and_evaluation: notRead(`parse and evaluation timing requires tracing, and ${noTrace}`),
      pointer_moves: notRead(touch ? 'pointer moves are skipped for the phone profile’s touch input'
        : `pointer-move presentation needs the station-list publication and compositor feedback, and ${noTrace}`) });
    await armEventTiming(page);
    await page.call('Runtime.addBinding', { name: 'barAttachedSignal' });
    for (const route of routes) {
      const row = await readRoute(page, route, config.origin, requests, bar.measures.lcp.samples,
        touch, result.failures, result.findings);
      result.readings.push(row);
      if (row.lcp?.median > bar.measures.lcp.max_ms) result.findings.push(`${route.name}: LCP exceeds ${bar.measures.lcp.max_ms} ms`);
      if (row.cls?.median > route.cls_max) result.findings.push(`${route.name}: CLS exceeds ${route.cls_max}`);
      for (const input of row.interactions) if (input.duration > bar.measures.inp.phone_max_ms) {
        result.findings.push(`${route.name}/${input.kind}: Event Timing exceeds ${bar.measures.inp.phone_max_ms} ms`);
      }
      console.info(JSON.stringify({
        route: route.name, lcp: row.lcp, cls: row.cls, repeat: row.repeats.filter(reading => reading.second.cache).length,
        back: row.repeats.filter(reading => reading.back.restored).length,
        interactions: row.interactions.length, early_presses: row.early_presses.length, skips: skipped(row),
      }));
    }
  }
  try {
    if (launched) {
      const page = await pageFor(profile);
      try {
        const { product, userAgent } = await page.browser.cdp.send('Browser.getVersion');
        Object.assign(page, coldControls(page, config.origin, networkSettings(profile)), {
          identity: { device: config.device, browser: product, user_agent: userAgent },
        });
        page.settings['Emulation.setDeviceMetricsOverride'] = profile.rtt_ms
          ? { width: 390, height: 844, deviceScaleFactor: 1, mobile: true }
          : { width: 1280, height: 900, deviceScaleFactor: 1, mobile: false };
        await read(page);
      } finally { await page.close(); }
    } else await pageFor(profile, { attached: config, read });
  } catch (error) {
    result.failures.push(error.message);
  } finally { server.stop(true); }
  result.not_read = skipped(result);
  for (const reason of result.not_read) console.info(reason);
  return result;
}

export async function attachedMain(args) {
  const config = attachedOptions(args);
  if (process.env.EXACT_BAR_DEVELOPMENT !== undefined && config.build) {
    throw Error('Remove EXACT_BAR_DEVELOPMENT to build the release phone publication');
  }
  const build = config.build ? await buildPublication() : null;
  try {
    const site = build?.site ?? config.site ?? resolve(import.meta.dir, '../../target/wbar-site');
    const result = await readAttached(config, site);
    result.record = config.record
      ? result.failures.length ? notRead('the attached reading has failures')
      : androidDevice(result.user_agent) ? 'Android reading' : notRead('the DevTools User-Agent does not say Android')
      : 'output only';
    writeAtomically(config.output, JSON.stringify(result, null, 2) + '\n');
    if (!result.failures.length) recordPhone(barPath, result, config.record);
    if (result.record.startsWith('not read:')) console.info(result.record);
    console.info(JSON.stringify({ output: config.output, failures: result.failures, findings: result.findings }));
    return result.failures.length ? 1 : 0;
  } finally { build?.close(); }
}
