function schedule(id, delay) {}
function cancel(id) {}

// Captured before application code runs, so replacing a prototype method
// cannot reach the timers' bookkeeping.
// apply(f, receiver, list) as Reflect.apply, bound before application code runs.
const apply = Function.prototype.call.bind(Function.prototype.apply);
const then = Promise.prototype.then;
const has = Set.prototype.has;
const add = Set.prototype.add;
const remove = Set.prototype.delete;
const scheduled = new Set();
let next = 0;

globalThis.setTimeout = function setTimeout(callback, delay = 0, ...args) {
    if (typeof callback !== "function") throw new TypeError("setTimeout takes a function; code strings are not compiled");
    let milliseconds = Number(delay) | 0;
    if (milliseconds < 0) milliseconds = 0;
    if (next === Number.MAX_SAFE_INTEGER) throw new RangeError("Timer identities exhausted");
    const id = next + 1;
    const pending = schedule(id, milliseconds);
    next = id;
    apply(add, scheduled, [id]);
    apply(then, pending, [fired => {
        if (apply(remove, scheduled, [id]) && fired) apply(callback, undefined, args);
    }, () => { apply(remove, scheduled, [id]); }]);
    return id;
};

globalThis.clearTimeout = function clearTimeout(id = 0) {
    const key = Number(id) | 0;
    if (!apply(has, scheduled, [key])) return;
    cancel(key);
    apply(remove, scheduled, [key]);
};
