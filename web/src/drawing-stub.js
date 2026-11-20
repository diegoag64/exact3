let drawBatch,publishDraw=rows=>{
    if (!rows.length) return;
    publishDraw=next=> rows=next;
    const start=()=>{
        const modules=[],load=i=> modules[i]??=fetch(drawURL+i+'.wasm')
            .then(response=> response.ok?WebAssembly.compileStreaming(response):response.status).catch(String);
        for (const [node,[i]] of rows) if (r.contains(node)) load(i);
        import(drawURL+'.js').then(m=> (publishDraw=m.default(r,load))(rows)).catch(error=>{
            publishDraw=()=>{};
            console.error('Canvas 2D carrier; reload',error);
        });
    };
    requestAnimationFrame(()=> requestAnimationFrame(start));
};
