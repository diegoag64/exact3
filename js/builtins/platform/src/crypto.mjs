// Take draws from the realm's recorded stream before application code can replace Math.random.
const random = Math.random;
const floor = Math.floor;
const bytes = Uint8Array;
const isView = ArrayBuffer.isView;
const proto = Object.getPrototypeOf(Uint8Array.prototype);
const getter = name => Function.prototype.call.bind(Object.getOwnPropertyDescriptor(proto, name).get);
const tag = getter(Symbol.toStringTag), length = getter("byteLength");
const offset = getter("byteOffset"), buffer = getter("buffer");

function getRandomValues(array) {
    if (!isView(array)) throw new TypeError("getRandomValues requires an integer typed array");
    const kind = tag(array);
    if (kind !== "Uint8Array" && kind !== "Int8Array" && kind !== "Uint8ClampedArray" &&
        kind !== "Uint16Array" && kind !== "Int16Array" && kind !== "Uint32Array" &&
        kind !== "Int32Array" && kind !== "BigUint64Array" && kind !== "BigInt64Array") {
        throw new TypeError("getRandomValues requires an integer typed array");
    }
    const n = length(array);
    if (n > 65536) throw new RangeError("getRandomValues accepts at most 65536 bytes");
    const view = new bytes(buffer(array), offset(array), n);
    for (let i = 0; i < n;) {
        let word = floor(random() * 4294967296);
        for (let j = 0; j < 4 && i < n; ++j) {
            view[i++] = word & 255;
            word >>>= 8;
        }
    }
    return array;
}
function randomUUID() {
    const value = getRandomValues(new bytes(16));
    value[6] = value[6] & 15 | 64;
    value[8] = value[8] & 63 | 128;
    const hex = "0123456789abcdef";
    let result = "";
    for (let i = 0; i < value.length; i++) {
        if (i === 4 || i === 6 || i === 8 || i === 10) result += "-";
        result += hex[value[i] >> 4] + hex[value[i] & 15];
    }
    return result;
}
globalThis.crypto = {getRandomValues, randomUUID};
