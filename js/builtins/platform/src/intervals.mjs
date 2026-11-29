import "exact:timers";
const arm = globalThis.setTimeout;
const cancel = globalThis.clearTimeout;
const active = new Map();
const get = Function.prototype.call.bind(Map.prototype.get);
const set = Function.prototype.call.bind(Map.prototype.set);
const remove = Function.prototype.call.bind(Map.prototype.delete);

function setInterval(callback, delay = 0, ...args) {
    if (typeof callback !== "function") throw new TypeError("setInterval requires a function");
    const milliseconds = Number(delay) | 0;
    const id = arm(tick, milliseconds);
    set(active, id, id);
    function tick() {
        if (get(active, id) === undefined) return;
        try {
            callback(...args);
        } finally {
            if (get(active, id) !== undefined) set(active, id, arm(tick, milliseconds));
        }
    }
    return id;
}

function clearInterval(id = 0) {
    const key = Number(id) | 0;
    const pending = get(active, key);
    if (pending === undefined) return cancel(key);
    remove(active, key);
    cancel(pending);
}
globalThis.setInterval = setInterval;
globalThis.clearInterval = clearInterval;
globalThis.clearTimeout = clearInterval;
