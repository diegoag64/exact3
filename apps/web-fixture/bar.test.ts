import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";

const base = process.env.FIXTURE_ROOT ? new URL(`file://${process.env.FIXTURE_ROOT}/apps/web-fixture/`) : new URL("./", import.meta.url);
const read = (name: string) => readFileSync(new URL(name, base), "utf8");
const messagesFrom = (source: string): string[] => JSON.parse(source.match(/^  derive messages = (\[.*\])$/m)![1]);
const messages = messagesFrom(read("app.contract"));
const app = read("app.contract");
const article = read("article.contract");
const bar = Bun.TOML.parse(read("bar.toml")) as any;

function exists(target: string, source = app + "\n" + article) {
  if (source.includes(`testId="${target}"`)) return true;
  // These repeated targets are backed by the actual declared product/feed values.
  const product = target.match(/^product-(.+)$/);
  if (product) return source.includes('testId=`product-${p.id}`') && source.includes(`id="${product[1]}"`);
  const live = target.match(/^live-item-(\d+)$/);
  return !!live && +live[1] < messagesFrom(source).length
    && source.includes('testId=`live-item-${i}`');
}

test("the web workload covers every route, URL section and driver target", () => {
  const table = app.split("routes nav\n")[1].split("\n\n")[0];
  const routes = [...table.matchAll(/^  ([\w-]+)(?: "([^"]+)")?/gm)]
    .map((m) => [m[1], m[2] ?? "<unmatched>"]);
  expect(bar.route.map((r: any) => [r.name, r.pattern]).sort()).toEqual(routes.sort());
  expect(new Set(bar.route.map((r: any) => r.name)).size).toBe(routes.length);
  for (const row of bar.route) {
    expect(exists(row.ready)).toBe(true);
    expect(exists(row.away_ready)).toBe(true);
    expect(row.url_states).toContain(row.entry_url);
    expect(row.interaction.length).toBeGreaterThan(0);
    for (const name of row.measures) expect(bar.measures[name]).toBeDefined();
    expect(row.cls_max).toBe(row.client_structural_branch ? 0.1 : 0);
    for (const target of row.stateful_regions) expect(exists(target)).toBe(true);
    for (const step of [...row.interaction, ...bar.measures.repeat.steps]) {
      expect(["tap", "type", "wait-for", "navigate", "back"]).toContain(step.op);
      if (step.target && !["$ready", "$away_ready"].includes(step.target)) expect(exists(step.target), step.target).toBe(true);
      if (step.op === "wait-for") expect(step.timeout_ms).toBeGreaterThan(0);
    }
  }
  const docs = bar.route.find((r: any) => r.name === "docs");
  for (const match of article.matchAll(/section id="([^"]+)"/g)) {
    expect(docs.url_states).toContain(`/docs#${match[1]}`);
  }
  const prose = [...article.matchAll(/^        text ("(?:\\.|[^"\\])*")$/gm)]
    .map((m) => JSON.parse(m[1])).join(" ");
  expect(prose.split(/\s+/).length).toBeGreaterThanOrEqual(bar.article_min_words);
  expect(article).toContain('markup="markdown"');
  expect(article).toContain('table testId="article-table"');
  for (const row of bar.route.filter((r: any) => !r.stateful_regions.length)) {
    expect(row.script_ceiling_brotli_bytes).toBe(0);
  }
  expect(app).not.toMatch(/^\s*(resource|mutation) /m);
  expect(app + article).not.toMatch(/https?:\/\//);
});


test("feed targets come from source messages, including the final required row", () => {
  const live = bar.route.find((r: any) => r.name === "live");
  expect(live.feed.messages).toEqual(messages);
  expect(live.feed.count).toBe(messages.length);
  for (const step of live.interaction) {
    const index = step.target?.match(/^live-item-(\d+)$/)?.[1];
    if (index) expect(messages[+index], step.target).toBeDefined();
  }
  const shortened = app.replace(', "Shelf cleared"', "");
  expect(messagesFrom(shortened)).toHaveLength(messages.length - 1);
  expect(messagesFrom(shortened)[4]).toBeUndefined();
  expect(exists("live-item-4", shortened)).toBe(false);
});

test("each route selecting INP produces a named input and presented outcome there", () => {
  for (const row of bar.route.filter((r: any) => r.measures.includes("inp"))) {
    const inputs = row.interaction.filter((s: any) => s.measure === "inp");
    expect(inputs.length, row.name).toBeGreaterThan(0);
    for (const input of inputs) {
      expect(["tap", "type"]).toContain(input.op);
      expect(exists(input.target), input.target).toBe(true);
      expect(exists(input.outcome), input.outcome).toBe(true);
      expect(row.interaction.some((s: any) => s.op === "wait-for" && s.target === input.outcome)
        || input.op === "type" && input.outcome === input.target).toBe(true);
    }
  }
  const live = bar.route.find((r: any) => r.name === "live");
  const mark = live.interaction.findIndex((s: any) => s.measure === "inp");
  expect(mark).toBeGreaterThan(live.interaction.findIndex((s: any) => s.target === "live-item-0"));
  expect(mark).toBeLessThan(live.interaction.findIndex((s: any) => s.target === "live-item-4"));
});

test("Back restores feed progress and only a fresh navigation checks restart", () => {
  const steps = bar.route.find((r: any) => r.name === "live").interaction;
  const back = steps.findIndex((s: any) => s.op === "back");
  const fresh = steps.findIndex((s: any, i: number) => i > back && s.op === "navigate" && s.url === "/live");
  expect(fresh).toBeGreaterThan(back);
  expect(steps.slice(back + 1, fresh).find((s: any) => s.target === "live-count").predicate).toContain("text=5 updates");
  expect(steps.slice(fresh + 1).find((s: any) => s.target === "live-count").predicate).toContain("text=0 updates");
  expect(app).not.toContain("task reset");
  const follow = app.split("  action follow(url: string)\n")[1].split("  action increment")[0];
  expect(follow).toContain("tick = 0");
  expect(follow.indexOf("tick = 0")).toBeLessThan(follow.indexOf("nav = next"));
  expect(article).not.toContain("task feed mount");
});

test("price text handles a singular value without a count diagnostic", () => {
  expect([...app.matchAll(/text `\$\{p.price\} \$\{p.price == 1 \? "token" : "tokens"\}`/g)]).toHaveLength(2);
  expect(app).not.toContain("${p.price} tokens");
});

test("compiled route replay resolves every driver target", () => {
  const result = Bun.spawnSync(["cargo", "test", "--locked", "-q", "-p", "exact-fixture-workload", "--test", "web"], {
    cwd: new URL("../../", import.meta.url).pathname,
    env: process.env,
  });
  expect(result.exitCode, new TextDecoder().decode(result.stderr) + new TextDecoder().decode(result.stdout)).toBe(0);
}, 60000);
