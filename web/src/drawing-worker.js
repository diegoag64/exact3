let wasm;
onmessage = async ({data}) => {
    if (typeof data[0] !== 'number') {
        try {
            const [module,layout] = data;
            wasm = drawingExports(await WebAssembly.instantiate(module, {}), layout);
            postMessage(true);
        } catch (error) {
            postMessage(String(error.message));
            close();
        }
        return;
    }
    const [generation, version, input] = data;
    try {
        const reply = runDrawing(wasm,input);
        postMessage([generation,version,reply],[reply]);
    } catch (error) {
        postMessage([generation,version,String(error.message)]);
    }
};
