// The URL Standard's parser for the special schemes http, https, ws and wss.
// Any other scheme, an internationalized or IPv6 host, or a host spelled as
// a number other than dotted decimal is refused by name.
const DEFAULT_PORT = { "http:": "80", "https:": "443", "ws:": "80", "wss:": "443" };
// Printable ASCII escaped in each component, beside controls, space and
// everything past U+007E. Every helper builds its result in one pass.
const PATH = "\"#<>?`{}";
const QUERY = "\"#<>'";
const FRAGMENT = "\"<>`";
const USERINFO = "\"#<>?`{}/:;=@[\\]^|";

function utf8(point, out) {
    if (point < 0x80) out.push(point);
    else if (point < 0x800) out.push(0xc0 | point >> 6, 0x80 | point & 63);
    else if (point < 0x10000) out.push(0xe0 | point >> 12, 0x80 | point >> 6 & 63, 0x80 | point & 63);
    else out.push(0xf0 | point >> 18, 0x80 | point >> 12 & 63, 0x80 | point >> 6 & 63, 0x80 | point & 63);
}

function hex(byte) { return "%" + (byte < 16 ? "0" : "") + byte.toString(16).toUpperCase(); }

function escape(text, set) {
    const out = [];
    for (const ch of text) {
        const value = point(ch);
        if (value > 0x20 && value < 0x7f && !set.includes(ch)) out.push(ch);
        else bytesOf(value, out);
    }
    return out.join("");
}

function bytesOf(value, out) {
    const bytes = [];
    utf8(value, bytes);
    for (const byte of bytes) out.push(hex(byte));
}

function point(ch) {
    const value = ch.codePointAt(0);
    return value >= 0xd800 && value <= 0xdfff ? 0xfffd : value;
}

function unescapeBytes(text) {
    const bytes = [];
    for (const part of text.split(/(%[0-9a-fA-F]{2})/)) {
        if (/^%[0-9a-fA-F]{2}$/.test(part)) bytes.push(parseInt(part.slice(1), 16));
        else for (const ch of part) utf8(point(ch), bytes);
    }
    return bytes;
}

// UTF-8 decode with replacement of each maximal invalid subpart.
function decodeBytes(bytes) {
    const out = [];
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
        out.push(String.fromCodePoint(valid ? point : 0xfffd));
    }
    return out.join("");
}

