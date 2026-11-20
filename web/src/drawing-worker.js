let wasm;
onmessage = async ({data}) => {
    if (!Array.isArray(data)) {
        try {
            wasm = drawingExports(await WebAssembly.instantiate(data, {}));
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
