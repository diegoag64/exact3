/** One check owns acquisition from its start. Limits are milliseconds, or logical ticks in the model. */
export class Owner {
  constructor({ clock = { set: setTimeout, clear: clearTimeout }, limits = {} } = {}) {
    this.clock = clock;
    this.limits = { acquire: 20000, release: 1000, force: 2000, ...limits };
    this.resources = [];
    this.status = 0;
    this.closing = false;
    this.stopped = new Promise(resolve => { this.stop = resolve; });
  }
  bounded(run, limit) {
    let timer;
    return Promise.race([
      Promise.resolve().then(run).then(value => ({ kind: 'ok', value }), error => ({ kind: 'throw', error })),
      new Promise(resolve => { timer = this.clock.set(() => resolve({ kind: 'never' }), limit); }),
    ]).finally(() => this.clock.clear(timer));
  }
  /** A ticket precedes begin; force must also cancel an acquisition whose answer is unknown. */
  acquire({ name, begin, release, force, state = {}, phase = 0, limits = {} }) {
    if (this.closing) throw Error(`${name}: cleanup has begun; fix: acquire within the active check`);
    const entry = { name, release, force, state, phase, limits: { ...this.limits, ...limits } };
    // Begin runs in a microtask, after the ticket and its completion are both installed.
    entry.acquired = this.bounded(() => begin(state), entry.limits.acquire).then(result => {
      entry.value = result.kind === 'ok' ? result.value : state.value;
      return result;
    });
    this.resources.push(entry);
    entry.ready = entry.acquired.then(result => {
      if (result.kind !== 'ok') throw result.error ?? Error(`${name}: acquisition deadline; fix: inspect the resource's startup`);
      if (this.closing) throw Error(`${name}: check interrupted during acquisition`);
      return result.value;
    });
    entry.ready.catch(() => {});
    return entry;
  }
  fail(error) {
    this.error ??= error;
    if (!this.status) this.status = error?.notRun ? 2 : 1;
  }
  signal(signal) {
    this.status = signal === 'SIGINT' ? 130 : 143;
    this.stop();
    void this.cleanup();
  }
  /** Release and force each run at most once; one failure never skips another ticket. */
  release(entry) {
    return entry.closed ??= (async () => {
      const acquired = await entry.acquired;
      if (acquired.kind === 'throw' && entry.value === undefined) return { name: entry.name, acquisition: 'throw' };
      const released = acquired.kind !== 'never'
        ? await this.bounded(() => entry.release(entry.value, entry.state), entry.limits.release)
        : { kind: 'never' };
      if (released.kind === 'ok') return { name: entry.name, release: 'ok' };
      this.fail(released.error ?? Error(`${entry.name}: release deadline; fix: inspect the named resource`));
      const forced = await this.bounded(() => entry.force(entry.value, entry.state), entry.limits.force);
      return { name: entry.name, release: released.kind, forced: forced.kind === 'ok',
        ...(forced.kind === 'ok' ? {} : { unreleased: String(forced.error ?? 'force deadline') }) };
    })();
  }
  async releaseAll(entries) {
    const results = [];
    for (const entry of [...entries].reverse().sort((a, b) => a.phase - b.phase)) {
      results.push(await this.release(entry));
    }
    return results;
  }
  cleanup() {
    this.closing = true;
    return this.cleaned ??= this.releaseAll(this.resources);
  }
  /** Signals interrupt the task, never cleanup. The caller has one final exit using this result. */
  async run(task, { signals = true } = {}) {
    const interrupt = signal => {
      process.exitCode = signal === 'SIGINT' ? 130 : 143;
      this.signal(signal);
    };
    if (signals) { process.on('SIGINT', interrupt); process.on('SIGTERM', interrupt); }
    let value;
    try {
      value = await Promise.race([Promise.resolve().then(task), this.stopped]);
    } catch (error) { this.fail(error); }
    const cleanup = await this.cleanup();
    if (signals) { process.off('SIGINT', interrupt); process.off('SIGTERM', interrupt); }
    const unreleased = cleanup.filter(row => row.unreleased);
    return { status: this.status, value, error: this.error, unreleased, cleanup };
  }
}
