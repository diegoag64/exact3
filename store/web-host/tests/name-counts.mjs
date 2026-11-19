// Reports to the page each name this worker asks the directory to make or remove.
const directory = FileSystemDirectoryHandle.prototype;
const getFile = directory.getFileHandle;
directory.getFileHandle = function (name, options) {
  if (options?.create) self.postMessage({names: {made: name, directory: this.name}});
  return getFile.call(this, name, options);
};
const remove = directory.removeEntry;
directory.removeEntry = function (name, options) {
  self.postMessage({names: {removed: name, directory: this.name}});
  return remove.call(this, name, options);
};
// A pool file handed out is the one write of a unit at offset 0, and one taken back is a
// truncate to nothing. Before the pool each was a name made or removed.
const handle = self.FileSystemSyncAccessHandle?.prototype;
if (handle) {
  const {write, truncate} = handle;
  handle.write = function (bytes, options) {
    if (options?.at === 0 && bytes.byteLength === 4096) self.postMessage({names: {handed: 1}});
    return write.call(this, bytes, options);
  };
  handle.truncate = function (length) {
    if (length === 0) self.postMessage({names: {emptied: 1}});
    return truncate.call(this, length);
  };
}
