import { chromium } from 'playwright-core';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';

export const limits = { launch: 15000, page: 15000, group: 60000, close: 5000, build: 120000, cleanup: 5000 };
export const deadlineSeeds = ['never-settles', 'page-never-settles', 'close-never-settles', 'launch-never-settles'];
const never = () => new Promise(() => {});

// One owner per run; a timeout prevents the abandoned operation starting another step.
export class Steps {
  constructor(seed = '') { this.seed = seed; this.failure = null; this.pages = 0; }
  async step(name, waiting, milliseconds, run, cleanup = false) {
    if (this.failure && !cleanup) throw this.failure;
    const start = performance.now();
    console.error(JSON.stringify({ step: name, waiting, limitMs: milliseconds, state: 'start' }));
    let timer;
    try {
      return await Promise.race([Promise.resolve().then(run), new Promise((_, reject) => {
        timer = setTimeout(() => {
          const error = Error(`${name}: deadline ${milliseconds} ms waiting for ${waiting}; fix: inspect this step's browser or worker completion`);
          this.failure ??= error; reject(error);
        }, milliseconds);
      })]);
    } finally {
      clearTimeout(timer);
      console.error(JSON.stringify({ step: name, elapsedMs: Math.round(performance.now() - start), state: 'end' }));
    }
  }
  group(name, run) {
    const seeded = this.seed === 'never-settles';
    return this.step(seeded ? this.seed : name, 'acceptance group to return', seeded ? 1000 : limits.group, seeded ? never : run);
  }
  async launch(executable, name) {
    this.directory = await mkdtemp(`${tmpdir()}/game-check-browser-`);
    this.child = Bun.spawn([executable, '--headless', '--enable-unsafe-webgpu', '--enable-automation', '--no-first-run',
      '--disable-background-timer-throttling', '--disable-renderer-backgrounding', '--disable-backgrounding-occluded-windows',
      '--remote-debugging-port=0', `--user-data-dir=${this.directory}`], { stdout: 'ignore', stderr: 'ignore' });
    console.error(JSON.stringify({ step: `${name}.process`, pid: this.child.pid }));
    const endpoint = await this.step(`${name}.launch`, 'Chromium debugger to listen', limits.launch, async () => {
      for (;;) {
        if (this.child.exitCode !== null) throw Error(`${name}: Chromium exited before its debugger started`);
        try {
          const [port, path] = (await readFile(`${this.directory}/DevToolsActivePort`, 'utf8')).trim().split('\n');
          return `ws://127.0.0.1:${port}${path}`;
        } catch (error) { if (error.code !== 'ENOENT') throw error; }
        if (this.failure) throw this.failure;
        await Bun.sleep(50);
      }
    });
    this.socket = new WebSocket(endpoint);
    this.socketClosed = new Promise(resolve => this.socket.addEventListener('close', resolve, { once: true }));
    await this.step(`${name}.socket`, 'debugger WebSocket open', limits.launch,
      () => new Promise((resolve, reject) => { this.socket.onopen = resolve; this.socket.onerror = reject; }));
    const socket = this.socket;
    const transport = { send: message => socket.send(JSON.stringify(message)), close: () => socket.close() };
    this.socket.onmessage = ({ data }) => transport.onmessage?.(JSON.parse(data));
    this.socket.onclose = () => transport.onclose?.();
    this.browser = await this.step(this.seed === 'launch-never-settles' ? this.seed : `${name}.connect`, 'Playwright browser connection', this.seed === 'launch-never-settles' ? 1000 : limits.launch,
      this.seed === 'launch-never-settles' ? never : () => chromium.connectOverCDP(transport, { timeout: limits.launch }));
    return {
      version: () => this.browser.version(),
      newPage: options => this.page(name, options),
      newProfilePage: options => this.page(name, options, this.browser.contexts()[0]),
    };
  }
  async page(group, options, context) {
    const name = `${group}.page-${++this.pages}`;
    const page = await this.step(`${name}.open`, 'browser page and context', limits.page, () => context ? context.newPage() : this.browser.newPage(options));
    page.setDefaultTimeout(limits.page);
    page.setDefaultNavigationTimeout(limits.page);
    for (const method of ['goto', 'reload', 'evaluate', 'close']) {
      const run = page[method].bind(page);
      page[method] = (...args) => {
        const seeded = this.seed === 'page-never-settles' && method === 'goto';
        const waiting = method === 'goto' ? args[0] : method === 'evaluate' ? args[1]?.method ? `worker ${args[1].method} reply` : `page script ${String(args[0]).slice(0, 160)}` : `page ${method}`;
        return this.step(seeded ? this.seed : `${name}.${method}`, waiting, seeded ? 1000 : method === 'close' ? limits.close : limits.page,
          seeded ? never : () => run(...args), method === 'close');
      };
    }
    return page;
  }
  async close(name) {
    const browser = this.browser, child = this.child, directory = this.directory;
    this.browser = undefined;
    try {
      if (child) await this.step(this.seed === 'close-never-settles' ? this.seed : `${name}.close`, 'owned Chromium exit and close completion', this.seed === 'close-never-settles' ? 1000 : limits.close,
        async () => { if (child.exitCode === null) child.kill(); await child.exited; if (this.seed === 'close-never-settles') await never(); }, true);
    } finally {
      if (child?.exitCode === null) await this.step(`${name}.reap`, 'owned Chromium child exit after SIGKILL', limits.cleanup,
        async () => { child.kill('SIGKILL'); await child.exited; }, true);
      this.child = undefined;
      try {
        if (this.socket) await this.step(`${name}.socket-close`, 'debugger WebSocket close event', limits.close, async () => { this.socket.close(); await this.socketClosed; }, true);
        this.socket = undefined;
        if (browser) await this.step(`${name}.disconnect`, 'debugger connection to close', limits.close, () => browser.close(), true);
      } finally {
        if (directory) await this.step(`${name}.files`, 'browser profile removal', limits.cleanup, () => rm(directory, { recursive: true, force: true }), true);
        this.directory = undefined;
      }
    }
  }
}
