// Load the shipped worker with brackets around its actual OPFS imports.
export function mark(...event) {
  const request = new XMLHttpRequest();
  request.open('POST', '/mark', false);
  request.send(JSON.stringify(event, (_, value) => typeof value === 'bigint' ? Number(value) : value));
  if (request.status !== 204) throw Error('calibration marker was not recorded');
}

if (typeof WorkerGlobalScope !== 'undefined' && self instanceof WorkerGlobalScope) {
  const real = WebAssembly.instantiateStreaming;
  WebAssembly.instantiateStreaming = (response, imports) => {
    const host = {...imports.host};
    for (const name of ['len', 'read', 'write', 'truncate', 'flush']) {
      host[name] = (...args) => {
        const [file, offset, , size] = args;
        mark('begin', name, file, offset, size);
        const result = imports.host[name](...args);
        mark('end', name, file, result);
        return result;
      };
    }
    return real(response, {...imports, host});
  };
  const directory = FileSystemDirectoryHandle.prototype;
  const getFile = directory.getFileHandle;
  directory.getFileHandle = async function (name, options) {
    if (!options?.create) return getFile.call(this, name, options);
    mark('begin', 'create', Number(name));
    const result = await getFile.call(this, name, options);
    mark('end', 'create', Number(name), 0);
    return result;
  };
  const remove = directory.removeEntry;
  directory.removeEntry = async function (name, options) {
    mark('begin', 'remove', Number(name));
    await remove.call(this, name, options);
    mark('end', 'remove', Number(name), 0);
  };
}
