import assert from 'node:assert/strict';
import { test } from 'bun:test';
import { assertStoreLinks } from '../build.mjs';

test('only a store page exports and links the store entry', () => {
  assertStoreLinks({}, [], ['<exact_game_session::Session>::advance']);
  assertStoreLinks({ store: {} }, ['resume_live'], ['exact_game_web_store::resume_live']);
  assert.throws(() => assertStoreLinks({}, ['resume_live'], []), /resume_live export linked/);
  assert.throws(() => assertStoreLinks({ store: {} }, [], []), /resume_live export missing/);
  for (const name of ['exact_game_web_store::resume_live', '<exact_game_web_store::Entry>::run']) {
    assert.throws(() => assertStoreLinks({}, [], [name]), /no store links its module/);
  }
});
