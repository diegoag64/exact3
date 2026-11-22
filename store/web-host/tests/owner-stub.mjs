// The owner's interface with none of its behaviour: it opens the store under no lock, at
// once, and never yields it. Every check of the owner that needs a yield, a lock or a retry
// refuses it, which is how each was first seen to fail.
export function owner(name, start, {epoch = 1n, options, change = () => {}} = {}) {
  const worker = start(), pending = new Map();
  let serial = 0, owned = false;
  const post = (message, transfer = []) => new Promise(resolve => {
    pending.set(message.id = ++serial, resolve);
    worker.postMessage(message, transfer);
  });
  worker.onmessage = ({data}) => {
    pending.get(data.id)?.(data);
    pending.delete(data.id);
  };
  post({op: 'open', name, epoch, options}).then(reply => {
    owned = reply.ok;
    change(reply.ok ? {owned, opened: reply.value} : {owned, refusal: reply.refusal});
  });
  const refused = Promise.resolve({ok: false, refusal: {kind: 'NotOwner'}});
  return {
    call: (op, fields = {}) => owned ? post({op, ...fields}, fields.bytes ? [fields.bytes.buffer] : []) : refused,
    async destroy() {
      if (!owned) return refused;
      owned = false;
      await post({op: 'close'});
      return post({op: 'destroy', name});
    },
    async end() {
      owned = false;
      worker.terminate();
    },
  };
}