function host(text) {
    if (text.startsWith("[")) throw new TypeError("IPv6 URL hosts are not offered");
    const name = decodeBytes(unescapeBytes(text)).toLowerCase();
    if (/[^\x00-\x7f]/.test(name) || /(^|\.)xn--/.test(name)) throw new TypeError("Internationalized URL hosts are not offered");
    if (name === "" || /[\x00-\x20#%/:<>?@[\\\]^|\x7f]/.test(name)) throw new TypeError("Invalid URL host");
    const labels = name.endsWith(".") ? name.slice(0, -1).split(".") : name.split(".");
    if (/^(0x[0-9a-f]*|[0-9]+)$/.test(labels[labels.length - 1])) {
        const dotted = labels.length === 4 && labels.every(label => /^(0|[1-9][0-9]{0,2})$/.test(label) && Number(label) < 256);
        if (!dotted || name.endsWith(".")) throw new TypeError("Numeric URL hosts other than dotted decimal are not offered");
    }
    return name;
}

function single(segment) { return segment === "." || segment.toLowerCase() === "%2e"; }
function double(segment) { return /^(\.|%2e)(\.|%2e)$/i.test(segment); }

// Appends the segments of `text` to `path`, applying dot segments.
function walk(path, text) {
    const segments = text.split(/[/\\]/);
    segments.forEach((segment, index) => {
        const last = index === segments.length - 1;
        if (double(segment)) {
            path.pop();
            if (last) path.push("");
        } else if (single(segment)) {
            if (last) path.push("");
        } else {
            path.push(escape(segment, PATH));
        }
    });
    return path;
}

function split(rest) {
    const hash = rest.indexOf("#");
    const fragment = hash < 0 ? null : rest.slice(hash + 1);
    const head = hash < 0 ? rest : rest.slice(0, hash);
    const mark = head.indexOf("?");
    return {
        before: mark < 0 ? head : head.slice(0, mark),
        query: mark < 0 ? null : escape(head.slice(mark + 1), QUERY),
        fragment: fragment === null ? null : escape(fragment, FRAGMENT),
    };
}

function authority(record, text) {
    const at = text.lastIndexOf("@");
    record.username = "";
    record.password = "";
    if (at >= 0) {
        const info = text.slice(0, at);
        const colon = info.indexOf(":");
        record.username = escape(colon < 0 ? info : info.slice(0, colon), USERINFO);
        record.password = colon < 0 ? "" : escape(info.slice(colon + 1), USERINFO);
        text = text.slice(at + 1);
    }
    const colon = text.lastIndexOf(":");
    let port = colon < 0 ? "" : text.slice(colon + 1);
    record.host = host(colon < 0 ? text : text.slice(0, colon));
    if (!/^[0-9]*$/.test(port) || (port !== "" && Number(port) > 65535)) throw new TypeError("Invalid URL port");
    port = port === "" ? "" : String(Number(port));
    record.port = port === DEFAULT_PORT[record.protocol] ? "" : port;
}

function parse(input, base) {
    const text = String(input).replace(/^[\x00-\x20]+|[\x00-\x20]+$/g, "").replace(/[\t\n\r]/g, "");
    const scheme = /^([a-z][a-z0-9+.-]*):/i.exec(text);
    const record = {};
    let rest;
    if (scheme) {
        record.protocol = scheme[1].toLowerCase() + ":";
        if (!(record.protocol in DEFAULT_PORT)) throw new TypeError("URL offers the schemes http, https, ws and wss");
        rest = text.slice(scheme[0].length);
        if (base === undefined || base.protocol !== record.protocol || /^[/\\]{2}/.test(rest)) {
            rest = rest.replace(/^[/\\]*/, "");
            const end = rest.search(/[/\\?#]/);
            authority(record, end < 0 ? rest : rest.slice(0, end));
            rest = end < 0 ? "" : rest.slice(end);
            const parts = split(rest);
            record.path = walk([], parts.before.replace(/^[/\\]/, ""));
            record.query = parts.query;
            record.fragment = parts.fragment;
            return record;
        }
    } else {
        if (base === undefined) throw new TypeError("Invalid URL: a relative reference needs a base");
        record.protocol = base.protocol;
        rest = text;
    }
    if (/^[/\\]{2}/.test(rest)) return parse(record.protocol + rest);
    Object.assign(record, { username: base.username, password: base.password, host: base.host, port: base.port });
    const parts = split(rest);
    record.fragment = parts.fragment;
    if (/^[/\\]/.test(parts.before)) {
        record.path = walk([], parts.before.slice(1));
        record.query = parts.query;
    } else if (parts.before === "") {
        record.path = [...base.path];
        record.query = parts.query === null ? base.query : parts.query;
    } else {
        record.path = walk(base.path.slice(0, -1), parts.before);
        record.query = parts.query;
    }
    return record;
}

function formEncode(text) {
    const out = [];
    for (const ch of text) {
        const value = point(ch);
        const plain = (value >= 0x30 && value <= 0x39) || (value >= 0x41 && value <= 0x5a) ||
            (value >= 0x61 && value <= 0x7a) || value === 0x2a || value === 0x2d || value === 0x2e || value === 0x5f;
        if (plain) out.push(ch);
        else if (value === 0x20) out.push("+");
        else bytesOf(value, out);
    }
    return out.join("");
}

function formDecode(text) { return decodeBytes(unescapeBytes(text.replace(/\+/g, " "))); }

function scalar(value) {
    const out = [];
    for (const ch of String(value)) out.push(point(ch) === 0xfffd ? "\ufffd" : ch);
    return out.join("");
}

let attach, reset;

class URLSearchParams {
    #pairs = [];
    #url = null;
    static {
        attach = (params, update) => { params.#url = update; };
        reset = (params, text) => { params.#parse(text); };
    }
    constructor(init = "") {
        if (init !== null && typeof init === "object" && typeof init[Symbol.iterator] === "function") {
            for (const pair of init) {
                const items = Array.from(pair);
                if (items.length !== 2) throw new TypeError("Expected a name and value pair");
                this.#pairs.push([scalar(items[0]), scalar(items[1])]);
            }
        } else if (init !== null && typeof init === "object") {
            for (const key of Object.keys(init)) this.#pairs.push([scalar(key), scalar(init[key])]);
        } else {
            this.#parse(String(init).replace(/^\?/, ""));
        }
    }
    #parse(text) {
        this.#pairs = [];
        for (const part of text.split("&")) {
            if (!part) continue;
            const index = part.indexOf("=");
            this.#pairs.push([formDecode(index < 0 ? part : part.slice(0, index)), formDecode(index < 0 ? "" : part.slice(index + 1))]);
        }
    }
    #update() { if (this.#url) this.#url(this.toString()); }
    get size() { return this.#pairs.length; }
    append(key, value) { this.#pairs.push([scalar(key), scalar(value)]); this.#update(); }
    delete(key, value = undefined) {
        key = scalar(key);
        const text = value === undefined ? undefined : scalar(value);
        this.#pairs = this.#pairs.filter(pair => pair[0] !== key || (text !== undefined && pair[1] !== text));
        this.#update();
    }
    get(key) {
        key = scalar(key);
        for (const pair of this.#pairs) if (pair[0] === key) return pair[1];
        return null;
    }
    getAll(key) {
        key = scalar(key);
        return this.#pairs.filter(pair => pair[0] === key).map(pair => pair[1]);
    }
    has(key, value = undefined) {
        key = scalar(key);
        const text = value === undefined ? undefined : scalar(value);
        return this.#pairs.some(pair => pair[0] === key && (text === undefined || pair[1] === text));
    }
    set(key, value) {
        key = scalar(key);
        const row = [key, scalar(value)];
        const pairs = [];
        let replaced = false;
        for (const pair of this.#pairs) {
            if (pair[0] !== key) pairs.push(pair);
            else if (!replaced) { pairs.push(row); replaced = true; }
        }
        if (!replaced) pairs.push(row);
        this.#pairs = pairs;
        this.#update();
    }
    sort() {
        const order = this.#pairs.map((pair, index) => [pair, index]);
        order.sort((a, b) => (a[0][0] < b[0][0] ? -1 : a[0][0] > b[0][0] ? 1 : a[1] - b[1]));
        this.#pairs = order.map(entry => entry[0]);
        this.#update();
    }
    forEach(callback, receiver = undefined) {
        for (let i = 0; i < this.#pairs.length; ++i) callback.call(receiver, this.#pairs[i][1], this.#pairs[i][0], this);
    }
    *entries() { for (let i = 0; i < this.#pairs.length; ++i) yield [this.#pairs[i][0], this.#pairs[i][1]]; }
    *keys() { for (const pair of this.entries()) yield pair[0]; }
    *values() { for (const pair of this.entries()) yield pair[1]; }
    [Symbol.iterator]() { return this.entries(); }
    toString() { return this.#pairs.map(([key, value]) => formEncode(key) + "=" + formEncode(value)).join("&"); }
}

class URL {
    #r;
    #params;
    constructor(input, base = undefined) {
        this.#r = parse(input, base === undefined ? undefined : new URL(base).#r);
        this.#params = new URLSearchParams();
        reset(this.#params, this.#r.query ?? "");
        attach(this.#params, text => { this.#r.query = text === "" ? null : text; });
    }
    static canParse(input, base = undefined) {
        try { new URL(input, base); return true; } catch { return false; }
    }
    get protocol() { return this.#r.protocol; }
    set protocol(value) {
        const scheme = String(value).replace(/:.*$/, "").toLowerCase() + ":";
        if (!(scheme in DEFAULT_PORT)) return;
        this.#r.protocol = scheme;
        if (this.#r.port === DEFAULT_PORT[scheme]) this.#r.port = "";
    }
    get username() { return this.#r.username; }
    get password() { return this.#r.password; }
    get hostname() { return this.#r.host; }
    get port() { return this.#r.port; }
    get host() { return this.#r.host + (this.#r.port ? ":" + this.#r.port : ""); }
    get origin() { return this.#r.protocol + "//" + this.host; }
    get pathname() { return "/" + this.#r.path.join("/"); }
    set pathname(value) { this.#r.path = walk([], String(value).replace(/^[/\\]/, "")); }
    get search() { return this.#r.query ? "?" + this.#r.query : ""; }
    set search(value) {
        const text = String(value).replace(/^\?/, "");
        this.#r.query = text === "" ? null : escape(text, QUERY);
        reset(this.#params, this.#r.query ?? "");
    }
    get searchParams() { return this.#params; }
    get hash() { return this.#r.fragment ? "#" + this.#r.fragment : ""; }
    set hash(value) {
        const text = String(value).replace(/^#/, "");
        this.#r.fragment = text === "" ? null : escape(text, FRAGMENT);
    }
    get href() {
        const r = this.#r;
        const user = r.username || r.password ? r.username + (r.password ? ":" + r.password : "") + "@" : "";
        return r.protocol + "//" + user + this.host + this.pathname +
            (r.query === null ? "" : "?" + r.query) + (r.fragment === null ? "" : "#" + r.fragment);
    }
    set href(value) {
        this.#r = parse(value);
        reset(this.#params, this.#r.query ?? "");
    }
    toString() { return this.href; }
    toJSON() { return this.href; }
}

globalThis.URL = URL;
globalThis.URLSearchParams = URLSearchParams;
export { URL, URLSearchParams };
