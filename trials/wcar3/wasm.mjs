import { decode, encode, record } from './value.mjs';

export async function open(bytes) {
  const module = await WebAssembly.compile(bytes);
  if (WebAssembly.Module.imports(module).length !== 0) throw Error('Module imports host APIs');
  const { exports } = await WebAssembly.instantiate(module);
  const invoke = exports.answer ? home(exports) : full(exports);
  return { invoke, exports };
}

function memory(exports) {
  return new Uint8Array(exports.memory.buffer);
}

function home(exports) {
  return input => {
    const request = exports.alloc(input.length);
    memory(exports).set(input, request);
    const span = exports.answer(request, input.length);
    exports.free(request, input.length);
    const ptr = Number(span & 0xffff_ffffn);
    const len = Number(span >> 32n);
    const reply = memory(exports).slice(ptr, ptr + len);
    exports.free(ptr, len);
    return reply;
  };
}

// Adapt the checked-in native ABI only for the full module comparison.
// The worker message still carries the plan Value record.
function full(exports) {
  if (exports.exact_logic_abi() !== 12) throw Error('Expected logic ABI 12');
  const session = exports.exact_logic_create();
  return input => {
    const { fields: [source, args] } = decode(input);
    const name = new TextEncoder().encode(source);
    const argsBytes = encode(args);
    const header = 9 + name.length;
    const request = new Uint8Array(header + argsBytes.length + 14);
    const view = new DataView(request.buffer);
    view.setUint32(0, 12, true);
    view.setUint8(4, 3);
    view.setUint32(5, name.length, true);
    request.set(name, 9);
    request.set(argsBytes, header);
    // The suffix is target, grants, store, socket kind, sockets.
    const ptr = exports.exact_logic_alloc(request.length);
    memory(exports).set(request, ptr);
    const status = exports.exact_logic_call(session, ptr, request.length);
    exports.exact_logic_dealloc(ptr, request.length);
    if (status !== 0) throw Error('Full module rejected ABI request');
    const output = exports.exact_logic_output(session);
    const len = exports.exact_logic_output_len(session);
    const reply = memory(exports).slice(output, output + len);
    const prefix = [12, 0, 0, 0, 2, ...Array(22).fill(0), 0];
    if (prefix.some((byte, i) => reply[i] !== byte)) throw Error('Expected a pure immediate full-module reply');
    return encode(record(true, decode(reply.subarray(prefix.length))));
  };
}
