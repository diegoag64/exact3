// No page takes device events yet, so no page links the device rules: neither the
// input crate nor the session's module of them, by a function's demangled path. A
// host that takes device events reaches them by installing them
// (`Session::devices`), which no page calls; the session's methods that read them
// are named here because a method's path is its type's, not its module's.
import assert from 'node:assert/strict';

export const DEVICE_RULES = [
  /exact_game_input::/,
  /exact_game_session::devices::/,
  /<exact_game_session::Session>::(?:devices|device|rebind|held|resume|binding_visits|rules|rules_ref|stamp|admit|pointer)$/,
];

/** Refuses a page whose wasm links any of the device rules. */
export function assertNoDeviceRules(game, names) {
  const found = names.filter(name => DEVICE_RULES.some(rule => rule.test(name)));
  assert.deepEqual(found, [], `${game} takes no device events and its wasm links the device rules (${found.length} functions); fix: reach them only through Session::devices, from a host that takes device events`);
}
