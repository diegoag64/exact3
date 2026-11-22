// An origin with no file system, as a browser without the synchronous handles is: the
// worker imported behind this opens its store in its own memory.
delete StorageManager.prototype.getDirectory;
