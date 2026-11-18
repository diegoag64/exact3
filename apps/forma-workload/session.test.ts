import { expect, test } from "bun:test";
import { readFileSync, existsSync } from "node:fs";

const root = process.env.FIXTURE_ROOT ? new URL(`file://${process.env.FIXTURE_ROOT}/apps/`) : new URL("../", import.meta.url);
const read = (file: URL) => readFileSync(file, "utf8");
const session = Bun.TOML.parse(read(new URL("forma-workload/session.toml", root))) as any;

function target(row: any) {
  expect(session.apps).toContain(row.app);
  const file = new URL(`${row.app}/${row.file}`, root);
  expect(existsSync(file), `${row.app}/${row.file}`).toBe(true);
  const source = read(file);
  expect([row.node, row.token, row.component].filter(Boolean).length).toBe(1);
  if (row.node) expect(source).toContain(`testId="${row.node}"`);
  if (row.token) expect(source).toMatch(new RegExp(`^  ${row.token.replaceAll(".", "\\.")}(?::[^=]+)? = `, "m"));
  if (row.component) expect(source).toContain(`component ${row.component}\n`);
}

test("the Forma session binds every target, budget, edit class and brief baseline", () => {
  expect(new Set(session.step.map((s: any) => s.id)).size).toBe(session.step.length);
  const used = new Set<string>();
  for (const step of session.step) {
    target(step);
    const budget = session.classes[step.edit_class];
    expect(budget, step.id).toBeDefined();
    expect(step.p50_ms).toBe(budget.p50_ms);
    expect(step.p95_ms).toBe(budget.p95_ms);
    expect(step.final_value).toBe("the final value is always delivered");
    expect(step.expected.length).toBeGreaterThan(0);
    used.add(step.edit_class);
  }
  expect([...used].sort()).toEqual(Object.keys(session.classes).sort());
  expect(session.classes.paint.examples).toEqual(["colour", "shadow", "opacity"]);
  expect(session.classes.layout_or_type.examples).toEqual(["length", "type size", "typed padding"]);
  for (const brief of session.brief) {
    target(brief);
    expect(brief.acceptance.length).toBeGreaterThan(0);
    for (const baseline of brief.baseline) expect(session.baseline[baseline]).toBeDefined();
  }
  expect(session.review.states).toEqual(expect.arrayContaining(["empty", "error", "loading", "large text", "dark"]));
  expect(session.review.hosts).toContain("iOS simulator");
});


test("the native sample identifies the simulator and the observed typed edit", () => {
  expect(session.status).toContain("iOS simulator");
  const spacing = session.step.find((step: any) => step.id === "typed-spacing");
  expect(spacing.ios).toMatch(/padding diff.*replay.*remount/);
  expect(spacing.ios).not.toContain("resolved sides");
  expect(session.ios_reading.classes.layout_or_type.steps).toContain(spacing.id);
});

test("the spacing edit and its inverse keep the panes route selected", () => {
  let url = "/";
  for (const step of session.step) {
    if (step.url) url = step.url;
    if (step.id === "lab-spacing" || step.id === "undo-spacing") {
      expect(url, step.id).toBe("/panes");
      expect(step.component).toBe("ArrangementScreen");
    }
  }
});

test("the accessibility brief changes a currently missing name", () => {
  const brief = session.brief.find((b: any) => b.id === "accessibility-fix");
  const source = read(new URL(`${brief.app}/${brief.file}`, root));
  const block = source.split(`testId="${brief.node}"`)[1].split(/\n(?=      \S)/)[0];
  expect(block).not.toMatch(/aria-label=|text /);
  expect(block).toContain("aria-hidden=true");
  expect(brief.name_before).toBe("");
  expect(brief.name_after.length).toBeGreaterThan(0);
  expect(source).not.toContain(brief.name_after);
  expect(brief.acceptance).toContain(brief.name_after);
});

test("the list-detail layout brief targets the fold route and both content panes", () => {
  const brief = session.brief.find((b: any) => b.id === "list-detail-layout");
  expect(brief).toBeDefined();
  expect(brief.url).toBe("/");
  expect(brief.node).toBe("item-list");
  expect(brief.related_nodes).toContain("detail-scroll");
  expect(brief.acceptance).toContain("ItemList");
  expect(brief.acceptance).toContain("Detail");
  expect(session.brief.find((b: any) => b.id === "responsive-change").url).toBe("/panes");
});

test("compiled session targets belong to the selected route", () => {
  const result = Bun.spawnSync(["cargo", "test", "--locked", "-q", "-p", "exact-fixture-workload", "--test", "session"], {
    cwd: new URL("../../", import.meta.url).pathname,
    env: process.env,
  });
  expect(result.exitCode, new TextDecoder().decode(result.stderr) + new TextDecoder().decode(result.stdout)).toBe(0);
}, 60000);
