// @ref LLP 1080.002 — `tree --ax`: the accessibility tree the platform
// exposes, joined to Exact's views, with the four fixed findings over it.
// The web's is read here, over the carrier's CDP pipe (D4); a native host
// answers `{"op":"tree","ax":true}` itself (D2, D3). Either way the driver
// adds the intent of the views it joined and the findings (D7, D8).
// Observations only: Chrome's names and roles are kept as Chrome gives them.

const ROLES_INTERACTIVE = new Set(['button', 'link', 'textbox', 'searchbox', 'checkbox', 'radio', 'switch', 'slider', 'tab', 'menuitem', 'combobox', 'option']);

const FIELD = 200, BYTES = 256 * 1024, DEPTH = 64, EXCLUDED = 8;

/** A request's `limit`, validated (D7): an integer 1–2000, 500 when absent. */
export function axLimit(limit) {
  if (limit == null) return 500;
  if (!Number.isInteger(limit) || limit < 1 || limit > 2000) throw new Error('tree --ax: limit is an integer from 1 to 2000');
  return limit;
}

/** Cut a string field at 200 characters, counting the cut. */
function cut(value, truncated) {
  if (value == null) return undefined;
  const s = String(value);
  if (s.length <= FIELD) return s;
  truncated.fields++;
  return s.slice(0, FIELD - 1) + '…';
}

/** The views' own intent, from the plain `tree` the host already answers:
 * ids to `{inert, ariaHidden, handlers}` and each view's parent. */
export function axIntent(tree) {
  const parent = new Map(), facts = new Map();
  for (const n of tree.nodes ?? []) {
    if (n.parent != null) parent.set(n.id, n.parent);
    for (const c of n.children ?? []) parent.set(c, n.id);
    const p = n.props ?? {}, f = {};
    if (p.inert === true || p.inert === 'true') f.inert = true;
    if (p.accessibilityElementsHidden === true || p.accessibilityElementsHidden === 'true') f.ariaHidden = true;
    if (p.accessibilityModal === true || p.accessibilityModal === 'true') f.modal = true;
    if (p.semanticTag === 'dialog') f.dialog = true;
    if (n.handlers?.length) f.handlers = n.handlers;
    if (p.testId != null) f.testId = p.testId;
    facts.set(n.id, f);
  }
  return { parent, facts };
}

/** Chrome's computed tree, the oracle (D2, D4): one stamp, the plain tree
 * (the views' intent), the AX tree, one DOM snapshot, the stamp again — all
 * inside one document nonce, retried twice when the document moved. */
export async function webAx(carrier, opts = {}, readPlain = async () => null) {
  if (carrier.browser !== 'chrome' || !carrier.call) return { reply: { ax: { unavailable: true, reason: `the Accessibility domain is CDP's; the ${carrier.browser} carrier has none` } }, plain: null };
  const limit = axLimit(opts.limit);
  if (!carrier.axEnabled) { await carrier.call('Accessibility.enable'); carrier.axEnabled = (await carrier.evaluate("navigator.userAgent.match(/Chrome\\/[\\d.]+/)?.[0] ?? 'Chrome'")).replace('/', ' '); }
  let last;
  for (let attempt = 0; attempt < 3; attempt++) {
    const before = await carrier.ask({ op: 'axStamp' });
    if (before.error) return { reply: before, plain: null };
    const plain = await readPlain();
    const { nodes } = await carrier.call('Accessibility.getFullAXTree');
    const snapshot = await carrier.call('DOMSnapshot.captureSnapshot', { computedStyles: [], includeDOMRects: true });
    const after = await carrier.ask({ op: 'axStamp' });
    last = { reply: collectWeb(nodes, snapshot, limit), before, plain };
    // Every part the page stamped, as exposed or not: whether an element of the tree joined it.
    if (before.parts?.length) {
      const joined = new Set(last.reply.ax.elements.map(e => e.part).filter(Boolean));
      last.reply.ax.coverage.parts = before.parts.map(p => ({ node: p.node, id: p.id, ax: joined.has(`${p.node}/${p.id}`) ? 'exposed' : 'not exposed' }));
    }
    const same = ['epoch', 'incarnation', 'nonce'].every(k => before[k] === after[k]) && (!plain || (plain.epoch === before.epoch && plain.incarnation === before.incarnation));
    if (same) break;
    last.spanned = true;
  }
  const { reply, before, spanned, plain } = last;
  reply.ax.platform = carrier.axEnabled;
  return { reply: { epoch: before.epoch, incarnation: before.incarnation, clock: before.clock, ...(spanned ? { spanned: true } : {}), ...reply }, plain };
}

