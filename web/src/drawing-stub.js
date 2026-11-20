let drawBatch=[],drawDepth=0,publishDraw=rows=>{
    const pending=new Map(rows);
    publishDraw=rows=>rows.forEach(row=>pending.set(...row));
    const start=()=>{
        const modules=[],load=i=>modules[i]??=fetch(drawURL+i+'.wasm')
            .then(x=>x.ok?WebAssembly.compileStreaming(x):x.status).catch(String);
        pending.forEach(([i],canvas)=>{if(r.contains(canvas))load(i)});
        import(drawURL+'.js').then(m=> publishDraw=m.default(r,load,pending)).catch(error=>{
            publishDraw=()=>{};
            console.error('Canvas 2D carrier; reload',error);
        });
    };
    requestAnimationFrame(()=>requestAnimationFrame(start));
};
function finishDraw(){if(!drawDepth&&drawBatch.length)publishDraw(drawBatch.splice(0));}
