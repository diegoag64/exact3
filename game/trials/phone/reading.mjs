import '../../web/bun-pin.mjs';

export const slotDuration = game => game === 'watchfire' ? 200 : 1000;

export async function readPage(gameName, timerResolution, database, leaveTab, slotMs) {
  const key = location.hash.slice(1);
  window.name = key;
  const post = (path,body) => fetch(path,{method:'POST',keepalive:!body,
    headers:{'x-reading-key':key,'Content-Type':'application/json'},body});
  let hidden = document.hidden, status;
  const hiddenReason = 'page hidden; repeat with the game in front';
  const visible = () => { if (hidden || document.hidden) throw Error(hiddenReason); };
  const visibility = () => {
    if (!document.hidden) return;
    hidden = true;
    if (status) status.textContent = hiddenReason;
    void post('/void').catch(()=>{});
  };
  document.addEventListener('visibilitychange',visibility);
  if (hidden) visibility();
  const NativeWorker = window.Worker;
  let worker;
  window.Worker = class extends NativeWorker {
    constructor(url, options) {
      super(url, options);
      if (new URL(url, location.href).pathname === '/worker.mjs') {
        worker = this;
        window.Worker = NativeWorker;
      }
    }
  };
  // This origin is reserved for the instrument. A garden may keep a save during
  // play, but its request to make the origin persistent must never reach the phone.
  if (gameName === 'plant-life' && navigator.storage?.persist) navigator.storage.persist = async () => false;
  if (database) {
    const open = indexedDB.open.bind(indexedDB);
    indexedDB.open = (name, ...args) => open(name === 'exact-game-small-store' ? database : name, ...args);
  }
  if (document.readyState === 'loading') await new Promise(resolve => document.addEventListener('DOMContentLoaded', resolve, {once:true}));
  status = document.createElement('output');
  status.id = 'phone-result';
  document.body.append(status);
  try {
    visible();
    const next = () => new Promise(requestAnimationFrame);
    const trees = Number(new URL(location.href).searchParams.get('trees') ?? 10000);
    if (gameName === 'greybox' && !window.game) document.querySelector('#play').onclick();
    if (gameName === 'watchfire') {
      if (![10000, 64000].includes(trees)) throw Error('select 10000 or 64000 trees');
      document.querySelector('#trees').value = String(trees);
      document.querySelector('#title').requestSubmit();
    }
    const session = await window.game;
    if (!session || !worker) throw Error('open the delivery page on a secure origin with WebGPU');
    await session.clock('live');
    const channel = new MessageChannel(), port = channel.port1;
    worker.postMessage({phonePort:true}, [channel.port2]);
    const collect = command => new Promise((resolve, reject) => {
      port.onmessage = ({data}) => data?.error ? reject(Error(data.error)) : resolve(data);
      port.postMessage(command);
    });
    // Drift's delivery exposes its input records only through the page worker.
    // The device-backed pages use that same boundary for the axes bound to keys.
    let id = Number.MAX_SAFE_INTEGER;
    const record = (type, fields) => new Promise((resolve, reject) => {
      const mine = id--;
      const reply = ({data}) => {
        if (data.id !== mine) return;
        worker.removeEventListener('message', reply);
        data.error ? reject(Error(data.error)) : resolve();
      };
      worker.addEventListener('message', reply);
      worker.postMessage({type, id:mine, ...fields});
    });
    const act = (name, down) => {
      if (gameName === 'greybox' || gameName === 'watchfire') return record('device', {event:{name:'Key', 0:name, 1:down}});
      if (session.press) return down ? session.press(name) : session.release(name);
      return record('input', {kind:{name:down ? 'Pressed' : 'Released', 0:name}});
    };
    const routes = {
      drift:[['right'], ['right','gust'], ['left'], ['left','gust']],
      greybox:[['KeyW'], ['KeyW','KeyL'], ['KeyD'], ['KeyW','KeyJ']],
      'plant-life':[['act'], ['water'], [], ['act'], ['west'], ['refill'], ['east'], ['act']],
      watchfire:[['KeyD'], ['KeyW'], ['KeyA'], ['KeyS']],
    };
    const held = new Set();
    const change = async names => {
      for (const name of held) if (!names.includes(name)) { await act(name,false); held.delete(name); }
      for (const name of names) if (!held.has(name)) { await act(name,true); held.add(name); }
    };
    let carriedLogs = 0;
    const logs = gameName === 'watchfire' && document.querySelector('#logs');
    const countLogs = () => { carriedLogs = Math.max(carriedLogs, parseInt(logs.textContent, 10) || 0); };
    const observer = logs && new MutationObserver(countLogs);
    if (observer) observer.observe(logs, {subtree:true, childList:true, characterData:true});
    const pageResolutionMs = timerResolution(), intervals = [];
    await collect('start');
    const routeSlots = Array(60000 / slotMs).fill('missed');
    const start = await next();
    let last = start, phase = -1, pending = Promise.resolve(), failure;
    while (last - start < 60000) {
      visible();
      if (failure) throw failure;
      const slot = Math.floor((last - start) / slotMs);
      if (slot !== phase) {
        phase = slot;
        const route = routes[gameName];
        const step = gameName === 'watchfire'
          ? [...route[Math.floor(slot / 30) % route.length], ...(slot % 2 ? ['KeyE'] : [])]
          : route[slot % route.length];
        const until = start + (slot + 1) * slotMs;
        pending = pending.then(async () => {
          if (performance.now() >= until) return;
          await change(step);
          if (performance.now() < until) routeSlots[slot] = 'run';
        }).catch(error => { failure = error; });
      }
      const now = await next();
      intervals.push(now - last);
      last = now;
    }
    visible();
    const data = await collect('stop');
    port.close();
    await pending;
    if (failure) throw failure;
    await change([]);
    await session.suspend(true);
    if (observer) { countLogs(); observer.disconnect(); }
    const canvas = document.querySelector('canvas'), box = canvas.getBoundingClientRect();
    for (const rows of [data.ticks, data.frames]) {
      // The driver's clock bounds the same sampling window on both threads.
      const offset = data.workerTimeOrigin - performance.timeOrigin;
      for (const row of rows) row.at += offset;
      while (rows.length && rows[0].at < start) rows.shift();
      while (rows.length && rows.at(-1).at > last) rows.pop();
    }
    if (session.forget) await session.forget();
    await session.close();
    if (database) await new Promise((resolve, reject) => {
      const drop = indexedDB.deleteDatabase(database);
      drop.onsuccess = resolve;
      drop.onerror = () => reject(drop.error);
      drop.onblocked = () => reject(Error('garden database still open'));
    });
    const offset = data.workerTimeOrigin-performance.timeOrigin;
    const startup = data.startup;
    for (const key of ['workerStart','firstSubmit','firstTick']) if (startup[key] != null) startup[key] += offset;
    for (const key of ['adapter','device','moduleFetch']) if (startup[key]) {
      startup[key].start += offset;
      startup[key].end += offset;
    }
    startup.documentResponseEnd = performance.getEntriesByType('navigation')[0]?.responseEnd;
    startup.hostStamp = session.firstFrame;
    const reading = {...data, game:gameName, trees:gameName === 'watchfire' ? trees : null, firstFrameMs:session.firstFrame,
      carriedLogs:logs ? carriedLogs : null, userAgent:navigator.userAgent, isolated:crossOriginIsolated, pageResolutionMs, startMs:start, elapsedMs:last-start,
      intervalSource:"driver's clock", intervals, routeSlots, canvas:{css:[box.width,box.height], pixels:[canvas.width,canvas.height], ratio:devicePixelRatio}};
    visible();
    const reply = await post('/reading',JSON.stringify(reading));
    if (!reply.ok) throw Error(await reply.text());
    document.body.replaceChildren(status);
    status.textContent = 'reading posted';
    await next();
    await next();
    visible();
    const shown = await post('/shown');
    if (!shown.ok) throw Error('reading receipt refused; repeat the sitting');
    if (leaveTab) location.replace('/finish'+location.hash);
  } catch (error) { status.textContent = String(error); }
  document.removeEventListener('visibilitychange',visibility);
  status.dataset.done = 'true';
}
