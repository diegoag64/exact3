// An operation offered by the person, a browser request, and its deliveries have separate identities.
export const action = name => ['action', name];
export const arrive = (request = 0, signal = 'entry') => ['arrival', request, signal];
export const reject = (phase = 'committed', name = 'AbortError', request = 0) =>
  ['reject-phase', request, [phase, name]];
export const toolbar = delta => ['toolbar', delta];
export const clock = ms => ['advance', ms];
export const cache = ['cache-notice'];
export const reload = ['reload'];
export const quiet = ['quiet'];
export const drain = ['drain'];
export const fragment = ['link', '/x#details'];
export const history = (...names) => names.map(name => action('push-' + name));
export const abc = history('a', 'b', 'c');
export const back = action('back');
export const scalarBack = action('go-a');
export const row = (name, events, fixture = 'order-tabs') => ({name, events, fixture});

function* rejections() {
  for (const phase of ['committed', 'finished']) {
    for (const name of ['AbortError', 'InvalidStateError']) {
      for (const delivery of [[], [arrive()]]) {
        yield row([phase, name, delivery.length ? 'arrival' : 'silent'].join('/'),
          [...abc, back, reject(phase, name), ...delivery, quiet]);
      }
    }
  }
}

function* ages() {
  // The release and development writers both read one deadline, on receipt and on the next write.
  // Multiplicative late ages widen that window at hourly depth, without a wall-clock sleep.
  const times = [0, 999, 1000, 1001, 10_000, 100_000];
  for (const ms of times) {
    yield row('folded/' + ms, [...abc, back, back, clock(ms), arrive(), drain, quiet]);
    for (const timing of ['after-push', 'before-push', 'before-write']) {
      const changed = history('x');
      const age = clock(ms);
      const edit = action('edit7');
      const middle = timing === 'after-push' ? [...changed, age]
        : timing === 'before-push' ? [age, ...changed] : [...changed, age, edit];
      yield row(timing + '/' + ms, [...abc, back, ...middle, arrive(), drain, quiet]);
    }
  }
  for (const ms of [0, ...times.filter(ms => ms > 1000)]) {
    yield row('no-write-no-arrival/reload/' + ms,
      [...history('a', 'b'), scalarBack, ...history('x'), action('edit7'), ['silent'], clock(ms), reload, quiet],
      'order-scalar');
  }
}

function* heldActions() {
  for (const [name, event] of [['tab', action('other')], ['replace', action('replace-r')], ['fragment', fragment]]) {
    for (const width of [1, 2, 3]) {
      const pushes = history(...['x', 'y', 'z'].slice(0, width));
      for (let position = 0; position <= width; position++) {
        for (const delivery of [arrive(), reject()]) {
          yield row([name, width, position, delivery[0]].join('/'),
            [...abc, back, ...pushes.slice(0, position), event, ...pushes.slice(position), delivery, quiet]);
        }
      }
    }
  }
}

function* cacheOrders() {
  for (const newer of ['none', 'already-outstanding', 'between-signals']) {
    for (const first of ['pageshow', 'entry-change']) {
      const start = newer === 'already-outstanding'
        ? [...abc, back, toolbar(-2), back] : [...abc, back];
      const middle = newer === 'between-signals' ? [back] : [];
      const signals = first === 'pageshow' ? [arrive(0, 'cache-first'), ...middle, ['repeat']]
        : [arrive(), ...middle, cache];
      yield row(newer + '/' + first, [...start, ...signals, drain, quiet]);
    }
  }
}

function* submissions() {
  for (const target of ['first', 'correction']) {
    const start = target === 'first' ? abc : [...abc, back, toolbar(-2)];
    const submit = target === 'first' ? back : arrive();
    for (const kind of ['throw', 'missing', 'committed', 'finished']) {
      const synchronous = kind === 'throw' || kind === 'missing';
      const middle = synchronous ? [['refuse-traversal', kind], submit]
        : [submit, reject(kind, 'AbortError', target === 'first' ? 0 : 1)];
      yield row(target + '/' + kind, [...start, ...middle, quiet]);
    }
  }
}

function* failingWrites() {
  for (const width of [1, 4]) {
    const pushes = history(...Array.from({length:width}, (_, i) => i % 2 ? 'y' : 'x'));
    for (let k = 1; k <= width; k++) {
      for (const receipt of [arrive(), reject()]) {
        yield row([width, k, receipt[0]].join('/'), [...abc, back, ...pushes,
          ['push-fault', k], receipt, quiet]);
      }
    }
  }
}

export function* redirectOrders() {
  for (const redirect of ['push', 'replace']) {
    for (let width = 0; width <= 3; width++) {
      const pushes = history(...['y', 'z', 'r'].slice(0, width));
      for (let position = 0; position <= width; position++) {
        for (const receipt of [arrive(), reject()]) {
          const events = [...abc, action('back-' + redirect), ...pushes.slice(0, position),
            clock(1000), ...pushes.slice(position), receipt, quiet];
          yield {...row([redirect, width, position, receipt[0]].join('/'), events, 'order-redirect'),
            kind:'timer redirect position', redirect};
        }
      }
    }
  }
}

export function* generatedOrders() {
  const classes = {
    'early rejection': rejections(),
    'clock and silent hold': ages(),
    'held action position': heldActions(),
    'cache ordering': cacheOrders(),
    'submission refusal': submissions(),
    'settlement write refusal': failingWrites(),
  };
  for (const [kind, walks] of Object.entries(classes)) for (const walk of walks) {
    yield {...walk, kind};
    // Both directions are offered even if the schedule cannot reach a toolbar destination.
    for (let at = 0; at < walk.events.length; at++) for (const delta of [-1, 1]) {
      const events = [...walk.events.slice(0, at), toolbar(delta), ...walk.events.slice(at)];
      yield {...walk, kind:'toolbar at each boundary', name:[kind, walk.name, at, delta].join('/'),
        toolbar:{recipe:kind, at, delta}, events};
    }
  }
}
