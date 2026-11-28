import { mkdir, writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import { rolldown } from "rolldown";

const output = resolve(process.argv[2]);
const root = import.meta.dir;
await mkdir(output, { recursive: true });

const timetable = "06:00 North platform  on time\n".repeat(300);
const markdown = "## Local service\n\n~~~text\n" + timetable + "~~~\n\n";
const html = "<h2>Local service</h2>\n<pre><code class=\"language-text\">" + timetable + "</code></pre>\n";
const blocks = Math.floor(200_000 / markdown.length);
await writeFile(resolve(output, "j6.answer"), html.repeat(blocks));

// Every package workload runs on each engine with these bindings and no
// other: the console reference and the URL brand the libraries read during
// setup are the same objects everywhere, and any use of them fails the call.
const bindings = `
const __benchRefused = [];
function __benchRefuse(name) {
  return function () { __benchRefused.push(name); throw new Error("unexpected " + name); };
}
const __benchConsole = Object.freeze(Object.fromEntries(
  ["assert", "clear", "count", "countReset", "debug", "dir", "dirxml", "error", "group",
   "groupCollapsed", "groupEnd", "info", "log", "table", "time", "timeEnd", "timeLog",
   "trace", "warn"].map(name => [name, __benchRefuse("console." + name)])));
const __benchURL = function URL() { __benchRefused.push("URL"); throw new Error("unexpected URL"); };
globalThis.console = __benchConsole;
globalThis.URL = __benchURL;
if (globalThis.console !== __benchConsole || globalThis.URL !== __benchURL)
  throw new Error("host bindings not installed");
`;
// The entry's answer counts only if no refused binding was reached.
const checked = run => `
function main() {
  const answer = run();
  if (__benchRefused.length || globalThis.console !== __benchConsole || globalThis.URL !== __benchURL)
    throw new Error("refused host binding: " + __benchRefused.join(", "));
  return answer;
}
${run}
globalThis.main = main;
`;

const workloads = {
  j4: `
    import { z } from "zod";
    z.config({ jitless: true });
    const schema = z.object({
      source: z.object({ n: z.number(), name: z.string() }),
      active: z.boolean(),
    });
    const input = Array.from({length: 10000}, (_, n) => ({
      source: { n, name: "local" }, active: true,
    }));
    ${checked(`function run() {
      let sum = 0;
      for (const record of input) {
        const result = schema.parse(record, {jitless: true});
        if (result.source.n !== record.source.n || result.source.name !== "local" ||
            result.active !== true) throw new Error("wrong nested record");
        sum += result.source.n;
      }
      return sum;
    }`)}
  `,
  j5: `
    import { Effect } from "effect";
    const pipeline = Effect.gen(function* () {
      let count = 0;
      for (let i = 0; i < 10000; i++) {
        count = yield* Effect.map(Effect.succeed(count), n => n + 1);
      }
      return count;
    });
    ${checked("function run() { return Effect.runSync(pipeline); }")}
  `,
  j6: `
    import { marked } from "marked";
    const input = ${JSON.stringify(markdown)}.repeat(${blocks});
    ${checked("function run() { return marked.parse(input); }")}
  `,
  package: `
    import { z } from "zod";
    z.config({ jitless: true });
    ${checked(`function run() {
      const result = z.object({n: z.number()}).parse({n: 2});
      if (Object.keys(result).length !== 1) throw new Error("wrong package record");
      return result.n;
    }`)}
  `,
};

// One bundle a workload, written once: the preparation step gives every
// engine this body with its own fixed wrapper.
for (const [job, source] of Object.entries(workloads)) {
  const entry = resolve(root, "benchmark-entry.mjs");
  const build = await rolldown({
    cwd: root,
    input: entry,
    platform: "browser",
    plugins: [{
      name: "benchmark-entry",
      resolveId(id) { if (id === entry) return entry; },
      load(id) { if (id === entry) return source; },
    }],
  });
  await build.write({ format: "esm", file: resolve(output, job + ".js"), banner: bindings, codeSplitting: false });
  await build.close();
}
