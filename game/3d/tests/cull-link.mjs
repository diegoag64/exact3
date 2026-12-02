// The page ledger names the surviving functions after wasm optimization.
import assert from 'node:assert/strict';

export function spatialFunctions(functions) {
  const names = /exact_game_render_core::(?:spatial::|records::spatial_store|phases::spatial_sort)|exact_game_3d::producer::culling|(?:PoseMap>::notify|Renderer>::write_present_run)::<true>|::(?:spatial_cull|sync_spatial)\b/;
  // The optimizer can name a shared vector allocation after any element of that layout.
  const allocation = /^<alloc::raw_vec::RawVec<.*>::(?:grow_one|drop)$/;
  const order = /exact_game_render_core::records::(?:Edits<true>|Store>::(?:set_ordered|remove_ordered|reorder_with)::<true>)/;
  const shapes = /exact_game_3d::producer::Solids(?:<[^>]+>)?>::(?:put|sync_shapes)::<true>/;
  return functions.filter(f => (names.test(f.name) || order.test(f.name) || shapes.test(f.name)) && !allocation.test(f.name));
}

export function assertUnopted(functions) {
  const linked = spatialFunctions(functions);
  assert.equal(linked.length, 0, `unopted page links spatial culling in ${linked.map(f => f.name).join(', ')}`);
}

if (import.meta.main) {
  const [plain, opted] = await Promise.all(process.argv.slice(2).map(path => Bun.file(path).json()));
  assertUnopted(plain.functions);
  assert.throws(() => assertUnopted(opted.functions), /unopted page links spatial culling/);
  console.log(`0 spatial functions unopted, refused ${spatialFunctions(opted.functions).length} in the opted-in page`);
}
