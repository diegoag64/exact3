// Fixture arithmetic only; LLP 1177.021 specifies the separate solver acceptance.
import { readdirSync, readFileSync } from "node:fs";

export function readFixtures() {
  const directory = new URL("./fixtures/", import.meta.url);
  const suites = [], failures = [];
  for (const name of readdirSync(directory).filter(n => n.endsWith(".json")).sort()) {
    try {
      const data = JSON.parse(readFileSync(new URL(name, directory), "utf8"));
      if (data.format !== 1 || !Array.isArray(data.cases)) throw Error("expected format 1 and cases");
      suites.push({ name, cases: data.cases });
    } catch (e) { failures.push(`${name}: ${e.message}`); }
  }
  return { suites, failures };
}

const integer = n => Number.isSafeInteger(n) && n >= 0;
const vector = (v, n) => Array.isArray(v) && v.length === n && v.every(integer);
const rectangle = r => Array.isArray(r) && r.length === 4 && r.every(Number.isSafeInteger)
  && r[0] <= r[2] && r[1] <= r[3];
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

export function validate(cases) {
  const failures = [], ids = new Set();
  for (const c of cases) {
    const require = (ok, text) => { if (!ok) failures.push(`${c.id}: ${text}`); };
    try {
      require(typeof c.id === "string" && !ids.has(c.id), "unique case id");
      ids.add(c.id);
      require(["closed", "refusal", "open-witness"].includes(c.status), "case status");
      require(["ltr", "rtl"].includes(c.direction), "direction");
      require(["development", "release"].includes(c.mode), "build mode");
      require(c.quantum === 1, "whole-pixel fixture quantum");
      const nodes = new Map(), parents = new Map(), directions = new Map();
      function visit(n, parent, inherited = c.direction) {
        require(typeof n.id === "string" && !nodes.has(n.id), "unique node id");
        require(typeof n.kind === "string" && n.props && !Array.isArray(n.props), "node kind and props");
        require(Array.isArray(n.children), "children array, including on a leaf");
        nodes.set(n.id, n);
        const direction = n.props.direction ?? inherited;
        require(["ltr", "rtl"].includes(direction), `node direction ${n.id}`);
        directions.set(n.id, direction);
        if (parent) parents.set(n.id, parent);
        for (const child of n.children) visit(child, n.id, direction);
      }
      visit(c.tree);
      require(Array.isArray(c.css) && (c.css.length > 0 || typeof c.css_refusal === "string"), "CSS candidates or named refusal");
      for (const candidate of c.css) {
        require(typeof candidate.id === "string", "CSS candidate id");
        for (const id of nodes.keys()) require(typeof candidate.nodes[id] === "string", `CSS node ${id}`);
      }
      const boxes = c.expected.boxes;
      const get = id => {
        const b = boxes[id];
        require(nodes.has(id) && Array.isArray(b) && b.length === 4
          && b.every(Number.isSafeInteger) && b.slice(2).every(integer),
        `box ${id} exists and has whole nonnegative pixels for sizes and signed offsets`);
        return boxes[id];
      };
      for (const id of Object.keys(boxes)) get(id);
      const range = c.offer.cross;
      require(["inline", "block"].includes(c.offer.axis) && integer(c.offer.definite), "definite offer");
      require(integer(range.lower) && (range.upper === null || integer(range.upper)), "cross range");
      if (c.status === "refusal") {
        require(typeof c.error === "string" && Object.keys(boxes).length === 0, "refusal has error and no placed boxes");
        continue;
      }
      require(range.upper === null || range.lower <= range.upper, "ordered cross range");
      if (c.status === "open-witness") require(c.decision && Object.keys(c.candidates || c.candidate_minimums).length >= 2, "open decision has alternatives");
      const root = get(c.tree.id), axis = c.offer.axis === "inline" ? 0 : 1;
      require(root[0] === 0 && root[1] === 0, "root origin");
      require(root[axis + 2] === c.offer.definite, "authoritative root assignment");
      require(root[3 - axis] >= range.lower && (range.upper === null || root[3 - axis] <= range.upper), "root cross range");
      const omitted = new Set(c.unmeasured || []);
      for (const id of nodes.keys()) require((id in boxes) !== omitted.has(id), `node ${id} is measured or explicitly unmeasured`);
      for (const id of omitted) require(nodes.has(id), `unmeasured node ${id} exists`);
      for (const { parent, child, axes } of c.assert.inside || []) {
        const p = get(parent), b = get(child);
        require(parents.get(child) === parent && axes.length > 0, "inside names an immediate child and axes");
        for (const a of axes) require([0, 1].includes(a) && b[a] >= 0
          && b[a] + b[a + 2] <= p[a + 2], `inside ${child} axis ${a}`);
      }
      for (const p of c.assert.partition || []) {
        const parent = get(p.parent), a = p.axis;
        require([0, 1].includes(a) && [p.gap, p.start, p.end].every(integer), "partition axis and edges");
        let at = p.start;
        const unique = new Set();
        for (const id of p.children) {
          const b = get(id);
          require(!unique.has(id) && parents.get(id) === p.parent, "partition contains distinct immediate children");
          unique.add(id);
          require(b[a] === at, `partition ${id} begins at ${at}`);
          at += b[a + 2] + p.gap;
        }
        const total = at - (p.children.length ? p.gap : 0) + p.end;
        require(total === (p.span ?? parent[a + 2]), `partition sum ${total}`);
      }
      for (const { a, b, axis: ax } of c.assert.separate || []) {
        const x = get(a), y = get(b);
        require(parents.get(a) === parents.get(b) && [0, 1].includes(ax), "separation names siblings and axis");
        require(x[ax] + x[ax + 2] <= y[ax], `non-overlap ${a} before ${b}`);
      }
      for (const { parent, size, end_edges } of c.assert.extent || []) {
        const p = get(parent), children = nodes.get(parent).children.filter(n => n.id in boxes);
        require(vector(size, 2) && vector(end_edges, 2), "extent and edge sizes");
        for (const a of [0, 1]) {
          const extent = Math.max(p[a + 2], ...children.map(n => boxes[n.id][a] + boxes[n.id][a + 2] + end_edges[a]));
          require(extent === size[a], `extent ${parent} axis ${a}: ${extent}`);
        }
      }
      for (const [id, physical] of Object.entries(c.expected.physical || {})) {
        const b = get(id), p = get(parents.get(id));
        const want = [directions.get(parents.get(id)) === "rtl" ? p[2] - b[0] - b[2] : b[0], b[1], b[2], b[3]];
        require(same(physical, want), `physical mapping ${id}`);
      }
      for (const [id, axes] of Object.entries(c.expected.answers || {})) {
        require(nodes.has(id), `intrinsic node ${id}`);
        for (const [ax, q] of Object.entries(axes)) {
          require(["inline", "block"].includes(ax) && (q.cross === null || integer(q.cross)), "intrinsic axis and cross");
          require(integer(q.minimum) && integer(q.ideal) && (q.maximum === null || integer(q.maximum)), "intrinsic values");
          require(q.minimum <= q.ideal && (q.maximum === null || q.ideal <= q.maximum), `intrinsic ordering ${id}`);
        }
      }
      for (const [id, baseline] of Object.entries(c.baselines || {})) {
        const b = get(id);
        require(Array.isArray(baseline) && baseline.length === 3 && baseline.slice(0, 2).every(integer), `baseline values ${id}`);
        require(baseline[0] <= baseline[1] && baseline[1] <= b[3], `baseline inside ${id}`);
        require(["real", "synthesized"].includes(baseline[2]), `baseline donor ${id}`);
      }
      for (const [id, metrics] of Object.entries(c.baseline_metrics || {})) {
        get(id);
        for (const key of ["first", "last"]) {
          require(Number.isSafeInteger(metrics[key].distance)
            && ["real", "synthesized"].includes(metrics[key].source), `baseline metric ${id} ${key}`);
        }
      }
      for (const query of c.queries || []) {
        require(nodes.has(query.node) && integer(query.inline) && vector(query.size, 2), "evaluation query inputs and size");
        require(["minimum", "ideal", "maximum"].includes(query.block)
          && ["intrinsic", "offered"].includes(query.selection), "evaluation query kind");
        require(query.measurements === 0, "nonpublishing query");
      }
      for (const group of c.assert.baseline_extent || []) {
        const index = group.metric === "first" ? 0 : 1;
        require(["first", "last"].includes(group.metric) && group.children.length > 0, "baseline extent group");
        const baseline = Math.max(...group.children.map(id => c.baselines[id][index]));
        const height = Math.max(...group.children.map(id => baseline + get(id)[3] - c.baselines[id][index]));
        require(height === group.height, `baseline extent ${group.parent}: ${height}`);
        const answer = c.expected.answers?.[group.parent]?.block;
        require(answer?.cross === group.cross && answer?.[group.kind] === height, `baseline extent intrinsic ${group.parent}`);
      }
      for (const [id, { axis: ax, range: [lo, hi] }] of Object.entries(c.child_ranges || {})) {
        const b = get(id), dim = ax === "inline" ? 2 : 3;
        require(["inline", "block"].includes(ax) && integer(lo) && (hi === null || integer(hi)), "child cross range values");
        require(b[dim] >= lo && (hi === null || b[dim] <= hi), `child cross range ${id}`);
      }
      if (c.bridge_lines) {
        const { physical, snapped } = c.bridge_lines;
        require(Array.isArray(physical) && physical.every(Number.isFinite)
          && same(snapped, physical.map(Math.floor)), "shared grid lines round down once");
      }
      const visible = c.expected.visible_overflow || {}, scrollable = c.expected.scrollable || {};
      for (const [id, rect] of [...Object.entries(visible), ...Object.entries(scrollable)]) {
        get(id);
        require(rectangle(rect), `signed overflow rectangle ${id}`);
      }
      for (const id of c.assert.overflow_union || []) {
        const p = get(id), rtl = directions.get(id) === "rtl";
        const union = [0, 0, p[2], p[3]];
        for (const child of nodes.get(id).children.filter(n => n.id in boxes)) {
          const b = get(child.id), r = visible[child.id] || [0, 0, b[2], b[3]];
          let left = r[0], right = r[2];
          if (directions.get(child.id) === "rtl") [left, right] = [b[2] - right, b[2] - left];
          const origin = rtl ? p[2] - b[0] - b[2] : b[0];
          left += origin; right += origin;
          if (rtl) [left, right] = [p[2] - right, p[2] - left];
          union[0] = Math.min(union[0], left);
          union[1] = Math.min(union[1], b[1] + r[1]);
          union[2] = Math.max(union[2], right);
          union[3] = Math.max(union[3], b[1] + r[3]);
        }
        if (nodes.get(id).kind === "scroll") {
          require(same(visible[id], [0, 0, p[2], p[3]]), `clipped visible overflow ${id}`);
          require(same(scrollable[id], union), `scrollable union ${id}`);
          const a = nodes.get(id).props.axis === "inline" ? 0 : 1;
          require(same(c.scroll_range, [Math.min(0, union[a]), Math.max(0, union[a + 2] - p[a + 2])]), "scroll interval");
        } else require(same(visible[id], union), `overflow union ${id}`);
      }
      const settled = new Set();
      let pass, local = new Set(), computations = 0;
      const provisionalKeys = new Set();
      for (const event of c.cache_sequence || []) {
        if (pass !== event.pass) { pass = event.pass; local = new Set(); }
        const key = JSON.stringify(Object.keys(event.key).sort().map(k => [k, event.key[k]]));
        const localHit = local.has(key), settledHit = !localHit && settled.has(key);
        require(!(provisionalKeys.has(key) && !event.provisional), "cache revision must change on settlement");
        if (!localHit && !settledHit) computations++;
        require(event.local_hit === localHit && event.settled_hit === settledHit
          && event.computations === computations, "cache sequence hits and computations");
        local.add(key);
        if (event.provisional) provisionalKeys.add(key); else settled.add(key);
      }
    } catch (e) {
      failures.push(`${c.id}: malformed fixture: ${e.message}`);
    }
  }
  return failures;
}
