const drawEncoder = new TextEncoder();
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
    function boolean(at, b) {
        if (typeof b !== 'boolean') throw drawingShapeError('drawer boolean needs true or false');
        view.setUint32(at,+b,true);
    }
    function span(at, start, length) {
        view.setUint32(at,start,true);
        view.setUint32(at+4,length,true);
    }
    function text(at, s) {
        if (typeof s !== 'string') throw drawingShapeError('drawer string needs text');
        if (s.length > limit-end) throw new DrawingValueError('drawer arguments exceed 1 MiB');
        const bytes = drawEncoder.encode(s);
        const start = reserve((bytes.length+7)&~7);
        new Uint8Array(buffer,start,bytes.length).set(bytes);
        span(at,start,bytes.length);
    }
    function list(at, rows, size, writeRow) {
        if (!Array.isArray(rows)) throw drawingShapeError('drawer list needs an array');
        const start = reserve(rows.length*size);
        span(at,start,rows.length);
        for (let i = 0; i < rows.length; i++) writeRow(start+i*size,rows[i]);
    }
    function record(row, length) {
        if (!Array.isArray(row) || row.length !== length)
            throw drawingShapeError('drawer record differs from its declared field count');
    }
    reserve(fixed);
    write(number,text,boolean,list,record);
    return buffer.slice(0,end);
}
