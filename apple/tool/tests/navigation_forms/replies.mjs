import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";

// A green PNG gives the outgoing photo a colour absent from the page below.
const photo = Uint8Array.fromBase64("iVBORw0KGgoAAAANSUhEUgAAACAAAAAgCAIAAAD8GO2jAAAAKklEQVR4nGMQu+hFU8QwasGoBaMWjFowasGoBaMWjFowasGoBaMWDBULAC2LxD1hcThaAAAAAElFTkSuQmCC");
const app = process.argv[2];
const [processDevice, processOutput] = process.argv.slice(5);
const profiles = JSON.parse(process.argv[3]);
const awaitedTable = Bun.TOML.parse(readFileSync(process.argv[4], "utf8")).navigation_forms ?? {};
const awaited = Object.fromEntries(profiles.map(({ name }) => [name, {}]));
for (const [leg, row] of Object.entries(awaitedTable)) {
  const [expectations, description] = row.split(": ", 2);
  assert.ok(description, `Missing awaited Navigation and Forms description: ${leg}`);
  for (const expectation of expectations.split(", ")) {
    const match = /^(development|release|both) ([a-z+-]+)$/.exec(expectation);
    assert.ok(match, `Invalid awaited Navigation and Forms entry: ${leg}`);
    for (const profile of profiles) {
      if (match[1] !== "both" && match[1] !== profile.name) continue;
      assert.equal(awaited[profile.name][leg], undefined, `Duplicate awaited entry: ${profile.name} ${leg}`);
      awaited[profile.name][leg] = match[2];
    }
  }
}
const inventory = Bun.TOML.parse(readFileSync(join(app, "slice.toml"), "utf8")).reply;
const replies = Object.fromEntries(inventory.map(row => [row.name, {
  ...row, value: JSON.parse(readFileSync(join(app, row.body), "utf8")),
}]));
const original = [replies.item, replies.second].map(row => [row.path, row.value]);
assert.deepEqual(original.map(([, value]) => value), replies.list.value);

function fixture() {
  return {
    items: new Map(original), reads: [], patches: [], fail: false, detail: null, patch: null,
    inFlight: 0, lastActivity: performance.now(),
  };
}

async function active(current, run) {
  current.inFlight++;
  current.lastActivity = performance.now();
  try {
    return await run();
  } finally {
    current.inFlight--;
    current.lastActivity = performance.now();
  }
}

function json(value, status = 200) {
  return Response.json(value, { status, headers: { "Cache-Control": "no-store" } });
}

async function reply(request, path, current) {
  if (request.method === "GET") {
    current.reads.push(path);
    if (path === replies.list.path) return json([...current.items.values()], replies.list.status);
    await current.detail?.promise;
    const value = current.items.get(path);
    return value ? json(value) : json({ error: "Unknown item" }, 404);
  }
  if (request.method !== "PATCH") return json({ error: "Unexpected method" }, 405);
  const body = await request.json();
  current.patches.push({ path, body });
  await current.patch?.promise;
  const locked = current.fail && current.patches.length === 1 ? replies.failed
    : path === replies.saved.path ? replies.saved : replies.secondSaved;
  if (path !== locked.path || request.method !== locked.method ||
      typeof body.id !== "string" || path !== `/api/items/${body.id}` ||
      typeof body.title !== "string" || !Number.isInteger(body.quantity)) {
    return json({ error: "Unexpected PATCH" }, 400);
  }
  if (locked.status !== 200) return json(locked.value, locked.status);
  const value = { id: Number(body.id), title: body.title, quantity: body.quantity };
  current.items.set(path, value);
  return json(value, locked.status);
}

async function connect(path) {
  assert.match(path, /^\/tmp\/exact-forms-[A-F0-9-]+\.sock$/);
  let pending;
  let buffer = "";
  const disconnect = error => pending?.reject(error);
  const decoder = new TextDecoder();
  const socket = await Bun.connect({
    unix: path,
    socket: {
      data(_, bytes) {
        buffer += decoder.decode(bytes, { stream: true });
        const end = buffer.indexOf("\n");
        if (end < 0) return;
        try {
          const answer = JSON.parse(buffer.slice(0, end), (_, value, source) => {
            // The resident compares the entire capability, including its 64-bit identity.
            return typeof value === "number" && Number.isInteger(value) && !Number.isSafeInteger(value)
              ? JSON.rawJSON(source.source) : value;
          });
          pending?.resolve(answer);
        } catch (error) {
          disconnect(error);
        }
        buffer = buffer.slice(end + 1);
      },
      error(_, error) { disconnect(error); },
      close() { disconnect(new Error("Resident socket closed")); },
    },
  });
  return {
    close: () => socket.end(),
    async send(command) {
      assert.equal(pending, undefined, "one record at a time");
      pending = Promise.withResolvers();
      const timer = setTimeout(() => disconnect(new Error("Resident record timed out")), 4000);
      try {
        const encoded = JSON.stringify(command) + "\n";
        assert.equal(socket.write(encoded), Buffer.byteLength(encoded), "whole record written");
        return await pending.promise;
      } finally {
        clearTimeout(timer);
        pending = undefined;
      }
    },
  };
}

function accepted(answer) {
  assert.ok(answer.result?.Ok, JSON.stringify(answer));
  return answer.result.Ok;
}

