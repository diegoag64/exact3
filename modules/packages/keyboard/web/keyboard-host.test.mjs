// `@exact/keyboard` made by the web host itself: two sessions in one document, each
// started as an emitted app starts (`const $mounted=$modules(…)`, then
// `mount($R=>{$mounted($R);…})`, host/web-js/src/facts.rs and emit.rs), dismiss only
// the input focused inside the element their own mount built into (LLP 1172.008 E12).
import { expect, mock, test } from "bun:test";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const HOST = new URL("../../../../host/web-js/", import.meta.url);
const at = (name) => fileURLToPath(new URL(name, HOST));
const rel = (name) => `../../../../host/web-js/${name}`;

// The host files a page build generates, as the host's own module tests stand them in.
mock.module(rel("navigation.js"), () => import(rel("../web/navigation.js")));
for (const name of ["prompt-glue", "alert-message", "menu-rows"]) mock.module(rel(`${name}.js`), () => ({}));
mock.module(rel("wakelock-glue.js"), () => ({ displayed: () => true }));
mock.module(rel("names.js"), () => ({ sourceTypes: {} }));
globalThis.location ??= new URL("http://fixture.invalid/");
const rt = await import(rel("rt.js"));

let seeds = 0;

/** `modules.js` with each edit applied, its relative imports pointed at the host's files. */
async function hostWith(...edits) {
  let source = readFileSync(at("modules.js"), "utf8");
  for (const [anchor, replacement] of edits) {
    expect(source.split(anchor).length - 1).toBe(1);
    source = source.replace(anchor, replacement);
  }
  source = source.replace(/from "(\.\.?\/[^"]+)"/g, (_, path) => `from "${new URL(path, HOST).href}"`);
  seeds += 1;
  return import(`data:text/javascript;base64,${Buffer.from(`${source}\n// seed ${seeds}\n`).toString("base64")}`);
}

function element(name, parent, document) {
  const el = {
    name,
    parent,
    ownerDocument: document,
    blurred: 0,
    contains(other) {
      for (let node = other; node; node = node.parent) if (node === el) return true;
      return false;
    },
    blur() {
      el.blurred += 1;
    },
    // What `mount` asks of the element it builds into.
    dataset: {},
    firstElementChild: null,
    addEventListener() {},
    getElementsByTagName: () => [],
    querySelector: () => null,
    querySelectorAll: () => [],
  };
  return el;
}

/** One page holding two mount elements, each with one input; `#exact-root` stays stably
 * bound to `rootA` across every boot so two sessions can only isolate focus through the
 * owning root passed into `mount(f, $root)`. */
function page() {
  const document = { activeElement: null };
  document.querySelector = () => null;
  document.querySelectorAll = () => [];
  document.addEventListener = () => {};
  document.documentElement = element("html", null, document);
  const rootA = element("rootA", document.documentElement, document);
  const rootB = element("rootB", document.documentElement, document);
  document.getElementById = (id) => (id === "exact-root" ? rootA : null);
  const inputA = element("inputA", rootA, document);
  const inputB = element("inputB", rootB, document);
  return { document, rootA, rootB, inputA, inputB };
}

/** A keyboard session started as the emitted app starts one (`export default function($root)`
 * passing `$root` to `mount($R => { $mounted($R); ... }, $root)`). */
async function hostSession(host, p, root) {
  let made;
  const keyboard = async () => {
    const m = await import("./keyboard.mjs");
    return { implementation: (context) => (made = m.implementation(context)) };
  };
  const rows = { dismiss: ["keyboard.dismiss", true, { gesture: true }, "u"] };
  const before = globalThis.document;
  globalThis.document = p.document;
  try {
    const $mounted = host.modules(rows, { keyboard }, {}, {});
    rt.mount(($R) => {
      $mounted($R);
    }, root);
  } finally {
    globalThis.document = before;
  }
  for (let i = 0; i < 50 && !made; i += 1) await new Promise((done) => setTimeout(done, 1));
  if (!made) throw new Error("the host never made the keyboard implementation");
  return made;
}

/** The check: each host-made session blurs only the input focused inside its own root. */
async function hostSessionsOwnTheirFocus(host) {
  const p = page();
  const a = await hostSession(host, p, p.rootA);
  const b = await hostSession(host, p, p.rootB);
  p.document.activeElement = p.inputA;
  await b.dismiss({});
  const bOnA = p.inputA.blurred;
  await a.dismiss({});
  const aOnA = p.inputA.blurred - bOnA;
  p.document.activeElement = p.inputB;
  await a.dismiss({});
  const aOnB = p.inputB.blurred;
  await b.dismiss({});
  const bOnB = p.inputB.blurred - aOnB;
  a.destroy();
  b.destroy();
  return { bOnA, aOnA, aOnB, bOnB };
}

test("sessions the web host makes dismiss only their own root's focused input", async () => {
  const host = await import(at("modules.js"));
  expect(await hostSessionsOwnTheirFocus(host)).toEqual({ bOnA: 0, aOnA: 1, aOnB: 0, bOnB: 1 });
});

test("seeded: a host context without the mount element dismisses nothing", async () => {
  const host = await hostWith(["get root() { return mountRoot; },", "get root() { return null; },"]);
  expect(await hostSessionsOwnTheirFocus(host)).toEqual({ bOnA: 0, aOnA: 0, aOnB: 0, bOnB: 0 });
});

test("seeded: a host context rooted at the document element blurs the other session's input", async () => {
  const host = await hostWith([
    "get root() { return mountRoot; },",
    "get root() { return mountRoot.ownerDocument.documentElement; },",
  ]);
  expect(await hostSessionsOwnTheirFocus(host)).toEqual({ bOnA: 1, aOnA: 1, aOnB: 1, bOnB: 1 });
});

test("seeded: a mount that never calls `$mounted` leaves every session without a root", async () => {
  const host = await import(at("modules.js"));
  const unmounted = { modules: (...args) => (host.modules(...args), () => {}) };
  expect(await hostSessionsOwnTheirFocus(unmounted)).toEqual({ bOnA: 0, aOnA: 0, aOnB: 0, bOnB: 0 });
});
