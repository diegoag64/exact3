// Web Contract UI <-> exact3 World Bridge (LLP 1183.011 W1-W3).
// Connects `host/web-js` (`canvas surface=world()`, `exactSurface("world")`,
// `postMessage(cmd, "world")`) directly to `game/web/embed.mjs` (`mount`).

const MAX_PENDING_POSTS = 64;
const LOOK_NAMES = ['Art pass', 'Golden hour', 'Storybook', 'Classic'];
const RARITIES = ['Common', 'Uncommon', 'Rare', 'Epic', 'Mythical'];

/** Formats either a flat `Hud` record or Plant Life's `embed.mjs` publication
 *  map into the plain JSON object read by `apps/plant-life/app.contract`. */
export function formatHudRecord(raw) {
  if (!raw || typeof raw !== 'object') return {};
  if (typeof raw.coins === 'number' && Array.isArray(raw.shop)) return raw;

  const s = raw.status ?? {};
  const c = raw.catalogue ?? {};
  const p = raw.plot ?? {};
  const t = raw.timers ?? {};
  const clk = raw.clock ?? {};
  const bag = raw.backpack ?? {};
  const shown = raw.shown ?? {};
  const style = raw.style ?? {};
  const crops = Array.isArray(c.crops) ? c.crops : [];
  const orders = Array.isArray(c.orders) ? c.orders : [];
  const orderIdx = Number(s.orders ?? 0);
  const currentOrder = orders[orderIdx];
  const heldKind = s.held == null ? -1 : Number(s.held);
  const heldCrop = heldKind >= 0 ? crops[heldKind] : null;
  const hour = Math.floor((6 + (Number(clk.day ?? 0) * 24) / 1000) % 24);
  const lookIdx = Number(style.look ?? 0);
  const pageSize = 7;
  const bagFirst = Number(bag.first ?? 0);
  const bagTotal = Number(bag.total ?? s.bag ?? 0);

  return {
    coins: Number(s.coins ?? 0),
    earned: Number(s.earned ?? 0),
    bag: bagTotal,
    bagValue: Number(s.bag_value ?? 0),
    harvested: Number(s.harvested ?? 0),
    water: Number(s.water ?? 0),
    waterMax: Number(s.water_max ?? 3),
    food: Number(s.food ?? 0),
    foodMax: Number(s.food_max ?? 3),
    size: Number(s.size ?? 3),
    expandCost: s.expand_cost == null ? 0 : Number(s.expand_cost),
    canExpand: s.expand_cost != null && Number(s.coins ?? 0) >= Number(s.expand_cost),
    orders: orderIdx,
    ordersTotal: orders.length,
    carried: Number(s.carried ?? 0),
    plants: Number(s.census?.plants ?? 0),
    fruit: Number(s.census?.fruit ?? 0),
    ripe: Number(s.census?.ripe ?? 0),
    mutated: Number(s.census?.mutated ?? 0),
    skyUntilS: Math.max(0, Math.round(Number(t.sky_until_s ?? 0))),
    restockS: Math.max(0, Math.round(Number(t.restock_s ?? 0))),
    heldKind,
    heldCount: heldKind >= 0 && Array.isArray(s.seeds) ? Number(s.seeds[heldKind] ?? 0) : 0,
    look: lookIdx,
    closeup: Boolean(style.closeup),
    overview: Boolean(shown.overview),
    smooth: Boolean(shown.smooth),
    orderKind: currentOrder ? Number(currentOrder.kind ?? -1) : -1,
    orderCount: currentOrder ? Number(currentOrder.count ?? 0) : 0,
    orderBonus: currentOrder ? Number(currentOrder.bonus ?? 0) : 0,
    orderReady: Boolean(currentOrder && Number(s.carried ?? 0) >= Number(currentOrder.count ?? 0)),
    ordersDone: orders.length > 0 && orderIdx >= orders.length,
    canAct: p.prompt?.name === 'Plant' || p.prompt?.name === 'Harvest',
    waterReady: Boolean(p.water_ready),
    refillReady: Boolean(p.refill_ready),
    feedReady: Boolean(p.feed_ready),
    bagPage: Math.floor(bagFirst / pageSize) + 1,
    bagPages: Math.max(1, Math.ceil(bagTotal / pageSize)),
    bagPrevFirst: Math.max(0, bagFirst - pageSize),
    bagNextFirst: Math.min(Math.max(0, bagTotal - 1), bagFirst + pageSize),
    timeLabel: `${String(hour).padStart(2, '0')}:00`,
    sky: t.sky?.name ?? 'Clear',
    heldName: heldCrop?.name ?? 'None',
    lookName: LOOK_NAMES[lookIdx] ?? 'Art pass',
    orderName: currentOrder ? (crops[currentOrder.kind]?.name ?? '') : '',
    prompt: typeof raw.prompt === 'string' ? raw.prompt : (p.prompt?.name ?? ''),
    hint: typeof raw.hint === 'string' ? raw.hint : (p.hint?.name ?? ''),
    note: typeof raw.note === 'string' ? raw.note : '',
    shop: Array.isArray(raw.shop)
      ? raw.shop.slice(0, 20).map((r) => {
          const meta = crops[r.kind] ?? {};
          return {
            kind: Number(r.kind),
            name: r.name ?? meta.name ?? `Crop ${r.kind}`,
            rarity: r.rarity ?? RARITIES[Number(meta.rarity ?? 0)] ?? 'Common',
            price: Number(r.price ?? meta.price ?? 0),
            growS: Number(r.growS ?? meta.grow_s ?? 0),
            stock: Number(r.stock ?? 0),
            owned: Number(r.owned ?? 0),
            affordable: Boolean(r.affordable),
            held: Boolean(r.held),
          };
        })
      : [],
    bagRows: Array.isArray(bag.rows)
      ? bag.rows.slice(0, 20).map((r) => ({
          serial: Number(r.serial ?? r.fruit ?? 0),
          name: r.name ?? crops[r.kind]?.name ?? 'Fruit',
          muts: typeof r.muts === 'string' ? r.muts : '',
          grams: Number(r.grams ?? 0),
          value: Number(r.value ?? 0),
          fed: Boolean(r.fed),
        }))
      : [],
    marketRows: orders.slice(0, 10).map((o, idx) => ({
      index: idx + 1,
      kind: Number(o.kind),
      name: crops[o.kind]?.name ?? `Crop ${o.kind}`,
      count: Number(o.count),
      bonus: Number(o.bonus),
      done: idx < orderIdx,
      current: idx === orderIdx,
    })),
  };
}

