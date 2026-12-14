package exact.android

import android.animation.ValueAnimator
import android.os.Build
import android.window.BackEvent
import android.window.OnBackAnimationCallback
import android.window.OnBackInvokedCallback
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min

/**
 * Native Android API 34+ interactive Predictive Back motion model, target resolution, and
 * lifecycle state machine for routed navigation stacks (`OnBackAnimationCallback` + `BackEvent`;
 * unconditionally native per `rules/DEFERRED.md`, paired with the root-aware registration
 * predicate in `LLP 1212.003` D3).
 *
 * Compiled only into apps whose plan declares a router (`has_routes == 1`, `P9`); unrouted apps
 * link `ExactPredictiveBackStub.kt` instead. Sheet/modal dialog Predictive Back is self-contained
 * inside `dialogs/ExactDialogHost.kt`.
 */
internal object ExactPredictiveBack {
    const val ENABLED: Boolean = true
    const val EDGE_LEFT: Int = 0
    const val EDGE_RIGHT: Int = 1
    const val UNSET_VISIT: Long = -1L
    const val CANCEL_SETTLE_MS: Long = 180L
    const val COMMIT_EXIT_MS: Long = 120L
    const val COMMIT_SAFETY_TIMEOUT_MS: Long = 500L
    const val SURFACE_DARK: Int = 0xFF0F172A.toInt()
    const val SURFACE_LIGHT: Int = 0xFFF8FAFC.toInt()
    private const val ORDER_MASK: Int = 0x7FFF_FFFF

    internal enum class Phase {
        IDLE,
        SCRUBBING,
        SETTLING_CANCEL,
        COMMITTING,
        SETTLING_COMMIT,
    }

    internal class StackTarget(
        val outgoingVisit: Long,
        val outgoingNodeId: Int,
        val incomingNodeIds: IntArray,
        val backGuarded: Boolean,
        val singleIncomingVisit: Long = UNSET_VISIT,
    ) {
        val primaryIncomingNodeId: Int
            get() = if (incomingNodeIds.isNotEmpty()) incomingNodeIds[0] else 0

        fun containsIncoming(nodeId: Int): Boolean {
            for (i in incomingNodeIds.indices) {
                if (incomingNodeIds[i] == nodeId) return true
            }
            return false
        }

        override fun equals(other: Any?): Boolean {
            if (this === other) return true
            if (other !is StackTarget) return false
            return outgoingVisit == other.outgoingVisit &&
                outgoingNodeId == other.outgoingNodeId &&
                backGuarded == other.backGuarded &&
                singleIncomingVisit == other.singleIncomingVisit &&
                incomingNodeIds.contentEquals(other.incomingNodeIds)
        }

        override fun hashCode(): Int {
            var h = outgoingVisit.hashCode()
            h = 31 * h + outgoingNodeId
            h = 31 * h + incomingNodeIds.contentHashCode()
            h = 31 * h + if (backGuarded) 1 else 0
            h = 31 * h + singleIncomingVisit.hashCode()
            return h
        }
    }

    internal data class StackFrame(
        val outgoingTxPx: Float,
        val outgoingTyPx: Float,
        val outgoingScale: Float,
        val pivotXPx: Float,
        val pivotYPx: Float,
        val cornerRadiusPx: Float,
        val scrimAlpha: Float,
        val borderAlpha: Float,
        val incomingTxPx: Float,
        val incomingScale: Float,
    )

    /** Clamp raw progress to `[0, 1]`, treating `NaN` or non-finite inputs as `0`. */
    fun clampProgress(rawProgress: Float): Float =
        if (rawProgress.isFinite()) rawProgress.coerceIn(0f, 1f) else 0f

    /** Standard decelerated predictive-back response curve (`1 - (1 - t)^3`), clamped to `[0, 1]`. */
    fun easeProgress(rawProgress: Float): Float {
        val clamped = clampProgress(rawProgress)
        if (clamped <= 0f) return 0f
        if (clamped >= 1f) return 1f
        val inv = 1f - clamped
        return 1f - inv * inv * inv
    }

    /** Ease-out curve for the 180 ms cancel settle back to identity. */
    fun easeCancelSettle(fraction: Float): Float = easeProgress(fraction)

    /**
     * Defensive mask stripping bit 31 from `entry.order`. Live wire rows from `entries_delta.rs`
     * already serialize `entry.stack_order()` with bit 31 cleared.
     */
    internal fun stackOrderOf(entry: SceneEntry): Int = entry.order and ORDER_MASK

    /** Single Kotlin entry point delegating to [SceneState.backTopVisit] (`P11`/`P12`). */
    fun resolveBackTopVisit(scene: SceneState): Long = scene.backTopVisit()

    /**
     * Resolve the outgoing top entry and revealed incoming entries for an Activity-level Predictive
     * Back gesture from `scene.entries`, strictly anchored to the engine-authoritative `isBackTop`
     * flag (`CoreEngine::back_top_visit`, `P3`/`P12`). Returns `null` when no unique poppable top
     * exists or when the top entry has no drawable, uncovered, positive-sized node (callers then
     * suppress only the visual preview while keeping the visit fence from [resolveBackTopVisit]).
     */
    fun resolveStackTarget(scene: SceneState): StackTarget? {
        var outgoing: SceneEntry? = null
        val selectedReal = ArrayList<SceneEntry>(scene.entries.size)
        for (i in 0 until scene.entries.size) {
            val e = scene.entries[i]
            if (e.isBackTop) {
                if (outgoing != null) return null
                outgoing = e
            }
            // Keep unmounted selected entries for predecessor ranking so an unmounted preceding
            // modal or stack entry is never skipped to reveal a covered route behind it.
            if (!e.selected || e.isPlaceholder) continue
            selectedReal.add(e)
        }
        val top = outgoing ?: return null
        if (!top.selected || top.isPlaceholder || top.nodeId == 0) return null
        val outNode = scene.nodes[top.nodeId] ?: return null
        if (outNode.isCovered || outNode.isDialogRoot || outNode.width <= 0f || outNode.height <= 0f) return null

        val incomingEntries = ArrayList<SceneEntry>(4)
        if (!top.backGuarded) {
            val outOrder = stackOrderOf(top)
            if (top.modalGroup != 0) {
                val prevInGroup = bestModalEntry(selectedReal) {
                    it.modalGroup == top.modalGroup &&
                        it.visit != top.visit &&
                        it.nodeId != top.nodeId &&
                        Integer.compareUnsigned(stackOrderOf(it), outOrder) < 0
                }
                if (prevInGroup != null) {
                    incomingEntries.add(prevInGroup)
                } else {
                    val prevOtherModal = bestModalEntry(selectedReal) {
                        it.modalGroup != 0 &&
                            Integer.compareUnsigned(it.modalGroup, top.modalGroup) < 0 &&
                            it.nodeId != top.nodeId
                    }
                    if (prevOtherModal != null) {
                        incomingEntries.add(prevOtherModal)
                    } else {
                        collectBaseTopsBeneathModal(selectedReal, top, incomingEntries)
                    }
                }
            } else {
                val prev = bestNonModalEntry(selectedReal) {
                    it.modalGroup == 0 &&
                        it.visit != top.visit &&
                        it.nodeId != top.nodeId &&
                        Integer.compareUnsigned(stackOrderOf(it), outOrder) < 0 &&
                        (top.outlet == 0 || it.outlet == 0 || it.outlet == top.outlet) &&
                        it.column == top.column
                }
                if (prev != null) {
                    incomingEntries.add(prev)
                }
            }
        }

        val validEntries = filterValidIncomingEntries(scene, top.nodeId, incomingEntries)
        val incomingIds = if (validEntries.isEmpty()) {
            SceneNode.EMPTY_INTS
        } else {
            IntArray(validEntries.size) { validEntries[it].nodeId }
        }
        val successorVisit = if (validEntries.size == 1 && !top.backGuarded) {
            validEntries[0].visit
        } else {
            UNSET_VISIT
        }
        return StackTarget(
            outgoingVisit = top.visit,
            outgoingNodeId = top.nodeId,
            incomingNodeIds = incomingIds,
            backGuarded = top.backGuarded,
            singleIncomingVisit = successorVisit,
        )
    }

