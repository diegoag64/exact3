import '../worker.mjs';
// Reports to the page, as a file's handle closes, the bytes written to it that no flush
// covered: what a close would leave to be lost as by a crash.
const handle = self.FileSystemSyncAccessHandle?.prototype;
if (handle) {
  const {write, flush, close} = handle, loose = new WeakMap();
  handle.write = function (bytes, options) {
    loose.set(this, (loose.get(this) ?? 0) + bytes.byteLength);
    return write.call(this, bytes, options);
  };
  handle.flush = function () {
    loose.delete(this);
    return flush.call(this);
  };
  handle.close = function () {
    if (loose.get(this)) self.postMessage({loose: loose.get(this)});
    return close.call(this);
  };
}
