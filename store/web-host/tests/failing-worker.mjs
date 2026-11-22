import '../worker.mjs';
// A worker that fails: its handler throws at one operation, `space` unless the address
// names another, which is never answered, and the engine tells the page by an `error`
// event on the worker.
const at = new URL(location.href).searchParams.get('at') ?? 'space', served = self.onmessage;
self.onmessage = event => {
  if (event.data.op === at) throw Error('the test failed this worker');
  served(event);
};
