function write(level, values) {}

// Each argument is written as the reference console formats a primitive.
// An object argument or a format directive is refused by name.
function text(value) {
    if ((typeof value === "object" && value !== null) || typeof value === "function") {
        throw new TypeError("console writes primitive values; an object argument is not offered");
    }
    if (typeof value === "number" && Object.is(value, -0)) return "-0";
    if (typeof value === "bigint") return String(value) + "n";
    return typeof value === "symbol" ? value.toString() : String(value);
}

function log(level, values) {
    if (values.length > 1 && typeof values[0] === "string" && /%[sdifjoOc%]/.test(values[0])) {
        throw new TypeError("console format directives are not offered");
    }
    write(level, values.map(text));
}

globalThis.console = {
    debug(...values) { log("debug", values); },
    info(...values) { log("info", values); },
    log(...values) { log("log", values); },
    warn(...values) { log("warn", values); },
    error(...values) { log("error", values); },
};
