const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const code = Function.prototype.call.bind(String.prototype.charCodeAt);
const char = String.fromCharCode;
const index = Function.prototype.call.bind(String.prototype.indexOf);
const string = String;
function invalid(message) {
    const error = new Error(message);
    error.name = "InvalidCharacterError";
    return error;
}

globalThis.btoa = function btoa(input) {
    if (arguments.length === 0) throw new TypeError("btoa requires an argument");
    const data = string(input);
    let result = "";
    for (let i = 0; i < data.length; i += 3) {
        const a = code(data, i), b = code(data, i + 1), c = code(data, i + 2);
        if (a > 255 || b > 255 || c > 255) throw invalid("btoa requires byte characters");
        result += alphabet[a >> 2] + alphabet[(a & 3) << 4 | b >> 4];
        result += i + 1 < data.length ? alphabet[(b & 15) << 2 | c >> 6] : "=";
        result += i + 2 < data.length ? alphabet[c & 63] : "=";
    }
    return result;
};
globalThis.atob = function atob(input) {
    if (arguments.length === 0) throw new TypeError("atob requires an argument");
    const text = string(input);
    let clean = "";
    for (let i = 0; i < text.length; ++i) {
        if (index(" \t\r\n\f", text[i]) < 0) clean += text[i];
    }
    let end = clean.length;
    if (end % 4 === 0 && clean[end - 1] === "=") {
        --end;
        if (clean[end - 1] === "=") --end;
    }
    let output = "", bits = 0, count = 0;
    if (end % 4 === 1) throw invalid("Invalid base64 length");
    for (let i = 0; i < end; ++i) {
        const digit = index(alphabet, clean[i]);
        if (digit < 0) throw invalid("Invalid base64 character");
        bits = bits << 6 | digit;
        count += 6;
        if (count >= 8) {
            count -= 8;
            output += char(bits >> count & 255);
        }
    }
    return output;
};