    /**
     * Collect the top selected non-modal entry in every `(outlet, column)` partition revealed when
     * global modal coverage ends (`scene/src/entry_index.rs`). When an outlet has split geometry
     * (`colW > 0`), exclude hidden columns (`colW <= 0`, such as column 0 on a 2-segment foldable)
     * so they never paint full-width across the hinge seam.
     */
    private fun collectBaseTopsBeneathModal(
        selectedReal: List<SceneEntry>,
        outgoing: SceneEntry,
        out: MutableList<SceneEntry>,
    ) {
        val splitOutlets = HashSet<Int>(2)
        for (i in 0 until selectedReal.size) {
            val e = selectedReal[i]
            if (e.modalGroup == 0 && e.nodeId != outgoing.nodeId && e.colW > 0f) {
                splitOutlets.add(e.outlet)
            }
        }
        val bySlot = LinkedHashMap<Long, SceneEntry>(4)
        for (i in 0 until selectedReal.size) {
            val e = selectedReal[i]
            if (e.modalGroup != 0 || e.nodeId == outgoing.nodeId) continue
            if (splitOutlets.contains(e.outlet) && e.colW <= 0f) continue
            val key = (e.outlet.toLong() shl 32) or (e.column.toLong() and 0xFFFFFFFFL)
            val cur = bySlot[key]
            if (cur == null || compareNonModalRank(e, cur) >= 0) {
                bySlot[key] = e
            }
        }
        for (entry in bySlot.values) {
            if (entry.nodeId == 0) continue
            var dup = false
            for (i in 0 until out.size) {
                if (out[i].nodeId == entry.nodeId) {
                    dup = true
                    break
                }
            }
            if (!dup) out.add(entry)
        }
    }

    private fun filterValidIncomingEntries(
        scene: SceneState,
        outgoingNodeId: Int,
        candidates: List<SceneEntry>,
    ): List<SceneEntry> {
        if (candidates.isEmpty()) return emptyList()
        val valid = ArrayList<SceneEntry>(candidates.size)
        for (i in 0 until candidates.size) {
            val entry = candidates[i]
            if (entry.nodeId == 0) continue
            val incNode = scene.nodes[entry.nodeId] ?: continue
            if (incNode.isCovered &&
                !incNode.isDialogRoot &&
                incNode.width > 0f &&
                incNode.height > 0f &&
                isPaintedBefore(scene, entry.nodeId, outgoingNodeId)
            ) {
                valid.add(entry)
            }
        }
        return valid
    }

    private fun compareModalRank(a: SceneEntry, b: SceneEntry): Int {
        val g = Integer.compareUnsigned(a.modalGroup, b.modalGroup)
        if (g != 0) return g
        val o = Integer.compareUnsigned(stackOrderOf(a), stackOrderOf(b))
        if (o != 0) return o
        return java.lang.Long.compareUnsigned(a.visit, b.visit)
    }

    private fun compareNonModalRank(a: SceneEntry, b: SceneEntry): Int {
        val c = a.column.compareTo(b.column)
        if (c != 0) return c
        val o = Integer.compareUnsigned(stackOrderOf(a), stackOrderOf(b))
        if (o != 0) return o
        return java.lang.Long.compareUnsigned(a.visit, b.visit)
    }

    private inline fun bestModalEntry(
        entries: List<SceneEntry>,
        predicate: (SceneEntry) -> Boolean,
    ): SceneEntry? {
        var best: SceneEntry? = null
        for (i in 0 until entries.size) {
            val e = entries[i]
            if (!predicate(e)) continue
            if (best == null || compareModalRank(e, best) >= 0) {
                best = e
            }
        }
        return best
    }

    private inline fun bestNonModalEntry(
        entries: List<SceneEntry>,
        predicate: (SceneEntry) -> Boolean,
    ): SceneEntry? {
        var best: SceneEntry? = null
        for (i in 0 until entries.size) {
            val e = entries[i]
            if (!predicate(e)) continue
            if (best == null || compareNonModalRank(e, best) >= 0) {
                best = e
            }
        }
        return best
    }

