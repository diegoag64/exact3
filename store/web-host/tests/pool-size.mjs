// The pool's size as the module beside this file states it: its `pool` export, which is
// `FILES` in `pool.rs`, read as the worker reads it. Stand-ins can supply other counts.
export async function poolFiles() {
  const module = await WebAssembly.compileStreaming(fetch(new URL('../store.wasm', import.meta.url)));
  const host = Object.fromEntries(WebAssembly.Module.imports(module).map(({name}) => [name, () => 0]));
  return (await WebAssembly.instantiate(module, {host})).exports.pool();
}

// The charge for a byte in a store whose files hold so many bytes, as the development
// module beside the tests states it: its `rate` export, which is `rate` in `debt.rs`. A
// release has no such export, and no test keeps the constants.
export async function builtRate() {
  const module = await WebAssembly.compileStreaming(fetch(new URL('/dev/store.wasm', import.meta.url)));
  const host = Object.fromEntries(WebAssembly.Module.imports(module).map(({name}) => [name, () => 0]));
  const {rate} = (await WebAssembly.instantiate(module, {host})).exports;
  if (!rate) throw Error('the development store.wasm has no rate export');
  return size => Number(rate(BigInt(size)));
}
