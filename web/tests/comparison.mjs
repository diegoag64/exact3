import assert from 'node:assert/strict';
const normalized = value => JSON.parse(JSON.stringify(value, (_, v) =>
  v && typeof v === 'object' && !Array.isArray(v)
    ? Object.fromEntries(Object.entries(v).sort(([a], [b]) => a.localeCompare(b))) : v));
// Feed, saves and routes use this one record comparison in both carriers.
// A route record additionally contains url, address, historyAdded, allText,
// title, focus, scroll, requests and aborts. No field is projected away here.
export function compareFrame(actual, expected, label) {
  assert.deepEqual(normalized(actual), normalized(expected), label);
}