    /** True when `firstId` paints strictly before (underneath) `secondId` in the scene tree. */
    internal fun isPaintedBefore(scene: SceneState, firstId: Int, secondId: Int): Boolean {
        if (firstId == 0 || secondId == 0 || firstId == secondId) return false
        val aChain = IntArray(MAX_SCENE_DEPTH)
        val bChain = IntArray(MAX_SCENE_DEPTH)
        var aLen = 0
        var bLen = 0
        var cur = firstId
        while (cur != 0 && aLen < MAX_SCENE_DEPTH) {
            aChain[aLen++] = cur
            cur = scene.nodes[cur]?.parentId ?: 0
        }
        cur = secondId
        while (cur != 0 && bLen < MAX_SCENE_DEPTH) {
            bChain[bLen++] = cur
            cur = scene.nodes[cur]?.parentId ?: 0
        }
        if (aLen == 0 || bLen == 0) return false
        var ai = aLen - 1
        var bi = bLen - 1
        var lca = 0
        while (ai >= 0 && bi >= 0 && aChain[ai] == bChain[bi]) {
            lca = aChain[ai]
            ai--
            bi--
        }
        if (ai < 0 || bi < 0) return false
        val branchA = aChain[ai]
        val branchB = bChain[bi]
        val list = if (lca == 0) scene.roots else (scene.nodes[lca]?.children ?: return false)
        var idxA = -1
        var idxB = -1
        for (i in list.indices) {
            val id = list[i]
            if (id == branchA) idxA = i
            if (id == branchB) idxB = i
        }
        return idxA in 0 until idxB
    }

    /** Compute local-space HWUI preview transform for a pushed stack route or modal entry. */
    fun computeStackFrame(
        rawProgress: Float,
        swipeEdge: Int,
        touchYPx: Float,
        startTouchYPx: Float,
        containerWidthPx: Float,
        containerHeightPx: Float,
        density: Float,
        backGuarded: Boolean,
    ): StackFrame {
        val eased = easeProgress(rawProgress)
        // Guarded routes apply tactile resistance without revealing the underlying route.
        val effective = if (backGuarded) eased * 0.30f else eased
        val w = containerWidthPx.coerceAtLeast(1f)
        val h = containerHeightPx.coerceAtLeast(1f)
        val edgeSign = if (swipeEdge == EDGE_RIGHT) -1f else 1f
        // Opposite-edge pivot with 8dp opposite-edge gap keeps all four rounded corners visible
        // while shifting the card center in the swipe direction (`~41dp` reveal on a 412dp phone).
        val oppositeGap = min(8f * density, w * 0.025f)
        val maxShiftY = min(16f * density, h * 0.04f)
        val deltaY = if (touchYPx.isFinite() && startTouchYPx.isFinite()) touchYPx - startTouchYPx else 0f
        val outgoingTy = (deltaY * 0.08f).coerceIn(-maxShiftY, maxShiftY) * effective
        val pivotX = if (swipeEdge == EDGE_RIGHT) 0f else w
        val pivotY = h * 0.5f
        val maxIncomingShift = min(20f * density, w * 0.05f)
        return StackFrame(
            outgoingTxPx = -edgeSign * oppositeGap * effective,
            outgoingTyPx = outgoingTy,
            outgoingScale = 1f - 0.12f * effective,
            pivotXPx = pivotX,
            pivotYPx = pivotY,
            cornerRadiusPx = 24f * density * effective,
            scrimAlpha = if (backGuarded) 0f else 0.16f * (1f - effective),
            borderAlpha = 0.14f * effective,
            incomingTxPx = -edgeSign * maxIncomingShift * (1f - effective),
            incomingScale = 0.97f + 0.03f * effective,
        )
    }

    /**
     * Compute the incoming-route settle frame during the short post-pop commit exit
     * (`commitExitFraction` in `[0, 1]`), smoothly finishing parallax, scale, and scrim to identity.
     */
    fun computeCommitExitIncomingFrame(
        startProgress: Float,
        commitExitFraction: Float,
        swipeEdge: Int,
        containerWidthPx: Float,
        density: Float,
    ): StackFrame {
        val remain = 1f - easeProgress(commitExitFraction)
        val startEased = easeProgress(startProgress)
        val w = containerWidthPx.coerceAtLeast(1f)
        val edgeSign = if (swipeEdge == EDGE_RIGHT) -1f else 1f
        val maxIncomingShift = min(20f * density, w * 0.05f)
        return StackFrame(
            outgoingTxPx = 0f,
            outgoingTyPx = 0f,
            outgoingScale = 1f,
            pivotXPx = 0f,
            pivotYPx = 0f,
            cornerRadiusPx = 0f,
            scrimAlpha = 0.16f * (1f - startEased) * remain,
            borderAlpha = 0f,
            incomingTxPx = -edgeSign * maxIncomingShift * (1f - startEased) * remain,
            incomingScale = 1f - (0.03f * (1f - startEased) * remain),
        )
    }

    /** True when the user disabled system animations (public API 26+, zero IPC). */
    fun isReducedMotion(): Boolean = !ValueAnimator.areAnimatorsEnabled()

    /** Collect ancestor node IDs (plus target IDs) to bypass parent RenderNode caching during scrub. */
    internal fun collectPreviewBypassIds(
        scene: SceneState,
        outgoingId: Int,
        incomingIds: IntArray,
    ): IntArray {
        val ids = HashSet<Int>(16)
        fun walk(start: Int) {
            var cur = start
            var steps = 0
            while (cur != 0 && steps < MAX_SCENE_DEPTH) {
                if (!ids.add(cur)) break
                cur = scene.nodes[cur]?.parentId ?: 0
                steps++
            }
        }
        walk(outgoingId)
        for (i in incomingIds.indices) {
            walk(incomingIds[i])
        }
        val out = IntArray(ids.size)
        var idx = 0
        for (id in ids) out[idx++] = id
        return out
    }

    /** Compute the root-layout pixel origin of `nodeId` (excluding `nodeId`'s own transform). */
    internal fun absOriginPx(scene: SceneState, nodeId: Int, density: Float): Long {
        var cur = nodeId
        var absX = 0f
        var absY = 0f
        var steps = 0
        while (cur != 0 && steps < MAX_SCENE_DEPTH) {
            val n = scene.nodes[cur] ?: break
            absX += n.x + (scene.columnOf(cur)?.colX ?: 0f)
            absY += n.y
            val pid = n.parentId
            if (pid != 0) {
                val parent = scene.nodes[pid]
                if (parent != null && parent.isScrollable) {
                    absX -= parent.scrollX
                    absY -= parent.scrollY
                }
            }
            cur = pid
            steps++
        }
        val xBits = java.lang.Float.floatToRawIntBits(absX * density).toLong() and 0xFFFFFFFFL
        val yBits = java.lang.Float.floatToRawIntBits(absY * density).toLong() and 0xFFFFFFFFL
        return (xBits shl 32) or yBits
    }

    internal fun unpackOriginX(packed: Long): Float =
        java.lang.Float.intBitsToFloat((packed ushr 32).toInt())

    internal fun unpackOriginY(packed: Long): Float =
        java.lang.Float.intBitsToFloat(packed.toInt())

