export default function installDrawing(r,load) {
    const drawCanvases = new Map(), drawBoxes = new Map(), drawModules = new Map();
    let drawGeneration = 0, drawResolution, drawStopped = false;
    const drawSame = (a,b) => Object.is(a,b) || Array.isArray(a) && Array.isArray(b)
        && a.length === b.length && a.every((v,i) => drawSame(v,b[i]));

    function readDrawing(buffer) {
        if (typeof buffer === 'string') throw Error(buffer);
        if (buffer.byteLength % 40 || buffer.byteLength > 120) throw Error('invalid rectangle reply');
        const view = new DataView(buffer), commands = [];
        for (let at = 0; at < buffer.byteLength; at += 40) {
            const fill = view.getUint32(at+36,true);
            const args = Array.from({length:4},(_,i) => view.getFloat64(at+8*i,true));
            if (fill > 1 || !args.every(Number.isFinite)) throw Error('invalid rectangle command');
            commands.push([fill,view.getUint32(at+32,true),args]);
        }
        return commands;
    }

    function drawAttached(record) {
        return !drawStopped && r.contains(record.canvas);
    }

    function drawDeliver(generation,version,reply) {
        const record = drawCanvases.get(generation);
        if (!record?.busy || record.sent!==version) return;
        record.busy = false;
        if (!record.failed && drawAttached(record)&&record.version===version) {
            try {
                const commands = readDrawing(reply);
                const {canvas,box,scale} = record;
                const width = Math.round(box.width*scale), height = Math.round(box.height*scale);
                const ctx = canvas.getContext('2d');
                if (!ctx) throw Error('Canvas 2D is unavailable');
                if (canvas.width !== width) canvas.width = width;
                if (canvas.height !== height) canvas.height = height;
                ctx.setTransform(scale,0,0,scale,0,0);
                for (const [fill,rgba,args] of commands) {
                    if (fill) {
                        ctx.fillStyle = '#' + rgba.toString(16).padStart(8,'0');
                        ctx.fillRect(...args);
                    } else ctx.clearRect(...args);
                }
            } catch (error) { drawFailRecord(record,error); }
        }
        requestDrawing(record);
    }

    function drawFailRecord(record,error) {
        record.failed = true;
        console.error('Canvas 2D ' + record.name + ': ' + error.message);
    }

    function drawModule(index) {
        if (drawModules.has(index)) return drawModules.get(index);
        const [name,[layout]] = drawLayouts[index];
        const state = {transport:null,ready:false,failed:false};
        drawModules.set(index,state);
        const fail = message => {
            if (state.failed || drawStopped) return;
            state.failed = true;
            state.transport?.close();
            console.error('Canvas 2D ' + name + ': ' + message + '; reload to retry');
        };
        try {
            const module = load(index).then(result => {
                if (typeof result === 'number') throw Error('drawer fetch returned HTTP ' + result);
                if (typeof result === 'string') throw Error(result);
                return result;
            });
            state.transport = openDrawing(module,layout,() => {
                state.ready = true;
                for (const record of drawCanvases.values()) {
                    if (record.index === index) requestDrawing(record);
                }
            },drawDeliver,fail);
        } catch (error) { fail(error.message); }
        return state;
    }

    function requestDrawing(record) {
        if (!drawAttached(record) || record.failed || record.busy || !record.box ||
            record.sent===record.version || record.box.width<=0 || record.box.height<=0) return;
        const state = drawModule(record.index);
        if (!state.ready || state.failed) return;
        try {
            const {args,box,scale} = record;
            const input = drawLayouts[record.index][1][1](args,box,scale);
            record.busy = true;
            record.sent = record.version;
            state.transport.submit(record.generation,record.version,input);
        } catch (error) { drawFailRecord(record,error); }
    }

    function drawSize(record,box,scale) {
        if (record.box && ['x','y','width','height'].every(k => record.box[k] === box[k]) &&
            record.scale === scale) return;
        const width = Math.round(box.width*scale), height = Math.round(box.height*scale);
        if (width > 8192 || height > 8192 || width*height > 16777216) {
            drawFailRecord(record,Error('backing store exceeds the canvas ceiling'));
            return;
        }
        record.box = box;
        record.scale = scale;
        const style = record.canvas.style;
        style.left = box.x+'px'; style.top = box.y+'px';
        style.width = box.width+'px'; style.height = box.height+'px';
        record.version++;
        requestDrawing(record);
    }

    const drawObserver = new ResizeObserver(entries => {
        for (const {target,contentRect} of entries) {
            const record = drawBoxes.get(target);
            if (record && drawAttached(record)) drawSize(record,contentRect,devicePixelRatio);
        }
    });
    function watchDrawResolution() {
        drawResolution = matchMedia('(resolution: '+devicePixelRatio+'dppx)');
        drawResolution.addEventListener('change',drawResolutionChanged,{once:true});
    }
    function drawResolutionChanged() {
        for (const record of drawCanvases.values()) {
            if (record.box && drawAttached(record)) drawSize(record,record.box,devicePixelRatio);
        }
        watchDrawResolution();
    }

    function commitDrawing(parent,canvas,[index,args]) {
        let record = drawBoxes.get(parent);
        if (!record || record.canvas !== canvas) {
            if (record) drawCanvases.delete(record.generation);
            canvas.style.cssText = drawingStyle;
            canvas.setAttribute('aria-hidden','true');
            canvas.hidden = false;
            record = {canvas,index,name:drawLayouts[index][0],generation:++drawGeneration,version:0};
            drawCanvases.set(record.generation,record);
            drawBoxes.set(parent,record);
            drawObserver.observe(parent);
            if (!drawResolution) watchDrawResolution();
        }
        if (drawSame(record.args,args)) return;
        record.args = args;
        record.version++;
        // A fresh child is attached at the end of the patch. The observer
        // supplies its first box.
        requestDrawing(record);
    }

    function retireDrawings() {
        for (const [box,record] of drawBoxes) {
            if (drawAttached(record)) continue;
            drawObserver.unobserve(box);
            drawBoxes.delete(box);
            drawCanvases.delete(record.generation);
        }
    }
    addEventListener('pagehide',event => {
        if (event.persisted) return;
        drawStopped = true;
        drawObserver.disconnect();
        drawResolution?.removeEventListener('change',drawResolutionChanged);
        for (const {transport} of drawModules.values()) transport?.close();
        drawBoxes.clear();
        drawCanvases.clear();
    });
    return rows => {
        let attached = 0;
        for (const [canvas,args] of rows) {
            if (!r.contains(canvas)) continue;
            commitDrawing(canvas.parentElement,canvas,args);
            attached++;
        }
        if (attached < drawBoxes.size) retireDrawings();
    };
}
