// Both directions walk their input once, through operations captured before
// application code runs.
// apply(f, receiver, list) as Reflect.apply, bound before application code runs.
const apply = Function.prototype.call.bind(Function.prototype.apply);
const iterate = String.prototype[Symbol.iterator];
const step = Object.getPrototypeOf(""[Symbol.iterator]()).next;
const codePointAt = String.prototype.codePointAt;
const fromCharCode = String.fromCharCode;
const join = Array.prototype.join;
const slice = Uint8Array.prototype.slice;

class TextEncoder {
    get encoding() { return "utf-8"; }
    encode(value = "") {
        const text = String(value);
        const bytes = new Uint8Array(text.length * 3);
        let n = 0;
        const scalars = apply(iterate, text, []);
        for (let item = apply(step, scalars, []); !item.done; item = apply(step, scalars, [])) {
            let point = apply(codePointAt, item.value, [0]);
            if (point >= 0xd800 && point <= 0xdfff) point = 0xfffd;
            if (point < 0x80) {
                bytes[n++] = point;
            } else if (point < 0x800) {
                bytes[n++] = 0xc0 | point >> 6;
                bytes[n++] = 0x80 | point & 63;
            } else if (point < 0x10000) {
                bytes[n++] = 0xe0 | point >> 12;
                bytes[n++] = 0x80 | point >> 6 & 63;
                bytes[n++] = 0x80 | point & 63;
            } else {
                bytes[n++] = 0xf0 | point >> 18;
                bytes[n++] = 0x80 | point >> 12 & 63;
                bytes[n++] = 0x80 | point >> 6 & 63;
                bytes[n++] = 0x80 | point & 63;
            }
        }
        return apply(slice, bytes, [0, n]);
    }
}

const LABELS = ["unicode-1-1-utf-8", "unicode11utf8", "unicode20utf8", "utf-8", "utf8", "x-unicode20utf8"];

class TextDecoder {
    #fatal;
    #ignoreBOM;
    constructor(label = "utf-8", options = {}) {
        const name = String(label).replace(/^[\t\n\f\r ]+|[\t\n\f\r ]+$/g, "").toLowerCase();
        if (!LABELS.includes(name)) throw new RangeError("TextDecoder decodes UTF-8; " + name + " is not offered");
        options = options ?? {};
        this.#fatal = Boolean(options.fatal);
        this.#ignoreBOM = Boolean(options.ignoreBOM);
    }
    get encoding() { return "utf-8"; }
    get fatal() { return this.#fatal; }
    get ignoreBOM() { return this.#ignoreBOM; }
    decode(input = undefined, options = {}) {
        if ((options ?? {}).stream) throw new TypeError("TextDecoder streaming is not offered; decode a complete buffer");
        let bytes;
        if (input === undefined) bytes = new Uint8Array(0);
        else if (input instanceof ArrayBuffer) bytes = new Uint8Array(input);
        else if (ArrayBuffer.isView(input)) bytes = new Uint8Array(input.buffer, input.byteOffset, input.byteLength);
        else throw new TypeError("TextDecoder requires a byte buffer");
        const text = [];
        let units = 0;
        let first = true;
        for (let i = 0; i < bytes.length;) {
            const start = bytes[i++];
            let point = start;
            const width = start < 0x80 ? 0 : start >= 0xc2 && start <= 0xdf ? 1 :
                start >= 0xe0 && start <= 0xef ? 2 : start >= 0xf0 && start <= 0xf4 ? 3 : -1;
            let valid = width >= 0;
            if (width > 0) {
                point &= 0x7f >> width + 1;
                for (let n = 0; n < width; ++n) {
                    const next = bytes[i];
                    const low = n === 0 && start === 0xe0 ? 0xa0 : n === 0 && start === 0xf0 ? 0x90 : 0x80;
                    const high = n === 0 && start === 0xed ? 0x9f : n === 0 && start === 0xf4 ? 0x8f : 0xbf;
                    if (next === undefined || next < low || next > high) { valid = false; break; }
                    point = point << 6 | next & 63;
                    ++i;
                }
            }
            if (!valid) {
                if (this.#fatal) throw new TypeError("The encoded data was not valid UTF-8");
                point = 0xfffd;
            }
            if (!first || this.#ignoreBOM || point !== 0xfeff) {
                text[units++] = point < 0x10000 ? apply(fromCharCode, undefined, [point]) :
                    apply(fromCharCode, undefined, [0xd7c0 + (point >> 10), 0xdc00 | point & 0x3ff]);
            }
            first = false;
        }
        return apply(join, text, [""]);
    }
}

globalThis.TextEncoder = TextEncoder;
globalThis.TextDecoder = TextDecoder;
