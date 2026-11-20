class DrawingValueError extends Error {}
const drawingShapeError = message => Error(message + '; check the declared drawing layout');

function packDrawing(fixed, write) {
    const limit = 1 << 20;
    let buffer = new ArrayBuffer(256), view = new DataView(buffer), end = 0;
    function reserve(n) {
        const at = end;
        end += n;
        if (end > limit) throw new DrawingValueError('drawer arguments exceed 1 MiB');
        if (end > buffer.byteLength) {
            const larger = new Uint8Array(Math.max(end, buffer.byteLength * 2));
            larger.set(new Uint8Array(buffer));
            buffer = larger.buffer;
            view = new DataView(buffer);
        }
        return at;
    }
    function number(at, n) {
        if (typeof n !== 'number') throw drawingShapeError('drawer number needs a number');
        if (!Number.isFinite(n)) throw new DrawingValueError('drawer number needs a finite value');
        view.setFloat64(at,n,true);
    }