    /**
     * Compute root-space ancestor clip bounds `[left, top, right, bottom]` in pixels enclosing
     * `nodeId` (from scrollable/clipped ancestors and the route's own parent outlet). Returns
     * `true` if any ancestor clip applies and writes bounds into `outRect4`.
     */
    internal fun computeAncestorClipRect(
        scene: SceneState,
        nodeId: Int,
        density: Float,
        outRect4: FloatArray,
    ): Boolean {
        var hasClip = false
        var cl = Float.NEGATIVE_INFINITY
        var ct = Float.NEGATIVE_INFINITY
        var cr = Float.POSITIVE_INFINITY
        var cb = Float.POSITIVE_INFINITY
        var cur = scene.nodes[nodeId]?.parentId ?: 0
        var steps = 0
        while (cur != 0 && steps < MAX_SCENE_DEPTH) {
            val anc = scene.nodes[cur] ?: break
            val isDirectParent = steps == 0
            if (isDirectParent || anc.isScrollable || anc.clipEnabled) {
                val packed = absOriginPx(scene, cur, density)
                val ax = unpackOriginX(packed)
                val ay = unpackOriginY(packed)
                if ((isDirectParent && anc.width > 0f && anc.height > 0f) || anc.isScrollable) {
                    cl = max(cl, ax)
                    ct = max(ct, ay)
                    cr = min(cr, ax + anc.width * density)
                    cb = min(cb, ay + anc.height * density)
                    hasClip = true
                }
                if (anc.clipEnabled) {
                    cl = max(cl, ax + anc.clipX * density)
                    ct = max(ct, ay + anc.clipY * density)
                    cr = min(cr, ax + (anc.clipX + anc.clipW) * density)
                    cb = min(cb, ay + (anc.clipY + anc.clipH) * density)
                    hasClip = true
                }
            }
            if (anc.isDialogRoot) break
            cur = anc.parentId
            steps++
        }
        if (!hasClip) return false
        outRect4[0] = cl
        outRect4[1] = ct
        outRect4[2] = max(cl, cr)
        outRect4[3] = max(ct, cb)
        return true
    }

    /**
     * Resolve an opaque backing color for a route surface during Predictive Back: prefers the
     * route node's own opaque background, then a full-bleed opaque direct child, then the nearest
     * opaque ancestor, and finally the theme fallback surface.
     */
    internal fun resolveCardSurfaceColor(scene: SceneState, nodeId: Int, isDarkMode: Boolean): Int {
        val self = scene.nodes[nodeId]
        if (self != null) {
            if ((self.bgColor ushr 24) == 0xFF) return self.bgColor
            for (cid in self.children) {
                val child = scene.nodes[cid] ?: continue
                if ((child.bgColor ushr 24) == 0xFF &&
                    child.x <= 1f &&
                    child.y <= 1f &&
                    child.width >= self.width - 1f &&
                    child.height >= self.height - 1f
                ) {
                    return child.bgColor
                }
            }
        }
        var cur = self?.parentId ?: 0
        var steps = 0
        while (cur != 0 && steps < MAX_SCENE_DEPTH) {
            val anc = scene.nodes[cur] ?: break
            if ((anc.bgColor ushr 24) == 0xFF) return anc.bgColor
            cur = anc.parentId
            steps++
        }
        return if (isDarkMode) SURFACE_DARK else SURFACE_LIGHT
    }

    /** True when `nodeId` equals `ancestorId` or descends from it within `MAX_SCENE_DEPTH`. */
    internal fun isDescendantOrSelf(scene: SceneState, nodeId: Int, ancestorId: Int): Boolean {
        if (nodeId == 0 || ancestorId == 0) return false
        var cur = nodeId
        var steps = 0
        while (cur != 0 && steps < MAX_SCENE_DEPTH) {
            if (cur == ancestorId) return true
            cur = scene.nodes[cur]?.parentId ?: 0
            steps++
        }
        return false
    }

    /** True when any editable field descends from any node in `roots`. */
    internal fun anyHasEditableDescendant(scene: SceneState, roots: IntArray): Boolean {
        if (scene.editableIds.isEmpty() || roots.isEmpty()) return false
        for (eid in scene.editableIds) {
            for (i in roots.indices) {
                if (isDescendantOrSelf(scene, eid, roots[i])) return true
            }
        }
        return false
    }