function collectWeb(nodes, snapshot, limit) {
  const truncated = { fields: 0 };
  const doc = snapshot.documents[0], str = i => (i < 0 ? null : snapshot.strings[i]);
  const dom = new Map(); // backendNodeId → {index}
  doc.nodes.backendNodeId.forEach((b, i) => dom.set(b, i));
  const attrs = i => { const a = doc.nodes.attributes[i] ?? [], o = {}; for (let k = 0; k < a.length; k += 2) o[str(a[k])] = str(a[k + 1]); return o; };
  const parentOf = i => doc.nodes.parentIndex[i];
  const isElement = i => doc.nodes.nodeType[i] === 1;
  const stamp = i => { const v = isElement(i) ? attrs(i)['data-agent-view'] : null; return v == null ? null : Number(v); };
  const bounds = new Map();
  doc.layout.nodeIndex.forEach((n, k) => { if (!bounds.has(n)) bounds.set(n, doc.layout.bounds[k]); });
  const sx = doc.scrollOffsetX ?? 0, sy = doc.scrollOffsetY ?? 0;
  const byId = new Map(nodes.map(n => [n.nodeId, n]));
  const root = nodes.find(n => n.parentId == null) ?? nodes[0];
  const elements = [];
  let visited = 0, more = 0, cutoff = 0, modal = { present: false };
  const prop = (n, name) => n.properties?.find(p => p.name === name)?.value?.value;
  // Depth-first through childIds; an ignored node's children take its place.
  const walk = (n, parent, depth) => {
    visited++;
    const role = n.role?.value;
    const kept = !n.ignored && role !== 'InlineTextBox' && role !== 'RootWebArea';
    let me = parent;
    if (kept) {
      if (elements.length >= limit) { more++; return; }
      const i = elements.length, d = n.backendDOMNodeId != null ? dom.get(n.backendDOMNodeId) : undefined;
      let id = null, via = 'none';
      // A node the snapshot does not carry (a user-agent shadow tree's, an input's inner editor) stands under its AX parent's view.
      if (d === undefined && parent != null && elements[parent].id != null) { id = elements[parent].id; via = 'ancestor'; }
      if (d !== undefined) {
        const own = stamp(d);
        if (own != null) { id = own; via = 'self'; } else {
          const p = parentOf(d);
          if (!isElement(d) && p >= 0 && stamp(p) != null) { id = stamp(p); via = 'owner'; } else {
            for (let a = p; a >= 0; a = parentOf(a)) if (stamp(a) != null) { id = stamp(a); via = 'ancestor'; break; }
          }
        }
      }
      const states = {};
      for (const name of ['disabled', 'selected', 'expanded', 'focused', 'busy', 'modal', 'required']) { const v = prop(n, name); if (v != null) states[name] = v === true || v === 'true'; }
      // ARIA's word-valued states, kept as their words; `false` is their absence.
      for (const [name, as] of [['invalid', 'invalid'], ['hasPopup', 'haspopup']]) { const v = prop(n, name); if (v != null && v !== 'false' && v !== false) states[as] = String(v); }
      const checked = prop(n, 'checked'); if (checked != null) states.checked = checked === 'mixed' ? 'mixed' : checked === true || checked === 'true';
      // An aria-pressed toggle's state (Chrome's `pressed`), as `checked` is kept.
      const pressed = prop(n, 'pressed'); if (pressed != null) states.pressed = pressed === 'mixed' ? 'mixed' : pressed === true || pressed === 'true';
      const level = prop(n, 'level'); if (level != null) states.level = Number(level);
      // The option a focused field names as active (LLP 1166.001 D2), as the view Chrome resolved it to.
      const active = n.properties?.find(p => p.name === 'activedescendant')?.value?.relatedNodes?.[0]?.backendDOMNodeId;
      if (active != null && dom.has(active)) { const view = stamp(dom.get(active)); if (view != null) states.activedescendant = view; }
      const el = d !== undefined && isElement(d) ? attrs(d) : {};
      const tag = d !== undefined ? str(doc.nodes.nodeName[d]) : null;
      if (tag === 'INPUT' && el.type === 'password') states.protected = true;
      const e = { i, parent: parent ?? null, id, via, role: cut(role, truncated) ?? 'unknown', name: cut(n.name?.value ?? '', truncated) };
      // A hatch's part, by ownership: the element is the part's bound one or inside it, below its node (LLP 1075.003.000.001 §3.5).
      let part = d === undefined && parent != null ? elements[parent].part : undefined;
      for (let a = d ?? -1; a >= 0 && part === undefined; a = parentOf(a)) {
        if (!isElement(a)) continue;
        const at = attrs(a);
        if (at['data-agent-part'] != null) part = at['data-agent-part']; else if (at['data-agent-view'] != null) break;
      }
      if (part !== undefined) e.part = part;
      const from = n.name?.sources?.find(s => s.value != null && !s.superseded)?.type;
      if (from) e.nameFrom = from;
      const value = n.value?.value;
      if (value != null && value !== '' && !states.protected) e.value = cut(value, truncated);
      if (n.description?.value) e.description = cut(n.description.value, truncated);
      e.states = states;
      e.interactive = ROLES_INTERACTIVE.has(role);
      const b = d !== undefined ? bounds.get(d) : undefined;
      if (b) e.frame = { x: round(b[0] - sx), y: round(b[1] - sy), w: round(b[2]), h: round(b[3]), source: 'layout' };
      e.native = { role, ...(tag ? { class: tag.toLowerCase() } : {}) };
      if (states.modal) modal = { present: true, element: i, id, by: 'dialog:modal' };
      elements.push(e);
      me = i;
    }
    if (depth >= DEPTH * 4) { if (n.childIds?.length) cutoff++; return; }
    for (const c of n.childIds ?? []) { const child = byId.get(c); if (child) walk(child, me, depth + 1); }
  };
  if (root) walk(root, null, 0);
  // Guest frames are named, each URL cut and at most EXCLUDED of them; the rest are counted.
  const frames = snapshot.documents.slice(1);
  const excluded = frames.slice(0, EXCLUDED).map(d => ({ frame: cut(str(d.documentURL), truncated), reason: 'frame-scoped AX tree; the carrier attaches one page target' }));
  const ax = { source: 'chrome-cdp', platform: '', order: 'tree',
    coverage: { roots: ['document'], complete: more === 0 && cutoff === 0 && frames.length === 0, visited, ...(excluded.length ? { excluded } : {}),
      ...(frames.length > EXCLUDED ? { excludedMore: frames.length - EXCLUDED } : {}) },
    modal, elements };
  // A depth cutoff leaves descendants unread and uncounted: the remainder is unknown.
  if (more || cutoff || truncated.fields) ax.truncated = { elements: cutoff ? 'unknown' : more, fields: truncated.fields };
  return { ax };
}

