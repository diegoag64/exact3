async function verifiedRegion(path, integrity) {
  if (!('integrity' in Request.prototype)) throw Error('Region integrity is unavailable');
  const response = await fetch('/' + path, {integrity, mode: 'same-origin', cache: 'no-cache'}).catch(error => {
    throw Error('Region integrity check failed: ' + path, {cause: error});
  });
  if (!response.ok) throw Error('Region fetch failed: ' + path);
  const bytes = await response.arrayBuffer();
  const url = URL.createObjectURL(new Blob([bytes], {type: 'text/javascript'}));
  try { return await import(url); }
  finally { URL.revokeObjectURL(url); }
}
