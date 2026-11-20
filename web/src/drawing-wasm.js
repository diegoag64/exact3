function drawingExports(instance, layout) {
    const wasm = instance.exports;
    if (typeof wasm.draw_run !== 'function' || typeof wasm.draw_layout !== 'function'
        || (wasm.draw_layout() >>> 0) !== layout)
        throw Error('drawer export layout differs from its manifest');
    const base = wasm.__heap_base?.value;
    if (!Number.isInteger(base) || base % 8 || base < 8 || base+120 > wasm.memory?.buffer.byteLength)
        throw Error('drawer needs aligned memory and __heap_base');
    return wasm;
}

function runDrawing(wasm, input) {
    const base = wasm.__heap_base.value, start = base+120;
    const memory = wasm.memory.buffer;
    if (input.byteLength > 1 << 20 || input.byteLength > memory.byteLength-start)
        throw Error('drawer input exceeds module memory');
    new Uint8Array(memory,base,120).fill(0);
    new Uint8Array(memory,start,input.byteLength).set(new Uint8Array(input));
    const count = wasm.draw_run(start,input.byteLength,base);
    if (count < 0 || count > 3) throw Error('drawer issued more than three rectangles');
    return wasm.memory.buffer.slice(base,base+40*count);
}
