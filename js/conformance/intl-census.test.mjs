import assert from "node:assert/strict";
import { test } from "node:test";
import vm from "node:vm";
import { installIntlRecorder } from "./intl-census.mjs";

function collect(install) {
  const context = vm.createContext({});
  let phase = "load";
  const events = [];
  install?.(context, event => events.push([phase, event.api, event.verb, structuredClone(event)]));
  vm.runInContext("const D = Intl.DateTimeFormat; const support = D.supportedLocalesOf", context);
  phase = "operation";
  const result = vm.runInContext(`
    const formatter = new D('en', { timeZone: 'UTC' });
    const format = formatter.format;
    JSON.stringify([format(0), support(['en']), formatter.formatToParts(0).length]);
  `, context);
  return { result, events };
}

function check({ events }) {
  const find = (phase, api, verb) => {
    const row = events.find(event => event[0] === phase && event[1] === api && event[2] === verb);
    assert.ok(row, `missing ${phase} ${api} ${verb}`);
    return row[3];
  };
  find("load", "Intl.DateTimeFormat", "read");
  find("load", "Intl.DateTimeFormat.supportedLocalesOf", "read");
  assert.deepEqual(find("operation", "Intl.DateTimeFormat", "construct").args,
    ["en", { timeZone: "UTC" }]);
  assert.equal(find("operation", "Intl.DateTimeFormat.prototype.format", "read").result, "function");
  assert.equal(find("operation", "Intl.DateTimeFormat.prototype.format", "call").result, "string");
  assert.deepEqual(find("operation", "Intl.DateTimeFormat.supportedLocalesOf", "call").result,
    { array: ["string"], length: 1 });
  assert.deepEqual(find("operation", "Intl.DateTimeFormat.prototype.formatToParts", "call").result,
    { array: [{ record: [["type", "string"], ["value", "string"]] }], length: 5 });
}

test("the recorder observes reads and calls without changing the reference answer", () => {
  const control = collect();
  const observed = collect((context, emit) => vm.runInContext(`(${installIntlRecorder})`, context)(emit));
  assert.equal(observed.result, control.result);
  check(observed);
  assert.throws(() => check(control), /missing load Intl.DateTimeFormat read/);
});
