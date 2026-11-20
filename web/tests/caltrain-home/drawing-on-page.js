function openDrawing(module,layout,ready,deliver,fail) {
    let wasm, closed = false;
    (async () => {
        try {
            wasm = drawingExports(await WebAssembly.instantiate(await module, {}), layout);
            if (!closed) ready();
        } catch (error) {
            if (!closed) fail(error.message);
        }
    })();
    return {
        submit(generation,version,input) {
            let reply;
            try { reply = runDrawing(wasm,input); }
            catch (error) { reply = String(error.message); }
            deliver(generation,version,reply);
        },
        close() { closed = true; },
    };
}