    /**
     * Compute local clip bounds `[cl, ct, cr, cb]` (in `EditText`-local pixels) intersecting clips
     * that move with the transformed outgoing route card (ancestors up to and including
     * `outgoingRootId`) and stationary outer clips (the outgoing split column and any clipping or
     * scrollable ancestors above `outgoingRootId`), inverse-transforming stationary outer clips
     * through `frame` so the `EditText` never leaks across a stationary boundary during scrub.
     */
    internal fun computeLocalFieldClip(
        scene: SceneState,
        fieldNodeId: Int,
        outgoingRootId: Int,
        fieldLeftPx: Int,
        fieldTopPx: Int,
        fieldWidthPx: Int,
        fieldHeightPx: Int,
        density: Float,
        outClip: IntArray,
        frame: StackFrame? = null,
        outgoingAbsXPx: Float = 0f,
        outgoingAbsYPx: Float = 0f,
    ): Boolean {
        if (fieldWidthPx <= 0 || fieldHeightPx <= 0) return false
        var visL = fieldLeftPx.toFloat()
        var visT = fieldTopPx.toFloat()
        var visR = (fieldLeftPx + fieldWidthPx).toFloat()
        var visB = (fieldTopPx + fieldHeightPx).toFloat()
        var hasOuterClip = false
        var outerL = Float.NEGATIVE_INFINITY
        var outerT = Float.NEGATIVE_INFINITY
        var outerR = Float.POSITIVE_INFINITY
        var outerB = Float.POSITIVE_INFINITY

        var cur = scene.nodes[fieldNodeId]?.parentId ?: 0
        var steps = 0
        var reachedOut = fieldNodeId == outgoingRootId
        while (cur != 0 && steps < MAX_SCENE_DEPTH) {
            val anc = scene.nodes[cur] ?: break
            val isOut = cur == outgoingRootId
            val isAboveOut = reachedOut && !isOut
            if (isOut) reachedOut = true
            val colEntry = if (isOut) scene.columnOf(cur) else null
            if (isOut || anc.isScrollable || anc.clipEnabled) {
                val packed = absOriginPx(scene, cur, density)
                val ax = unpackOriginX(packed)
                val ay = unpackOriginY(packed)
                if (isOut) {
                    // Outgoing card's own box moves with the transform; split-column bounds stay stationary.
                    visL = max(visL, ax)
                    visT = max(visT, ay)
                    visR = min(visR, ax + anc.width * density)
                    visB = min(visB, ay + anc.height * density)
                    if (colEntry != null && colEntry.colW > 0f) {
                        hasOuterClip = true
                        outerL = max(outerL, ax)
                        outerT = max(outerT, ay)
                        outerR = min(outerR, ax + colEntry.colW * density)
                        outerB = min(outerB, ay + anc.height * density)
                    }
                    if (anc.clipEnabled) {
                        visL = max(visL, ax + anc.clipX * density)
                        visT = max(visT, ay + anc.clipY * density)
                        visR = min(visR, ax + (anc.clipX + anc.clipW) * density)
                        visB = min(visB, ay + (anc.clipY + anc.clipH) * density)
                    }
                } else if (!isAboveOut) {
                    if (anc.isScrollable) {
                        visL = max(visL, ax)
                        visT = max(visT, ay)
                        visR = min(visR, ax + anc.width * density)
                        visB = min(visB, ay + anc.height * density)
                    }
                    if (anc.clipEnabled) {
                        visL = max(visL, ax + anc.clipX * density)
                        visT = max(visT, ay + anc.clipY * density)
                        visR = min(visR, ax + (anc.clipX + anc.clipW) * density)
                        visB = min(visB, ay + (anc.clipY + anc.clipH) * density)
                    }
                } else {
                    hasOuterClip = true
                    if (anc.isScrollable) {
                        outerL = max(outerL, ax)
                        outerT = max(outerT, ay)
                        outerR = min(outerR, ax + anc.width * density)
                        outerB = min(outerB, ay + anc.height * density)
                    }
                    if (anc.clipEnabled) {
                        outerL = max(outerL, ax + anc.clipX * density)
                        outerT = max(outerT, ay + anc.clipY * density)
                        outerR = min(outerR, ax + (anc.clipX + anc.clipW) * density)
                        outerB = min(outerB, ay + (anc.clipY + anc.clipH) * density)
                    }
                }
            }
            if (anc.isDialogRoot) break
            cur = anc.parentId
            steps++
        }
        if (!reachedOut) return false
        if (hasOuterClip) {
            val scale = frame?.outgoingScale?.takeIf { it > 0.001f } ?: 1f
            val tx = frame?.outgoingTxPx ?: 0f
            val ty = frame?.outgoingTyPx ?: 0f
            val pivotX = outgoingAbsXPx + (frame?.pivotXPx ?: 0f)
            val pivotY = outgoingAbsYPx + (frame?.pivotYPx ?: 0f)
            if (outerL.isFinite()) visL = max(visL, pivotX + (outerL - tx - pivotX) / scale)
            if (outerT.isFinite()) visT = max(visT, pivotY + (outerT - ty - pivotY) / scale)
            if (outerR.isFinite()) visR = min(visR, pivotX + (outerR - tx - pivotX) / scale)
            if (outerB.isFinite()) visB = min(visB, pivotY + (outerB - ty - pivotY) / scale)
        }
        val cl = ceil(visL - fieldLeftPx).toInt().coerceIn(0, fieldWidthPx)
        val ct = ceil(visT - fieldTopPx).toInt().coerceIn(0, fieldHeightPx)
        val cr = floor(visR - fieldLeftPx).toInt().coerceIn(cl, fieldWidthPx)
        val cb = floor(visB - fieldTopPx).toInt().coerceIn(ct, fieldHeightPx)
        if (cl == 0 && ct == 0 && cr == fieldWidthPx && cb == fieldHeightPx) return false
        outClip[0] = cl
        outClip[1] = ct
        outClip[2] = cr
        outClip[3] = cb
        return true
    }
}

/**
 * Pure per-session state machine for Activity stack Predictive Back previews.
 */
internal class PredictiveBackController {
    var phase: ExactPredictiveBack.Phase = ExactPredictiveBack.Phase.IDLE
        private set
    var target: ExactPredictiveBack.StackTarget? = null
        private set
    var progress: Float = 0f
        private set
    var swipeEdge: Int = ExactPredictiveBack.EDGE_LEFT
        private set
    var startTouchYPx: Float = 0f
        private set
    var touchYPx: Float = 0f
        private set
    var commitToken: Long = 0L
        private set
    var lastInvokedExpectedVisit: Long = ExactPredictiveBack.UNSET_VISIT
        private set
    var commitExitProgress: Float = 0f
        private set

    private var cancelStartProgress: Float = 0f
    private var cancelStartTouchY: Float = 0f
    private var cancelStartMs: Long = 0L
    private var commitExitStartProgress: Float = 0f
    private var commitExitStartMs: Long = 0L
    private var reducedMotion: Boolean = false
    private var swipeActive: Boolean = false
    private var swipeExpectedVisit: Long = ExactPredictiveBack.UNSET_VISIT
    private var swipeInvalidated: Boolean = false
    private var bypassCacheIds: IntArray = SceneNode.EMPTY_INTS

    private var cachedFrame: ExactPredictiveBack.StackFrame? = null
    private var cachedFrameW: Float = -1f
    private var cachedFrameH: Float = -1f
    private var cachedFrameDensity: Float = -1f

    val isActive: Boolean
        get() = phase != ExactPredictiveBack.Phase.IDLE && target != null

    val outgoingNodeId: Int
        get() = if (isActive) target?.outgoingNodeId ?: 0 else 0

    fun isIncomingNode(nodeId: Int): Boolean =
        isActive && (target?.containsIncoming(nodeId) == true)

    fun isBypassCacheNode(nodeId: Int): Boolean {
        val ids = bypassCacheIds
        for (i in ids.indices) {
            if (ids[i] == nodeId) return true
        }
        return false
    }

