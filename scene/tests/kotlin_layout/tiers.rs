pub(super) fn append(harness: &mut String) {
    harness.push_str(r#"
fun tierChecks(reader: SceneReader, count: Int) {
    check(SceneAndroidTier.tier(SceneKind.BOX, 0, false) == SceneTier.NOTHING)
    check(SceneAndroidTier.tier(SceneKind.BOX, 1 shl SceneTable.PAINT, false) == SceneTier.NOTHING)
    check(SceneAndroidTier.tier(SceneKind.SCROLL, 0, false) == SceneTier.LAYER)
    check(SceneAndroidTier.tier(SceneKind.BOX, 0, true) == SceneTier.LAYER)
    check(SceneAndroidTier.tier(SceneKind.BOX, 1 shl SceneTable.ENTRY, false) == SceneTier.LAYER)
    for (kind in intArrayOf(SceneKind.FIELD, SceneKind.WEB_VIEW, SceneKind.NATIVE_VIEW, SceneKind.CANVAS)) {
        check(SceneAndroidTier.tier(kind, 1 shl SceneTable.ENTRY, false) == SceneTier.VIEW)
    }
    data class Held(override val node: UInt) : SceneAndroidTier.HeldEntry
    val held = (0 until 8 * count).associate { it.toULong() to Held((100 + it).toUInt()) }
    val incoming = bytes(count * SceneEntry.STRIDE)
    val removed = bytes(count * SceneRemoval.STRIDE)
    for (index in 0 until count) {
        val at = index * SceneEntry.STRIDE
        incoming.putLong(at + SceneEntry.OFFSET_VISIT, (8 * count + index).toLong())
        incoming.putInt(at + SceneEntry.OFFSET_NODE, 42 + index)
        val removeAt = index * SceneRemoval.STRIDE
        removed.putInt(removeAt + SceneRemoval.OFFSET_TABLE, SceneTable.ENTRY)
        removed.putLong(removeAt + SceneRemoval.OFFSET_KEY, index.toLong())
    }
    val upserts = SceneEntry.range(reader, incoming)
    val removals = SceneRemoval.range(reader, removed)
    val noRemovals = SceneRemoval.range(reader, bytes(0))
    var lookups = 0
    val lookup: (ULong) -> Held? = { lookups++; held[it] }
"#);
    if cfg!(exact_native) {
        harness.push_str(
            r#"
    check(SceneAndroidTier.tier(SceneKind.BOX, 1 shl SceneTable.EFFECT, false) == SceneTier.LAYER)
    check(SceneAndroidTier.tier(SceneKind.BOX, 1 shl SceneTable.DIALOG, false) == SceneTier.VIEW)
    val dialogs = SceneDialog.range(reader, bytes(0))
    val effects = SceneEffect.range(reader, bytes(0))
    fun raising(removals: SceneReader.Range<SceneRemoval>, entries: SceneReader.Range<SceneEntry>) =
        SceneAndroidTier.raisingNodes(removals, entries, lookup, dialogs, effects)
    val raisedDialog = bytes(SceneDialog.STRIDE).putInt(SceneDialog.OFFSET_NODE, 62)
    val raisedEffect = bytes(SceneEffect.STRIDE).putInt(SceneEffect.OFFSET_NODE, 70)
    val removedSide = bytes(2 * SceneRemoval.STRIDE)
    removedSide.putInt(SceneRemoval.OFFSET_TABLE, SceneTable.DIALOG)
    removedSide.putLong(SceneRemoval.OFFSET_KEY, 63)
    removedSide.putInt(SceneRemoval.STRIDE + SceneRemoval.OFFSET_TABLE, SceneTable.EFFECT)
    removedSide.putLong(SceneRemoval.STRIDE + SceneRemoval.OFFSET_KEY, 71)
    val native = SceneAndroidTier.raisingNodes(
        SceneRemoval.range(reader, removedSide), SceneEntry.range(reader, bytes(0)), lookup,
        SceneDialog.range(reader, raisedDialog), SceneEffect.range(reader, raisedEffect))
    check(native == listOf(62u, 70u, 63u, 71u)) { "Android native table scope: $native" }
"#,
        );
    } else {
        harness.push_str(
            r#"
    fun raising(removals: SceneReader.Range<SceneRemoval>, entries: SceneReader.Range<SceneEntry>) =
        SceneAndroidTier.raisingNodes(removals, entries, lookup)
"#,
        );
    }
    harness.push_str(r#"
    val start = System.nanoTime()
    val insert = raising(noRemovals, upserts)
    check(insert == (0 until count).map { (42 + it).toUInt() }) { "inserted visit must name its node" }
    for (index in 0 until count) {
        incoming.putLong(index * SceneEntry.STRIDE + SceneEntry.OFFSET_VISIT, index.toLong())
    }
    val moved = raising(noRemovals, upserts)
    val gone = raising(removals, SceneEntry.range(reader, bytes(0)))
    check(gone == (0 until count).map { (100 + it).toUInt() }) { "removed visit must name its held node" }
    val errors = buildList {
        if (moved != (0 until count).flatMap { listOf((100 + it).toUInt(), (42 + it).toUInt()) }) {
            add("reassigned visit must name both nodes")
        }
        if (lookups != 3 * count) add("$lookups held lookups for ${3 * count} changed rows")
    }
    check(errors.isEmpty()) { errors.joinToString(", ") }
    println("$lookups held lookups with ${held.size} retained rows in ${System.nanoTime() - start} ns")
}
"#);
}