const round = x => Math.round(x * 100) / 100;

/** The joined views' intent and the findings (D7, D8), added to any host's
 * reply. Findings are computed over everything collected (so a target inside
 * a modal is judged against the whole modal); a target then keeps its
 * subtree's elements and the chain above; the reply then fits its bytes. */
export function axFinish(reply, tree, target) {
  const ax = reply.ax;
  if (!ax || ax.unavailable) return reply;
  const { parent, facts } = axIntent(tree);
  // The whole logical chain, however deep (a cycle, which a tree cannot have, ends it).
  const ancestorsOf = id => { const out = [], seen = new Set([id]); for (let p = parent.get(id); p != null && !seen.has(p); p = parent.get(p)) { seen.add(p); out.push(p); } return out; };
  for (const e of ax.elements) if (e.id != null && e.testId == null && facts.get(e.id)?.testId != null) e.testId = facts.get(e.id).testId;
  const intentFor = elements => {
    const intent = {};
    for (const e of elements) {
      if (e.id == null) continue;
      for (const id of [e.id, ...ancestorsOf(e.id)]) if (!(id in intent)) { const f = facts.get(id); if (f) intent[id] = { ...f, ...(parent.has(id) ? { parent: parent.get(id) } : {}) }; }
    }
    return intent;
  };
  ax.intent = intentFor(ax.elements);
  const all = axFindings(reply);
  if (target != null) {
    // `target` is the id the host resolved (its own selection: the active
    // route's view first); the subtree is every descendant, however deep.
    const hit = tree.nodes.find(n => n.id === target);
    if (!hit) throw new Error(`tree --ax: no view matches ${target}`);
    const kids = new Map(tree.nodes.map(n => [n.id, n.children ?? []]));
    for (const [id, p] of parent) if (!kids.get(p)?.includes(id)) kids.set(p, [...(kids.get(p) ?? []), id]);
    const inside = new Set([hit.id]);
    for (const queue = [hit.id]; queue.length;) for (const c of kids.get(queue.pop()) ?? []) if (!inside.has(c)) { inside.add(c); queue.push(c); }
    const every = ax.elements, keep = every.filter(e => e.id != null && inside.has(e.id));
    const chain = [];
    for (let p = keep[0]?.parent; p != null; p = every[p].parent) chain.unshift({ id: every[p].id, role: every[p].role, name: every[p].name });
    ax.elements = keep;
    ax.ancestors = chain;
    ax.target = hit.id;
  }
  // Rebuilt from the elements kept, so intent and findings never outrun them.
  const settle = () => {
    const kept = new Set(ax.elements.map(e => e.i));
    ax.intent = intentFor(ax.elements);
    ax.findings = all.filter(f => kept.has(f.i));
  };
  settle();
  // The serialized UTF-8 budget (D7), measured with every field the reply
  // will carry, truncation included: elements go from the end; then the
  // metadata (excluded frames, the ancestor chain) gives way, counted.
  const size = () => Buffer.byteLength(JSON.stringify(reply));
  const base = typeof ax.truncated?.elements === 'number' ? ax.truncated.elements : ax.truncated?.elements;
  let dropped = 0;
  const mark = () => {
    ax.truncated = { ...(ax.truncated ?? { fields: 0 }), elements: typeof base === 'string' ? base : (base ?? 0) + dropped };
    ax.coverage.complete = false;
  };
  while (ax.elements.length && size() > BYTES) {
    const n = Math.max(1, Math.min(ax.elements.length, Math.ceil((size() - BYTES) / 200)));
    ax.elements = ax.elements.slice(0, ax.elements.length - n);
    dropped += n;
    settle();
    mark();
  }
  for (const key of ['excluded', 'ancestors']) {
    if (size() <= BYTES) break;
    const holder = key === 'excluded' ? ax.coverage : ax;
    if (!holder[key]?.length) continue;
    ax.truncated = { ...(ax.truncated ?? { elements: 0, fields: 0 }), [key]: holder[key].length };
    holder[key] = [];
    ax.coverage.complete = false;
  }
  if (size() > BYTES) throw new Error(`tree --ax: the reply cannot be bounded to ${BYTES} bytes`);
  return reply;
}