    fun onStarted(
        scene: SceneState,
        swipeEdge: Int,
        touchYPx: Float,
        reducedMotion: Boolean,
        hasOpenDialog: Boolean,
        renderConflict: Boolean = false,
    ): Boolean {
        // A quick second swipe while the first pop is still committing fences cleanly to the
        // known successor visit (without killing the active commit freeze); if no single
        // successor is known or a dialog is open, fence the second swipe out.
        if (phase == ExactPredictiveBack.Phase.COMMITTING) {
            val successor = if (hasOpenDialog) ExactPredictiveBack.UNSET_VISIT else target?.singleIncomingVisit ?: ExactPredictiveBack.UNSET_VISIT
            if (successor >= 0L) {
                swipeActive = true
                swipeExpectedVisit = successor
                swipeInvalidated = false
            } else {
                swipeActive = false
                swipeExpectedVisit = ExactPredictiveBack.UNSET_VISIT
                swipeInvalidated = true
            }
            return false
        }
        if (phase == ExactPredictiveBack.Phase.SETTLING_COMMIT) {
            resetPreviewOnly()
        }
        swipeInvalidated = false
        swipeActive = false
        swipeExpectedVisit = ExactPredictiveBack.UNSET_VISIT
        if (hasOpenDialog) {
            // A swipe started on the Activity while a native dialog is open/opening must not
            // release as an unqualified Activity Back if the dialog dismisses mid-gesture.
            swipeInvalidated = true
            resetPreviewOnly()
            this.reducedMotion = reducedMotion
            return false
        }
        val topVisit = ExactPredictiveBack.resolveBackTopVisit(scene)
        if (topVisit < 0L) {
            swipeInvalidated = true
            resetPreviewOnly()
            return false
        }
        // Always capture the engine-authoritative top visit before inspecting visual geometry so
        // an unmounted, zero-sized, or covered top route skips only the preview and never drops Back.
        swipeActive = true
        swipeExpectedVisit = topVisit
        val resolved = if (reducedMotion || renderConflict) null else ExactPredictiveBack.resolveStackTarget(scene)
        if (resolved == null) {
            resetPreviewOnly()
            this.reducedMotion = reducedMotion
            return false
        }
        this.reducedMotion = false
        this.target = resolved
        this.swipeEdge = swipeEdge
        this.startTouchYPx = touchYPx
        this.touchYPx = touchYPx
        this.progress = 0f
        this.phase = ExactPredictiveBack.Phase.SCRUBBING
        this.bypassCacheIds = ExactPredictiveBack.collectPreviewBypassIds(
            scene,
            resolved.outgoingNodeId,
            resolved.incomingNodeIds,
        )
        invalidateCachedFrame()
        return true
    }

    /** Drop visual preview on a mid-scrub render conflict while preserving commit visit fencing. */
    fun suppressVisualPreviewKeepSwipe() {
        resetPreviewOnly()
    }

    fun onProgressed(progress: Float, swipeEdge: Int, touchYPx: Float): Boolean {
        if (phase != ExactPredictiveBack.Phase.SCRUBBING || target == null) return false
        this.progress = ExactPredictiveBack.clampProgress(progress)
        this.swipeEdge = swipeEdge
        this.touchYPx = touchYPx
        invalidateCachedFrame()
        return true
    }

    /** Begin cancel settle back to identity; returns true if animation frames are needed. */
    fun onCancelled(nowMs: Long): Boolean {
        swipeInvalidated = false
        swipeActive = false
        swipeExpectedVisit = ExactPredictiveBack.UNSET_VISIT
        if (phase != ExactPredictiveBack.Phase.SCRUBBING || target == null) {
            if (phase != ExactPredictiveBack.Phase.COMMITTING) {
                resetPreviewOnly()
            }
            return false
        }
        if (reducedMotion || progress <= 0.001f) {
            resetPreviewOnly()
            return false
        }
        cancelStartProgress = progress
        cancelStartTouchY = touchYPx
        cancelStartMs = nowMs
        phase = ExactPredictiveBack.Phase.SETTLING_CANCEL
        invalidateCachedFrame()
        return true
    }

    /** Advance cancel settle animation; returns true while more frames remain. */
    fun stepCancel(nowMs: Long): Boolean {
        if (phase != ExactPredictiveBack.Phase.SETTLING_CANCEL || target == null) return false
        val elapsed = (nowMs - cancelStartMs).coerceAtLeast(0L)
        if (elapsed >= ExactPredictiveBack.CANCEL_SETTLE_MS) {
            resetPreviewOnly()
            return false
        }
        val frac = elapsed.toFloat() / ExactPredictiveBack.CANCEL_SETTLE_MS.toFloat()
        val remain = 1f - ExactPredictiveBack.easeCancelSettle(frac)
        progress = (cancelStartProgress * remain).coerceAtLeast(0f)
        touchYPx = startTouchYPx + (cancelStartTouchY - startTouchYPx) * remain
        invalidateCachedFrame()
        return true
    }

    /** Advance either cancel-settle or post-pop commit-exit animation; returns true while running. */
    fun stepAnimation(nowMs: Long): Boolean = when (phase) {
        ExactPredictiveBack.Phase.SETTLING_CANCEL -> stepCancel(nowMs)
        ExactPredictiveBack.Phase.SETTLING_COMMIT -> stepCommitExit(nowMs)
        else -> false
    }

    private fun stepCommitExit(nowMs: Long): Boolean {
        if (phase != ExactPredictiveBack.Phase.SETTLING_COMMIT || target == null) return false
        val elapsed = (nowMs - commitExitStartMs).coerceAtLeast(0L)
        if (elapsed >= ExactPredictiveBack.COMMIT_EXIT_MS) {
            resetPreviewOnly()
            return false
        }
        commitExitProgress = (elapsed.toFloat() / ExactPredictiveBack.COMMIT_EXIT_MS.toFloat()).coerceIn(0f, 1f)
        invalidateCachedFrame()
        return true
    }

    /**
     * Freeze preview briefly while `Native.back` runs on owner; returns a positive commit token,
     * or `0L` if an active swipe was invalidated by a mid-gesture route push/replacement/dialog.
     *
     * Sets [lastInvokedExpectedVisit] to the swiped visit (`>= 0`) for gesture commits, or
     * [ExactPredictiveBack.UNSET_VISIT] (`-1L`) for genuine direct Back invocations (3-button /
     * hardware Back without a preceding swipe).
     */
    fun onInvoked(): Long {
        if (phase == ExactPredictiveBack.Phase.COMMITTING && !swipeActive) {
            // Exclude rapid direct hardware/3-button Back while a prior commit is still settling
            // without disturbing `commitToken` or allowing an unqualified `UNSET_VISIT` dispatch.
            swipeInvalidated = false
            lastInvokedExpectedVisit = ExactPredictiveBack.UNSET_VISIT
            return 0L
        }
        if (swipeInvalidated) {
            swipeInvalidated = false
            swipeActive = false
            swipeExpectedVisit = ExactPredictiveBack.UNSET_VISIT
            lastInvokedExpectedVisit = ExactPredictiveBack.UNSET_VISIT
            if (phase != ExactPredictiveBack.Phase.COMMITTING) {
                resetPreviewOnly()
            }
            return 0L
        }
        lastInvokedExpectedVisit = if (swipeActive) swipeExpectedVisit else ExactPredictiveBack.UNSET_VISIT
        swipeActive = false
        swipeExpectedVisit = ExactPredictiveBack.UNSET_VISIT
        commitToken++
        if (phase == ExactPredictiveBack.Phase.SCRUBBING && target != null) {
            phase = ExactPredictiveBack.Phase.COMMITTING
        } else if (phase != ExactPredictiveBack.Phase.COMMITTING) {
            resetPreviewOnly()
        }
        return commitToken
    }