/** Attaches a `game/web/embed.mjs` world mount function to `host/web-js`'s
 *  `exact.gpu` + `exact.surfaceRecord` boundary. */
export function attachWorldBridge({
  mount,
  name = 'world',
  exact = (globalThis.exact ??= {}),
  options = {},
  format = formatHudRecord,
} = {}) {
  if (typeof mount !== 'function') {
    throw new TypeError('attachWorldBridge requires a mount(canvas, options) function');
  }

  let mountedId = null;
  let handle = null;
  let ready = false;
  let readyPromise = Promise.resolve();
  const queuedPosts = [];

  const flushPosts = () => {
    if (!handle || !ready) return;
    while (queuedPosts.length > 0) {
      handle.post(queuedPosts.shift());
    }
  };

  const enqueuePost = (text) => {
    if (handle && ready) {
      handle.post(text);
      return;
    }
    if (queuedPosts.length < MAX_PENDING_POSTS) {
      queuedPosts.push(text);
    }
  };

  const mountSurface = (id, surfaceName, _values) => {
    if (surfaceName !== name) return;
    if (mountedId === id && handle) return;
    if (handle) {
      handle.close();
      handle = null;
      ready = false;
    }
    mountedId = id;
    const canvas =
      options.canvas ??
      exact.views?.get(id) ??
      globalThis.document?.querySelector?.('[data-testid="world-canvas"]') ??
      null;

    handle = mount(canvas, {
      ...options,
      onRecord(record, seq) {
        const projected = format(record);
        exact.surfaceRecord?.(name, JSON.stringify(projected));
        options.onRecord?.(record, seq);
      },
      onError(err) {
        options.onError?.(err);
      },
      onRefused(reason) {
        options.onRefused?.(reason);
      },
    });

    readyPromise = Promise.resolve(handle.ready).then((ok) => {
      if (ok && mountedId === id) {
        ready = true;
        flushPosts();
      }
      return ok;
    });
  };

  const destroySurface = (id) => {
    if (mountedId !== id) return;
    mountedId = null;
    ready = false;
    queuedPosts.length = 0;
    const old = handle;
    handle = null;
    old?.close();
    exact.surfaceRecord?.(name, null);
  };

  exact.gpu = {
    surface: mountSurface,
    post(surfaceName, text, _at) {
      if (surfaceName !== name) return;
      enqueuePost(text);
    },
    destroy: destroySurface,
    settled: () => readyPromise.then(() => []),
  };

  // Drain any pending surfaces or posts queued before the bridge attached.
  if (Array.isArray(exact.pendingPosts)) {
    const rest = [];
    for (const item of exact.pendingPosts) {
      if (item.name === name) enqueuePost(item.text);
      else rest.push(item);
    }
    exact.pendingPosts = rest;
  }
  if (Array.isArray(exact.pendingSurfaces)) {
    for (const item of exact.pendingSurfaces) {
      if (item.name === name) mountSurface(item.id, item.name, item.values);
    }
  }

  return {
    get handle() {
      return handle;
    },
    get ready() {
      return readyPromise;
    },
    close() {
      if (mountedId != null) destroySurface(mountedId);
    },
  };
}