/** The four fixed findings over one reply (D8); `parity` comes from axParity. */
export function axFindings(reply) {
  const ax = reply.ax, out = [];
  if (!ax?.elements) return out;
  const intent = ax.intent ?? {};
  const hiddenBy = e => {
    if (e.id == null) return null;
    for (let id = e.id, seen = new Set(); id != null && !seen.has(id);) {
      seen.add(id);
      const f = intent[id];
      if (f?.inert || f?.ariaHidden) return { id, why: f.inert ? 'inert' : 'aria-hidden' };
      id = intent[id]?.parent ?? null;
    }
    return null;
  };
  const byIndex = new Map(ax.elements.map(e => [e.i, e])), flagged = new Map();
  const inside = (e, root) => { for (let p = e; p; p = byIndex.get(p.parent)) if (p.i === root) return true; return false; };
  for (const e of ax.elements) {
    if (e.excluded?.length) continue;
    // Platform chrome (`via: none`) is named by the platform's own rules (a scroller part by its subrole); only Exact's views are held to a name.
    if (e.via !== 'none' && (e.interactive || ROLES_INTERACTIVE.has(e.role)) && !(e.name ?? '').trim()) out.push({ kind: 'unnamed', i: e.i, id: e.id, testId: e.testId, detail: e.role });
    // One finding per exposed subtree: an element whose parent was flagged under the same view is that finding's.
    const h = hiddenBy(e);
    if (h) flagged.set(e.i, h.id);
    if (h && flagged.get(e.parent) !== h.id) out.push({ kind: 'exposed-hidden', i: e.i, id: e.id, testId: e.testId, detail: `${e.role} "${e.name}" under #${h.id} (${h.why})`, under: h.id });
    // UIKit applies its own rule. Elsewhere, the modal's ancestor chain is structural; siblings can leak.
    const leaks = ax.source === 'uikit' ? e.outsideModal === true : ax.modal?.present && ax.modal.element != null && e.via !== 'none'
      && !inside(e, ax.modal.element) && !inside(byIndex.get(ax.modal.element), e.i)
      && !(ax.source === 'appkit' && ax.modal.presented?.some(i => inside(e, i)));
    if (leaks) out.push({ kind: 'outside-modal', i: e.i, id: e.id, testId: e.testId, detail: `${e.role} "${e.name}"`, basis: ax.source === 'uikit' ? 'documented-rule' : ax.source === 'appkit' ? 'sheet' : 'platform' });
  }
  return out;
}