    /**
     * Reconcile an incoming scene delta against an active preview (or invisible reduced-motion /
     * conflict / queued-second swipe). Enters `SETTLING_COMMIT` on a clean pop (when no incoming
     * route hosts a native `EditText` overlay), filters split-pane incoming sets to only uncovered
     * live nodes, and invalidates active swipes when the top target changes mid-gesture.
     */
    private fun reconcileActiveSwipe(scene: SceneState, hasOpenDialog: Boolean) {
        if (!swipeActive || swipeExpectedVisit < 0L) return
        val nextVisit = if (hasOpenDialog) ExactPredictiveBack.UNSET_VISIT else scene.backTopVisit()
        if (nextVisit != swipeExpectedVisit) {
            swipeInvalidated = true
            swipeActive = false
            swipeExpectedVisit = ExactPredictiveBack.UNSET_VISIT
        }
    }

    fun onSceneUpdated(
        scene: SceneState,
        hasOpenDialog: Boolean,
        nowMs: Long = 0L,
        videoAncestorCheck: ((Int) -> Boolean)? = null,
    ): Boolean {
        if (phase == ExactPredictiveBack.Phase.IDLE) {
            reconcileActiveSwipe(scene, hasOpenDialog)
            return false
        }
        val cur = target ?: return false
        if (phase == ExactPredictiveBack.Phase.SETTLING_COMMIT) {
            reconcileActiveSwipe(scene, hasOpenDialog)
            if (hasOpenDialog) {
                resetPreviewOnly()
                return true
            }
            val liveIncoming = filterLiveUncoveredIncoming(scene, cur.incomingNodeIds)
            if (liveIncoming.isEmpty() ||
                ExactPredictiveBack.anyHasEditableDescendant(scene, liveIncoming) ||
                anyHasVideoDescendant(scene, liveIncoming, videoAncestorCheck)
            ) {
                resetPreviewOnly()
                return true
            }
            target = ExactPredictiveBack.StackTarget(
                outgoingVisit = ExactPredictiveBack.UNSET_VISIT,
                outgoingNodeId = 0,
                incomingNodeIds = liveIncoming,
                backGuarded = false,
            )
            bypassCacheIds = ExactPredictiveBack.collectPreviewBypassIds(scene, 0, liveIncoming)
            return false
        }
        val wasScrubbing = phase == ExactPredictiveBack.Phase.SCRUBBING
        val wasCommitting = phase == ExactPredictiveBack.Phase.COMMITTING
        if (hasOpenDialog) {
            if (wasScrubbing || swipeActive) {
                swipeInvalidated = true
                swipeActive = false
                swipeExpectedVisit = ExactPredictiveBack.UNSET_VISIT
            }
            resetPreviewOnly()
            return true
        }
        val next = ExactPredictiveBack.resolveStackTarget(scene)
        if (next == null || next.outgoingVisit != cur.outgoingVisit) {
            if (wasScrubbing) {
                if (ExactPredictiveBack.resolveBackTopVisit(scene) == cur.outgoingVisit) {
                    // The top visit is unchanged, but its node temporarily lost drawable geometry
                    // (e.g. zero height / unmounted during layout): drop only the preview while
                    // keeping swipe visit fencing active.
                    suppressVisualPreviewKeepSwipe()
                    return true
                }
                swipeInvalidated = true
                swipeActive = false
                swipeExpectedVisit = ExactPredictiveBack.UNSET_VISIT
                resetPreviewOnly()
                return true
            }
            // If a second swipe started while the first pop was committing, verify the landed
            // scene's engine-authoritative top visit still matches the queued successor visit.
            if (wasCommitting && swipeActive && swipeExpectedVisit >= 0L) {
                if (ExactPredictiveBack.resolveBackTopVisit(scene) != swipeExpectedVisit) {
                    swipeInvalidated = true
                    swipeActive = false
                    swipeExpectedVisit = ExactPredictiveBack.UNSET_VISIT
                }
            }
            if (wasCommitting &&
                !reducedMotion &&
                progress > 0.001f &&
                !cur.backGuarded &&
                nowMs > 0L &&
                cur.incomingNodeIds.isNotEmpty()
            ) {
                val liveIncoming = filterLiveUncoveredIncoming(scene, cur.incomingNodeIds)
                if (liveIncoming.isNotEmpty() &&
                    !ExactPredictiveBack.anyHasEditableDescendant(scene, liveIncoming) &&
                    !anyHasVideoDescendant(scene, liveIncoming, videoAncestorCheck)
                ) {
                    commitExitStartProgress = progress
                    commitExitStartMs = nowMs
                    commitExitProgress = 0f
                    target = ExactPredictiveBack.StackTarget(
                        outgoingVisit = ExactPredictiveBack.UNSET_VISIT,
                        outgoingNodeId = 0,
                        incomingNodeIds = liveIncoming,
                        backGuarded = false,
                    )
                    phase = ExactPredictiveBack.Phase.SETTLING_COMMIT
                    bypassCacheIds = ExactPredictiveBack.collectPreviewBypassIds(scene, 0, liveIncoming)
                    invalidateCachedFrame()
                    return true
                }
            }
            resetPreviewOnly()
            return true
        }
        target = next
        bypassCacheIds = ExactPredictiveBack.collectPreviewBypassIds(
            scene,
            next.outgoingNodeId,
            next.incomingNodeIds,
        )
        invalidateCachedFrame()
        return false
    }

    /**
     * Called once the owner turn triggered by `onInvoked()` finishes on the UI thread.
     * If `outgoingVisit` was not popped (for example, a guarded route refused or no-oped Back),
     * smoothly settles the preview back to identity so the screen never stalls mid-scrub.
     */
    fun onCommitSettled(
        token: Long,
        scene: SceneState,
        hasOpenDialog: Boolean,
        nowMs: Long,
        videoAncestorCheck: ((Int) -> Boolean)? = null,
    ): Boolean {
        if (token <= 0L || token != commitToken || phase != ExactPredictiveBack.Phase.COMMITTING) return false
        if (onSceneUpdated(scene, hasOpenDialog, nowMs, videoAncestorCheck)) {
            return phase == ExactPredictiveBack.Phase.SETTLING_COMMIT
        }
        if (reducedMotion || progress <= 0.001f) {
            resetPreviewOnly()
            return false
        }
        cancelStartProgress = progress
        cancelStartTouchY = touchYPx
        cancelStartMs = nowMs
        phase = ExactPredictiveBack.Phase.SETTLING_CANCEL
        invalidateCachedFrame()
        return true
    }

