function openDrawing(module,ready,deliver,fail) {
    const blob = URL.createObjectURL(new Blob([drawingWorker],{type:'text/javascript'}));
    try {
        const worker = new Worker(blob);
        worker.onerror = event => { event.preventDefault(); fail(event.message); };
        worker.onmessage = ({data}) => {
            if (data === true) ready();
            else if (typeof data === 'string') fail(data);
            else deliver(...data);
        };
        module.then(compiled => worker.postMessage(compiled))
            .catch(error => fail(error.message));
        return {
            submit(generation,version,input) {
                worker.postMessage([generation,version,input],[input]);
            },
            close() { worker.terminate(); },
        };
    } finally { URL.revokeObjectURL(blob); }
}
