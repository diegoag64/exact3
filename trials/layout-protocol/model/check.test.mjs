import { expect, test } from "bun:test";
import { readFixtures, validate } from "./check.mjs";

const { suites, failures: readErrors } = readFixtures(), cases = suites.flatMap(s => s.cases);

test("every declared fixture passes arithmetic, with closed inputs counted", () => {
  const failures = [...readErrors, ...validate(cases)];
  console.log(JSON.stringify({ files: suites.length, cases: cases.length,
    closed: cases.filter(c => c.status === "closed").length,
    refusals: cases.filter(c => c.status === "refusal").length,
    open: cases.filter(c => c.status === "open-witness").length, failures }));
  expect(cases.length).toBeGreaterThanOrEqual(105);
  expect(cases.filter(c => c.status === "closed").length).toBeGreaterThanOrEqual(93);
  expect(cases.filter(c => c.status === "open-witness")).toEqual([]);
  expect(failures).toEqual([]);
});

const seeds = [
  ["row-remainder", c => c.expected.boxes.a[2]++, "partition"],
  ["padding-inside", c => c.expected.boxes.a[0] = 10, "inside"],
  ["row-overflow", c => c.assert.extent[0].size[0]--, "extent"],
  ["row-rtl", c => c.expected.physical.a[0] = 0, "physical mapping"],
  ["row-grow-caps", c => c.expected.boxes.b[0] = 0, "non-overlap"],
  ["text-wrap", c => c.expected.answers.r.inline.minimum = 51, "intrinsic ordering"],
  ["baseline-row", c => c.baselines.t[1] = 11, "baseline inside"],
  ["frame-empty", c => c.expected.boxes.r[2] = -1, "whole nonnegative pixels"],
  ["row-shrink", c => delete c.expected.boxes.b, "measured or explicitly unmeasured"],
  ["row-no-grow", c => c.offer.cross.lower = 101, "ordered cross range"],
  ["row-spacer", c => c.expected.boxes.r[2]++, "authoritative root assignment"],
  ["row-end", c => c.quantum = 0, "whole-pixel fixture quantum"],
  ["row-overflow-rtl", c => delete c.css[0].nodes.b, "CSS node b"],
  ["environment-keyboard", c => c.offer.cross.upper = 9, "root cross range"],
  ["overflow-mixed-direction", c => c.expected.visible_overflow.r = [0, 0, 20, 10], "overflow union"],
  ["scroll-inline", c => c.expected.visible_overflow.r[2] = 60, "clipped visible overflow"],
  ["scroll-inline", c => c.expected.scrollable.r[2]--, "scrollable union"],
  ["baseline-in-column", c => c.expected.answers.row.block.ideal = 12, "baseline extent"],
  ["baseline-last", c => c.assert.baseline_extent[0].height--, "baseline extent"],
  ["baseline-in-column", c => c.queries[0].measurements++, "nonpublishing query"],
  ["environment-cache", c => c.cache_sequence[1].settled_hit = true, "cache sequence"],
  ["environment-cache", c => c.cache_sequence[2].key.environment = 1, "cache revision"],
  ["environment-cache", c => c.cache_sequence[3].computations++, "cache sequence"],
  ["column-stretch-below-minimum", c => c.child_ranges.image.range = [10, 10], "child cross range"],
  ["grid-shared-line-rounding", c => c.bridge_lines.snapped[1]++, "shared grid lines"],
  ["padding-inside", c => c.expected.boxes.a[0] = -1, "inside"],
];

for (const [id, mutate, diagnostic] of seeds) {
  test(`seeded wrong fixture is refused: ${id}: ${diagnostic}`, () => {
    const changed = structuredClone(cases.find(c => c.id === id));
    expect(validate([changed])).toEqual([]);
    mutate(changed);
    const failures = validate([changed]);
    expect(failures.some(f => f.slice(f.indexOf(": ") + 2).includes(diagnostic))).toBe(true);
    console.log(`${id}: refused ${diagnostic}`);
  });
}

test("one run reports independent failures and duplicate case ids", () => {
  const wrong = structuredClone(cases.slice(0, 2));
  wrong[0].expected.boxes.r[0] = 1;
  wrong[1].direction = "sideways";
  const failures = validate(wrong);
  expect(failures.some(f => f.includes("root origin"))).toBe(true);
  expect(failures.some(f => f.includes("direction"))).toBe(true);
  expect(validate([cases[0], cases[0]]).some(f => f.includes("unique case id"))).toBe(true);
});

test("cache keys compare fields independently of JSON member order", () => {
  const changed = structuredClone(cases.find(c => c.id === "environment-cache"));
  const event = changed.cache_sequence[1];
  event.key = Object.fromEntries(Object.entries(event.key).reverse());
  expect(validate([changed])).toEqual([]);
});