    /**
     * Called when `OnBackInvokedCallback` unregisters at stack depth 1: clears stale swipe flags
     * and any pre-pop phase, while letting an already-committed `SETTLING_COMMIT` (or
     * `SETTLING_CANCEL`) animation finish cleanly so depth-2 -> depth-1 pops still animate.
     */
    fun onCallbackUnregistered() {
        swipeInvalidated = false
        swipeActive = false
        swipeExpectedVisit = ExactPredictiveBack.UNSET_VISIT
        if (phase == ExactPredictiveBack.Phase.SCRUBBING || phase == ExactPredictiveBack.Phase.COMMITTING) {
            resetPreviewOnly()
        }
    }

    fun currentFrame(containerWidthPx: Float, containerHeightPx: Float, density: Float): ExactPredictiveBack.StackFrame? {
        val cur = target ?: return null
        if (phase == ExactPredictiveBack.Phase.IDLE) return null
        val cached = cachedFrame
        if (cached != null &&
            cachedFrameW == containerWidthPx &&
            cachedFrameH == containerHeightPx &&
            cachedFrameDensity == density
        ) {
            return cached
        }
        val frame = if (phase == ExactPredictiveBack.Phase.SETTLING_COMMIT) {
            ExactPredictiveBack.computeCommitExitIncomingFrame(
                startProgress = commitExitStartProgress,
                commitExitFraction = commitExitProgress,
                swipeEdge = swipeEdge,
                containerWidthPx = containerWidthPx,
                density = density,
            )
        } else {
            ExactPredictiveBack.computeStackFrame(
                rawProgress = progress,
                swipeEdge = swipeEdge,
                touchYPx = touchYPx,
                startTouchYPx = startTouchYPx,
                containerWidthPx = containerWidthPx,
                containerHeightPx = containerHeightPx,
                density = density,
                backGuarded = cur.backGuarded,
            )
        }
        cachedFrame = frame
        cachedFrameW = containerWidthPx
        cachedFrameH = containerHeightPx
        cachedFrameDensity = density
        return frame
    }

    /**
     * Safety escape when `COMMITTING` does not settle within `COMMIT_SAFETY_TIMEOUT_MS`: clears
     * visual preview state only, preserving gesture fencing by invalidating any held second swipe
     * rather than resetting it into an unfenced direct Back (`UNSET_VISIT`).
     */
    fun onCommitTimeout(token: Long): Boolean {
        if (token <= 0L || token != commitToken || phase != ExactPredictiveBack.Phase.COMMITTING) {
            return false
        }
        if (swipeActive) {
            swipeInvalidated = true
            swipeActive = false
            swipeExpectedVisit = ExactPredictiveBack.UNSET_VISIT
        }
        resetPreviewOnly()
        return true
    }

    fun resetImmediate(clearGestureFence: Boolean = false) {
        if (clearGestureFence) {
            swipeInvalidated = false
            swipeActive = false
            swipeExpectedVisit = ExactPredictiveBack.UNSET_VISIT
        } else if (swipeActive || phase == ExactPredictiveBack.Phase.SCRUBBING) {
            swipeInvalidated = true
            swipeActive = false
            swipeExpectedVisit = ExactPredictiveBack.UNSET_VISIT
        }
        lastInvokedExpectedVisit = ExactPredictiveBack.UNSET_VISIT
        resetPreviewOnly()
    }

    private fun anyHasVideoDescendant(
        scene: SceneState,
        nodeIds: IntArray,
        videoAncestorCheck: ((Int) -> Boolean)?,
    ): Boolean {
        for (i in nodeIds.indices) {
            val id = nodeIds[i]
            if (scene.nodes[id]?.kind == KIND_VIDEO || videoAncestorCheck?.invoke(id) == true) return true
        }
        return false
    }

    private fun invalidateCachedFrame() {
        cachedFrame = null
    }

    private fun filterLiveUncoveredIncoming(scene: SceneState, incomingIds: IntArray): IntArray {
        val out = IntArray(incomingIds.size)
        var count = 0
        for (i in incomingIds.indices) {
            val id = incomingIds[i]
            val n = scene.nodes[id]
            if (n != null && !n.isCovered && !n.isDialogRoot && n.width > 0f && n.height > 0f) {
                out[count++] = id
            }
        }
        return if (count == 0) SceneNode.EMPTY_INTS else if (count == incomingIds.size) incomingIds else out.copyOf(count)
    }

    private fun resetPreviewOnly() {
        phase = ExactPredictiveBack.Phase.IDLE
        target = null
        progress = 0f
        startTouchYPx = 0f
        touchYPx = 0f
        cancelStartProgress = 0f
        cancelStartTouchY = 0f
        cancelStartMs = 0L
        commitExitStartProgress = 0f
        commitExitStartMs = 0L
        commitExitProgress = 0f
        bypassCacheIds = SceneNode.EMPTY_INTS
        invalidateCachedFrame()
    }
}

/**
 * Isolated API 34+ factory for `android.window.OnBackAnimationCallback` so API 29-33 class
 * verification never touches `BackEvent` or `OnBackAnimationCallback` directly.
 */
internal object Api34PredictiveBack {
    fun create(
        onStarted: (swipeEdge: Int, touchYPx: Float) -> Unit,
        onProgressed: (progress: Float, swipeEdge: Int, touchYPx: Float) -> Unit,
        onCancelled: () -> Unit,
        onInvoked: () -> Unit,
    ): OnBackInvokedCallback {
        if (Build.VERSION.SDK_INT < 34) {
            return OnBackInvokedCallback { onInvoked() }
        }
        return object : OnBackAnimationCallback {
            override fun onBackStarted(backEvent: BackEvent) {
                onStarted(backEvent.swipeEdge, backEvent.touchY)
            }

            override fun onBackProgressed(backEvent: BackEvent) {
                onProgressed(backEvent.progress, backEvent.swipeEdge, backEvent.touchY)
            }

            override fun onBackCancelled() {
                onCancelled()
            }

            override fun onBackInvoked() {
                onInvoked()
            }
        }
    }
}
