// The pool's size as the module beside this file states it: its `pool` export, which is
// `FILES` in `pool.rs`, read as the worker reads it. No test keeps a count of its own.
export async function poolFiles() {
  const module = await WebAssembly.compileStreaming(fetch(new URL('../store.wasm', import.meta.url)));
  const host = Object.fromEntries(WebAssembly.Module.imports(module).map(({name}) => [name, () => 0]));
  return (await WebAssembly.instantiate(module, {host})).exports.pool();
}