/** `tree(target, {ax: true})` (D1): the host's or the browser's tree, with
 * the intent and findings from a plain `tree` read in the same bracket. The
 * driver reads the whole session and scopes the target itself, so findings
 * see the whole tree (a native host scopes `target` on the wire on its own). */
export async function axTree(s, target, { limit, excluded, shallow } = {}) {
  if (shallow) throw new Error('tree --ax: shallow is refused with ax');
  axLimit(limit);
  if (excluded != null && typeof excluded !== 'boolean') throw new Error('tree --ax: excluded is a boolean');
  const wanted = target == null ? null : typeof target === 'number' || /^\d+$/.test(String(target)) ? Number(target) : target;
  // The host resolves the target as it does for every operation (the runner
  // prefers the active route's view), inside the bracket; the reply is then
  // scoped by the id it resolved.
  const resolve = async () => wanted == null ? null : (await s.op({ op: 'tree', target: wanted, shallow: true })).roots?.[0] ?? null;
  if (s.carrier.host === 'web') {
    let resolved = null;
    const { reply, plain } = await webAx(s.carrier, { limit }, async () => { const p = await s.op({ op: 'tree' }); resolved = await resolve(); return p; });
    if (reply.error) throw new Error(`tree: ${reply.error}`);
    return plain ? axFinish(reply, plain, resolved) : reply;
  }
  for (let attempt = 0; ; attempt++) {
    const plain = await s.op({ op: 'tree' });
    const resolved = await resolve();
    const reply = await s.op({ op: 'tree', ax: true, ...(limit != null ? { limit } : {}), ...(excluded ? { excluded: true } : {}) });
    const after = await s.op({ op: 'tree', target: plain.roots?.[0] ?? 1, shallow: true }).catch(() => plain);
    const same = [reply, after].every(r => r.epoch === plain.epoch && r.incarnation === plain.incarnation);
    if (!same && attempt < 2) continue;
    if (!same) reply.spanned = true;
    return axFinish(reply, plain, resolved);
  }
}