function serve() {
  let state = fixture();
  let resident;
  let failure;
  let recording;
  const video = join(process.argv[6], "back.mov");

  async function startRecording() {
    assert.equal(recording, undefined, "only one recording at a time");
    const process = Bun.spawn([
      "xcrun", "simctl", "io", processDevice, "recordVideo",
      "--codec=h264", "--mask=ignored", "--force", video,
    ], { stderr: "pipe" });
    const watchdog = setTimeout(() => process.kill("SIGINT"), 8000);
    const stream = process.stderr.getReader();
    const decoder = new TextDecoder();
    recording = { process, watchdog, stream };
    let log = "";
    for (;;) {
      const row = await stream.read();
      assert.ok(!row.done, `The display recorder exited: ${log}`);
      log += decoder.decode(row.value, { stream: true });
      if (log.includes("Recording started")) return true;
    }
  }

  async function readRecording() {
    assert.ok(recording, "start the display recorder before the tap");
    const { process, watchdog, stream } = recording;
    recording = undefined;
    clearTimeout(watchdog);
    process.kill("SIGINT");
    const messages = new TextDecoder();
    let log = "";
    for (;;) {
      const row = await stream.read();
      if (row.done) break;
      log += messages.decode(row.value, { stream: true });
    }
    assert.equal(await process.exited, 0, log);
    const decoder = Bun.spawnSync([join(processOutput, "BackFrames"), video]);
    assert.equal(decoder.exitCode, 0, decoder.stderr.toString());
    return JSON.parse(decoder.stdout.toString());
  }

  function readback() {
    return {
      reads: state.reads, patches: state.patches, failure: failure ?? null,
      items: [...state.items.values()],
      inFlight: state.inFlight, quietMs: performance.now() - state.lastActivity,
    };
  }

  async function relay(connection, current) {
    const sent = new Set();
    while (connection === resident) {
      const { requests } = accepted(await connection.send("requests"));
      for (const work of requests) {
        const key = JSON.stringify(work.capability);
        if (sent.has(key)) continue;
        sent.add(key);
        const url = new URL(work.url);
        assert.equal(url.origin, "http://127.0.0.1:43189");
        assert.ok(url.pathname.startsWith("/api/"), work.url);
        await active(current, async () => {
          const response = await fetch(url, {
            method: work.method, headers: work.headers,
            body: work.method === "GET" ? undefined : Uint8Array.from(work.body),
            signal: AbortSignal.timeout(work.method === "PATCH" ? 10000 : 4000),
          });
          if (connection !== resident) return;
          const result = accepted(await connection.send({ reply: {
            capability: work.capability,
            reply: { Response: {
              status: response.status, headers: [...response.headers],
              body: [...new Uint8Array(await response.arrayBuffer())],
            } },
          } }));
          assert.equal(result.replied, "Accepted");
        });
      }
      await Bun.sleep(25);
    }
  }

  return Bun.serve({
    hostname: "127.0.0.1",
    port: 43189,
    async fetch(request) {
      const url = new URL(request.url);
      const path = url.pathname;
      if (path === "/__forms/pop-photo.png") return new Response(photo, { headers: { "Content-Type": "image/png" } });
      if (path.startsWith("/api/")) {
        const current = state;
        return active(current, () => reply(request, path, current));
      }
      if (path === "/__forms/record-back") return json(await startRecording());
      if (path === "/__forms/read-back") return json(await readRecording());
      if (path === "/__forms/config") return json({ profiles, awaited });
      if (path === "/__forms/reset") {
        const previous = resident;
        resident = undefined;
        previous?.close();
        failure = undefined;
        state.detail?.resolve();
        state.patch?.resolve();
        state = fixture();
        state.fail = url.searchParams.has("fail");
        if (url.searchParams.has("retained")) {
          const rows = Number(url.searchParams.get("retained"));
          assert.ok(rows === 2 || rows === 16);
          for (let id = state.items.size + 1; id <= rows; id++) {
            state.items.set(`/api/items/${id}`, { id, title: `Item ${id}`, quantity: 0 });
          }
          assert.equal(state.items.size, rows);
        }
        if (url.searchParams.has("hold-detail")) state.detail = Promise.withResolvers();
        return json(readback());
      }
      if (path === "/__forms/hold-detail") {
        assert.equal(state.detail, null, "only one detail hold at a time");
        state.detail = Promise.withResolvers();
        return json(readback());
      }
      if (path === "/__forms/release-detail") {
        state.detail?.resolve();
        state.detail = null;
        return json(readback());
      }
      if (path === "/__forms/hold-patch") {
        assert.equal(state.patch, null, "only one PATCH hold at a time");
        state.patch = Promise.withResolvers();
        return json(readback());
      }
      if (path === "/__forms/release-patch") {
        state.patch?.resolve();
        state.patch = null;
        return json(readback());
      }
      if (path === "/__forms/requests") return json(readback());
      if (path === "/__forms/open") {
        assert.equal(resident, undefined);
        const route = url.searchParams.get("route");
        let connection;
        const until = performance.now() + 4000;
        for (;;) {
          try {
            connection = await connect(url.searchParams.get("socket"));
            break;
          } catch (error) {
            if (performance.now() >= until) throw error;
            await Bun.sleep(25);
          }
        }
        resident = connection;
        const answer = await connection.send({ open: route });
        if (answer.frameRefusal) return json({ frameRefusal: answer.frameRefusal });
        const opened = accepted(answer);
        assert.equal(opened.opened.Ok, route);
        relay(connection, state).catch(error => {
          if (resident === connection) failure = String(error);
        });
        return json(opened);
      }
      return json({ error: "Unknown journey endpoint" }, 404);
    },
    error(error) {
      return json({ error: String(error) }, 500);
    },
  });
}

const server = serve();
console.log(`Navigation and Forms replies listening on ${server.port}`);
