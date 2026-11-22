import {owner as sound} from '../owner.mjs';
// A seed of the owner's counted work: it asks the store's space before every request.
export function owner(name, start, options) {
  const made = sound(name, start, options);
  return {...made, call: (op, fields) => (made.call('space'), made.call(op, fields))};
}
