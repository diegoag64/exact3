let drawBatch=[],drawDepth=0,publishDraw=pending=>{
    publishDraw=rows=>rows.forEach((args,canvas)=>pending.set(canvas,args));
    const start=()=>{
        const modules=[],load=i=> modules[i]??=fetch(drawURL+i+'.wasm')
            .then(x=>x.ok?WebAssembly.compileStreaming(x):x.status).catch(String);
        for(const [canvas,[i]] of pending)if(r.contains(canvas))load(i);
        import(drawURL+'.js').then(m=> (publishDraw=m.default(r,load))(pending)).catch(error=>{
            publishDraw=()=>{};
            console.error('Canvas 2D carrier; reload',error);
        });
    };
    requestAnimationFrame(()=>requestAnimationFrame(start));
};
function finishDraw(){if(!drawDepth&&drawBatch.length)publishDraw(new Map(drawBatch.splice(0)));}
