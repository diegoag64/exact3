const clock = Date.now;
let start;
function origin(ms) {
    if (start === undefined) start = ms;
    return start;
}
globalThis.performance = {
    get timeOrigin() { return origin(clock()); },
    now() {
        const ms = clock();
        return ms - origin(ms);
    }
};
