function header(bytes) {
  const layout = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (layout.getUint16(0) !== 0x0108) throw TypeError('expected a binary collection receipt');
  const [grant, lease, generation, base, next, head] = [2, 10, 18, 26, 34, 42].map(offset => layout.getBigUint64(offset));
  return {grant, lease, generation, base, next, head};
}

function snapshot(bytes, record, prior) {
  const layout = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let cursor = 54;
  function take(count) {
    const start = cursor;
    cursor += count;
    if (cursor > bytes.length) throw TypeError('truncated collection receipt');
    return bytes.subarray(start, cursor);
  }
  const byte = () => layout.getUint8(take(1).byteOffset - bytes.byteOffset);
  const count = () => layout.getUint32(take(4).byteOffset - bytes.byteOffset);
  function key() {
    for (let left = count(); left; left--) {
      switch (byte()) {
        case 0: break;
        case 1: case 2: case 3: take(8); break;
        case 4: take(1); break;
        case 5: case 6: take(count()); break;
        default: throw TypeError('unknown collection value');
      }
    }
  }
  const since = start => bytes.subarray(start, cursor);
  function identity() {
    const start = cursor;
    take(4);
    key();
    return since(start);
  }
  function position() {
    key();
    key();
  }
  function located() {
    const start = cursor;
    const length = identity().length;
    position();
    const at = since(start).slice();
    return {at, identity: at.subarray(0, length)};
  }
  function optionalAnchor() {
    const start = cursor, tag = byte();
    if (tag === 1) {
      identity();
      position();
    } else if (tag !== 0) throw TypeError('unknown collection anchor option');
    return since(start).slice();
  }
  function edge() {
    const start = cursor, state = byte(), cut = byte();
    if (state > 4 || cut > 3) throw TypeError('unknown collection edge');
    if (cut === 1 || cut === 2) position();
    return since(start).slice();
  }
  function row() {
    const at = located(), start = cursor;
    take(8);
    take(count());
    return {...at, body: since(start).slice()};
  }
  key();
  const anchor = optionalAnchor(), low = edge(), high = edge(), changes = byte();
  if (changes > 1 || (changes === 1 && !prior)) throw TypeError('receipt needs a base run');
  const rows = changes === 0 ? [] : prior.rows.slice();
  function check(index, id) {
    const found = rows[index]?.identity;
    if (!found || found.length !== id.length || !found.every((value, offset) => value === id[offset])) {
      throw TypeError('receipt index names a different identity');
    }
  }
  for (let left = count(); left; left--) {
    if (changes === 0) {
      rows.push(row());
      continue;
    }
    const edit = byte(), index = count();
    if (edit === 0) {
      if (index > rows.length) throw TypeError('invalid insert index');
      rows.splice(index, 0, row());
    } else if (edit === 1) {
      check(index, identity());
      rows.splice(index, 1);
    } else if (edit === 2) {
      const to = count(), at = located();
      check(index, at.identity);
      if (to >= rows.length) throw TypeError('invalid move destination');
      const [previous] = rows.splice(index, 1);
      rows.splice(to, 0, {...at, body: previous.body});
    } else if (edit === 3) {
      const updated = row();
      check(index, updated.identity);
      rows[index] = updated;
    } else throw TypeError('unknown collection receipt edit');
  }
  if (cursor !== bytes.length) throw TypeError('trailing collection receipt bytes');
  return {...record, anchor, low, high, rows, receipt: bytes};
}

const oversize = bytes => bytes?.[0] === 1 && bytes[1] === 7 && bytes[2] === 22;

function answer(reply) {
  if (!reply.ok) throw Error(reply.refusal?.reason ?? 'regain the collection view grant');
  const bytes = reply.value;
  if (oversize(bytes)) {
    const layout = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const before = layout.getUint32(19), after = layout.getUint32(23);
    const error = new RangeError(`ask for a smaller visible window (${before} before, ${after} after)`);
    error.record = bytes;
    throw error;
  }
  return bytes;
}

export function viewFrame(source, report = error => { throw error; }) {
  let lease, flight, presented, opening, seen = 0n, base = 0n, generation = 0n;
  function clear() {
    lease = flight = presented = opening = undefined;
    seen = base = generation = 0n;
  }
  function receive(reply, open = false) {
    const bytes = answer(reply);
    if (bytes === null) return null;
    const record = header(bytes);
    if (record.grant !== channel.key || (!open && record.lease !== lease) ||
        record.generation < generation || record.next <= seen) return null;
    if (record.base !== base || record.next <= base) throw TypeError('receipt base differs');
    flight = snapshot(bytes, record, presented);
    seen = record.next;
    generation = record.generation;
    lease = record.lease;
    return bytes;
  }
  const channel = source.view(reply => {
    try { receive(reply); } catch (error) { report(error); }
  }, clear);
  return {
    async open(demand) {
      if (opening || lease !== undefined) throw Error('close the current lease before opening another');
      const pending = opening = channel.call('open', {demand});
      const reply = await pending;
      if (opening !== pending) return null;
      opening = undefined;
      return receive(reply, true);
    },
    async moveTo(demand) {
      const active = lease;
      if (active === undefined) throw Error('open a view lease first');
      const reply = await channel.call('move_to', {lease: active, demand});
      return active === lease ? receive(reply) : null;
    },
    current() { return flight ?? presented; },
    async returnCredit(presentedBase = (flight ?? presented)?.next) {
      const offered = flight;
      if (!offered) return null;
      if (typeof presentedBase !== 'bigint' || presentedBase < 0n || presentedBase > 0xffffffffffffffffn) {
        throw TypeError('expected an unsigned view revision');
      }
      const active = lease;
      const precedingBase = base, precedingRun = presented;
      if (presentedBase === offered.next) presented = offered;
      else if (presentedBase !== base) presented = undefined;
      base = presentedBase;
      flight = undefined;
      const reply = await channel.call('return_credit', {lease: active, base});
      if (active !== lease) return null;
      if (!reply.ok || oversize(reply.value)) {
        base = precedingBase;
        presented = precedingRun;
        flight = offered;
      }
      const bytes = receive(reply);
      if (!bytes && !flight && base !== offered.next && offered.base === base) flight = offered;
      return bytes;
    },
    async close() {
      const active = lease, pending = opening;
      clear();
      const id = pending ? header(answer(await pending)).lease : active;
      return id === undefined ? null : answer(await channel.call('close', {lease: id}));
    },
  };
}
