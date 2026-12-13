package exact.android

import exact.android.images.ImageCacheKey
import exact.android.images.ImageStore
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.atomic.AtomicInteger

private fun requireTrue(condition: Boolean, message: () -> String) {
    if (!condition) throw AssertionError(message())
}

private fun requireEquals(expected: Any?, actual: Any?, label: String) {
    if (expected != actual) {
        throw AssertionError("$label: expected <$expected>, got <$actual>")
    }
}

private fun requireThrows(label: String, block: () -> Unit) {
    var threw = false
    try {
        block()
    } catch (_: IllegalStateException) {
        threw = true
    } catch (_: IllegalArgumentException) {
        threw = true
    }
    requireTrue(threw) { "$label: expected fail-closed exception" }
}

/**
 * JVM regression suite covering:
 * 1. `SceneState` dropping removed text and rejecting truncated `ENTR` tails.
 * 2. `Tier2Host.applyTail` failing closed on truncated/negative `EXGL` tails without mutating state.
 * 3. `ImageStore.Flight` cancellation-before-handle-install, late demand arrival after flight
 *    completion, and non-permanent `422` backoff classification.
 */
object AndroidHybridRegressionTest {
    @JvmStatic
    fun main(args: Array<String>) {
        testRecycledNodeDropsText()
        testTruncatedEntriesTailThrowsFailClosed()
        testTruncatedExglTailThrowsWithoutMutatingTier2Host()
        testReparentedGesture()
        testFontStackGenericBeforeBundledDoesNotInvert()
        testImageFlightCancelBeforeHandleInstallAndLateDemandHandshake()
        testWorldHostDistinguishesUnattachedFromClosed()
        testFocusScopeAndCoverDetection()
        testQuietScrollWakeSuppression()
        testBidiUtf16SelectionPreservation()
        println("AndroidHybridRegressionTest: all 10 suites passed")
    }

    private fun emptyScene(): ByteBuffer {
        val buf = ByteBuffer.allocate(256).order(ByteOrder.LITTLE_ENDIAN)
        buf.putLong(1L) // revision
        buf.putInt(1) // generation
        buf.put(1.toByte()) // whole
        // Counts for roots, removals, renewals, nodes, gestures, removed gestures, styles and reorders.
        repeat(8) { buf.putInt(0) }
        return buf
    }

    private fun ByteBuffer.bytes() = array().copyOf(position())

    private fun testRecycledNodeDropsText() {
        val scene = SceneState()
        val old = SceneNode(1).apply { text = "Note" }
        scene.nodes[old.id] = old
        scene.applyDelta(emptyScene().bytes())
        requireTrue(old.text.isEmpty()) { "Pooled node kept removed text" }
    }

    private fun testTruncatedEntriesTailThrowsFailClosed() {
        // Construct a delta whose ENTR tail claims count=2 entries (72 bytes) but provides only 36 bytes.
        val buf = emptyScene()
        buf.putInt(ENTRIES_TAIL_MAGIC)
        buf.putInt(2) // count = 2
        // Write only 1 entry (36 bytes), truncating entry 2.
        buf.putLong(10L) // visit
        buf.putInt(1) // nodeId
        buf.putInt(0) // outlet
        buf.putFloat(0f) // colX
        buf.putFloat(0f) // colW
        buf.putInt(0) // order
        buf.putInt(0) // modalGroup
        buf.put(0.toByte()) // column
        buf.put(0.toByte()) // presentation
        buf.put(1.toByte()) // flags
        buf.put(0.toByte()) // pad
        requireThrows("truncated ENTR tail") {
            SceneState().applyDelta(buf.bytes())
        }
        requireThrows("ENTR magic with missing count") {
            SceneState().applyDelta(emptyScene().putInt(ENTRIES_TAIL_MAGIC).bytes())
        }
    }

    private fun testTruncatedExglTailThrowsWithoutMutatingTier2Host() {
        val scene = SceneState()
        val node = SceneNode(42)
        scene.nodes[42] = node
        val host = Tier2Host()

        // First apply a valid EXGL tail so host holds an entry for node 42.
        val good = ByteBuffer.allocate(128).order(ByteOrder.LITTLE_ENDIAN)
        good.putInt(ExglWire.TAIL_MAGIC)
        good.putInt(1) // 1 face
        good.putInt(0)
        val fBytes = "sans-serif".toByteArray(Charsets.UTF_8)
        good.putInt(fBytes.size)
        good.put(fBytes)
        good.putInt(1) // 1 update
        good.putInt(42)
        val wBytes = "valid-wire".toByteArray(Charsets.UTF_8)
        good.putInt(wBytes.size)
        good.put(wBytes)
        good.putInt(0) // 0 removed
        good.flip()
        var dirtyCount = 0
        host.applyTail(good, scene) { dirtyCount++ }
        requireEquals(1, dirtyCount, "valid EXGL tail marks node dirty")

        // Now feed a truncated EXGL tail (claims 1 update + 1 removal, truncated before removal id).
        val bad = ByteBuffer.allocate(128).order(ByteOrder.LITTLE_ENDIAN)
        bad.putInt(ExglWire.TAIL_MAGIC)
        bad.putInt(0) // 0 faces
        bad.putInt(1) // 1 update
        bad.putInt(42)
        val w2 = "corrupt-overwrite".toByteArray(Charsets.UTF_8)
        bad.putInt(w2.size)
        bad.put(w2)
        bad.putInt(1) // claims 1 removed id, but 0 bytes follow!
        bad.flip()
        var badDirty = 0
        requireThrows("truncated EXGL tail") {
            host.applyTail(bad, scene) { badDirty++ }
        }
        requireEquals(0, badDirty, "truncated EXGL tail must not mutate node state before failing")

        // Negative faceCount must also throw rather than returning silently.
        val neg = ByteBuffer.allocate(16).order(ByteOrder.LITTLE_ENDIAN)
        neg.putInt(ExglWire.TAIL_MAGIC)
        neg.putInt(-1)
        neg.flip()
        requireThrows("negative EXGL face count") {
            host.applyTail(neg, scene) {}
        }
    }

    private fun testReparentedGesture() {
        val scene = SceneState()
        fun publish(parent: Int, generation: Int, declareGesture: Boolean = false): Boolean {
            val version = scene.gesturesVersion
            val buf = ByteBuffer.allocate(96).order(ByteOrder.LITTLE_ENDIAN)
            buf.putLong(1).putInt(1).put(0.toByte()).put(ByteArray(12)) // incremental, no root or ID lists
            buf.putInt(1).putInt(3).put(MASK_GEOM.toByte())
            buf.putInt(generation).putShort(0).putInt(0).putInt(parent).put(ByteArray(17))
            if (declareGesture) buf.putInt(1).putInt(3).putInt(1).put(65.toByte())
            scene.applyDelta(buf.array().copyOf(buf.position()))
            check(scene.gestureAncestors == setOf(parent))
            return scene.gesturesVersion != version
        }
        check(publish(1, 1, declareGesture = true))
        check(!publish(2, 1))
        check(publish(2, 2))
        check(!publish(2, 2))
    }

    private fun testFontStackGenericBeforeBundledDoesNotInvert() {
        val bundled = mapOf("CustomFallback" to "app_assets/fonts/CustomFallback.ttf")
        // Generic family ahead of bundled font must stop at generic (returning null), matching resolveStackTypeface.
        val genericFirst = ExactFontRegistry.resolveStackAssetPathWith(
            members = listOf("sans-serif", "CustomFallback"),
            lookupAsset = { bundled[it] },
            isInstalled = { false },
        )
        requireEquals(null, genericFirst, "generic-first stack must not skip to bundled fallback")

        // Bundled font ahead of generic selects the bundled asset.
        val bundledFirst = ExactFontRegistry.resolveStackAssetPathWith(
            members = listOf("CustomFallback", "sans-serif"),
            lookupAsset = { bundled[it] },
            isInstalled = { false },
        )
        requireEquals("app_assets/fonts/CustomFallback.ttf", bundledFirst, "bundled-first stack resolves asset")

        // Installed system font ahead of bundled font stops at installed system font.
        val installedFirst = ExactFontRegistry.resolveStackAssetPathWith(
            members = listOf("Roboto", "CustomFallback"),
            lookupAsset = { bundled[it] },
            isInstalled = { it == "Roboto" },
        )
        requireEquals(null, installedFirst, "installed system font stops before bundled fallback")

        // Missing unknown family falls through to bundled fallback.
        val missingThenBundled = ExactFontRegistry.resolveStackAssetPathWith(
            members = listOf("MissingFont", "CustomFallback", "sans-serif"),
            lookupAsset = { bundled[it] },
            isInstalled = { false },
        )
        requireEquals("app_assets/fonts/CustomFallback.ttf", missingThenBundled, "missing family falls through to bundled")
    }

    private fun testImageFlightCancelBeforeHandleInstallAndLateDemandHandshake() {
        val url = "https://cdn.example/photo.png"
        val k1 = ImageCacheKey(url, 64, 64, 0)
        val k2 = ImageCacheKey(url, 256, 256, 0)

        // 1. Flight cancelled while disk lookup was in progress: installing a newly created handle
        //    must immediately cancel that handle and return false (no leaked uncancelled fetch).
        val flightCancelled = ImageStore.Flight(url)
        flightCancelled.addDemand(k1, HTTP_PRIORITY_NORMAL)
        requireEquals(null, flightCancelled.cancel(), "no handle installed yet on early cancel")
        val handleCancels = AtomicInteger(0)
        val lateHandle = object : HttpCallHandle {
            override fun cancel() {
                handleCancels.incrementAndGet()
            }
        }
        requireEquals(
            false,
            flightCancelled.installHandle(lateHandle),
            "installHandle must refuse cancelled flight",
        )
        requireEquals(1, handleCancels.get(), "cancelled flight must immediately cancel newly installed handle")

        // 2. Active flight drains K1, accepts K2 arriving during K1 decode, then marks completed
        //    so any K3 arriving after completion is rejected (forcing caller to spawn a fresh flight).
        val flight = ImageStore.Flight(url)
        requireTrue(flight.addDemand(k1, HTTP_PRIORITY_NORMAL)) { "add k1" }
        val processed = HashSet<ImageCacheKey>()
        val first = flight.nextUnprocessedOrComplete(processed)
        requireEquals(k1, first, "drains k1 first")
        processed.add(k1)

        // K2 arrives before flight finishes draining.
        requireTrue(flight.addDemand(k2, HTTP_PRIORITY_HIGH)) { "add k2 while still draining" }
        val second = flight.nextUnprocessedOrComplete(processed)
        requireEquals(k2, second, "drains late-arriving k2 before completion")
        processed.add(k2)

        // Now all demands are drained -> flight transitions atomically to completed.
        requireEquals(null, flight.nextUnprocessedOrComplete(processed), "completes once drained")
        val k3 = ImageCacheKey(url, 512, 512, 0)
        requireEquals(false, flight.addDemand(k3, HTTP_PRIORITY_HIGH), "completed flight rejects k3 so caller starts new flight")

        // 3. Local decode failure status 422 must NOT be permanent session-long suppression.
        val backoff422 = ImageStore.nextHttpFailureBackoff(null, 422, nowMs = 1_000L)
        requireEquals(false, backoff422.permanent, "422 decode failure must not permanently suppress retries")
        val backoff404 = ImageStore.nextHttpFailureBackoff(null, 404, nowMs = 1_000L)
        requireEquals(true, backoff404.permanent, "404 remains permanent")
    }

    private fun testWorldHostDistinguishesUnattachedFromClosed() {
        // Before attach(), postMessage("world", ...) must return POST_FULL (queued for retry),
        // NEVER POST_CLOSED (which would drop initial boot messages permanently).
        val host = ExactWorldHost()
        requireEquals(
            ExactWorldHost.POST_FULL,
            host.postMessage("world", "boot-ping"),
            "unattached ExactWorldHost queues world posts via POST_FULL",
        )
        requireEquals(
            ExactWorldHost.POST_ACCEPTED,
            host.postMessage("other", "ignored"),
            "non-world target accepted without blocking",
        )

        // Pure state-machine checks across all lifecycle states.
        requireEquals(
            ExactWorldHost.POST_FULL,
            ExactWorldHost.resolvePostStatus("world", ExactWorldHost.STATE_UNATTACHED, null),
            "STATE_UNATTACHED returns POST_FULL",
        )
        var forwarded = 0
        requireEquals(
            ExactWorldHost.POST_ACCEPTED,
            ExactWorldHost.resolvePostStatus("world", ExactWorldHost.STATE_ATTACHED) {
                forwarded++
                ExactWorldHost.POST_ACCEPTED
            },
            "STATE_ATTACHED forwards to surface",
        )
        requireEquals(1, forwarded, "attached surface postMessage invoked once")
        requireEquals(
            ExactWorldHost.POST_CLOSED,
            ExactWorldHost.resolvePostStatus("world", ExactWorldHost.STATE_CLOSED) {
                throw AssertionError("closed host must not call surface")
            },
            "STATE_CLOSED returns POST_CLOSED without calling surface",
        )

        // After onDestroy(), host transitions to permanently closed and returns POST_CLOSED.
        host.onDestroy()
        requireEquals(
            ExactWorldHost.POST_CLOSED,
            host.postMessage("world", "late-ping"),
            "destroyed ExactWorldHost returns POST_CLOSED",
        )
    }

    private fun testBidiUtf16SelectionPreservation() {
        val bidi = "مرحبا Exact 42 שלום"
        // Mid-string selection across RTL/LTR boundary stays preserved across engine updates.
        requireEquals(
            6 to 11,
            ExactFieldHost.resolvePreservedSelection(bidi, 6, 11, "مرحبا Exact 99 שלום"),
            "mid-string BiDi range selection preserved",
        )
        // Caret parked at end of old text follows the end of newly pushed engine text.
        requireEquals(
            12 to 12,
            ExactFieldHost.resolvePreservedSelection("hello", 5, 5, "server-reset"),
            "end-of-field caret tracks new end",
        )
        // Clamping into the middle of a UTF-16 surrogate pair snaps safely to the leading boundary.
        val withEmoji = "مرحبا \uD83D\uDE80 abc"
        requireEquals(
            6,
            ExactFieldHost.clampSelectionUtf16(withEmoji, 7),
            "surrogate pair split avoided",
        )
        requireEquals(
            8,
            ExactFieldHost.clampSelectionUtf16(withEmoji, 8),
            "post-surrogate code point boundary preserved",
        )
    }

    private fun testQuietScrollWakeSuppression() {
        val negInf = Float.NEGATIVE_INFINITY
        val posInf = Float.POSITIVE_INFINITY
        requireEquals(true, ExactCanvasView.isUnboundedQuiet(negInf, posInf), "unbounded quiet interval recognized")
        requireEquals(false, ExactCanvasView.isUnboundedQuiet(negInf, 400f), "finite upper bound is bounded")
        requireEquals(false, ExactCanvasView.isUnboundedQuiet(posInf, negInf), "empty interval is not quiet")

        // Unbounded quiet scroller must never wake during drag or on settle.
        requireEquals(false, ExactCanvasView.shouldWakeForScroll(120f, negInf, posInf, force = false), "unbounded quiet skips drag wake")
        requireEquals(false, ExactCanvasView.shouldWakeForScroll(120f, negInf, posInf, force = true), "unbounded quiet skips settle wake")

        // Finite virtualized quiet window suppresses mid-drag wakes inside [lo, hi], wakes outside or on settle.
        requireEquals(false, ExactCanvasView.shouldWakeForScroll(180f, 50f, 350f, force = false), "inside finite quiet skips drag wake")
        requireEquals(true, ExactCanvasView.shouldWakeForScroll(380f, 50f, 350f, force = false), "crossing upper bound wakes immediately")
        requireEquals(true, ExactCanvasView.shouldWakeForScroll(20f, 50f, 350f, force = false), "crossing lower bound wakes immediately")
        requireEquals(true, ExactCanvasView.shouldWakeForScroll(180f, 50f, 350f, force = true), "settle on finite virtualized window reports once")

        // Unknown/empty interval (+Inf, -Inf) wakes normally.
        requireEquals(true, ExactCanvasView.shouldWakeForScroll(10f, posInf, negInf, force = false), "unknown interval wakes")
    }

    private fun testFocusScopeAndCoverDetection() {
        val scene = SceneState()
        val root = SceneNode(1)
        val homeEntry = SceneNode(2).apply {
            parentId = 1
            flags = FLAG_COVERED
            inert = true
        }
        val homeField = SceneNode(3).apply { parentId = 2 }
        val unroutedField = SceneNode(4).apply { parentId = 1 }
        scene.nodes[1] = root
        scene.nodes[2] = homeEntry
        scene.nodes[3] = homeField
        scene.nodes[4] = unroutedField
        val entry = SceneEntry(
            visit = 42L,
            nodeId = 2,
            outlet = 1,
            colX = 0f,
            colW = 0f,
            order = 0,
            modalGroup = 0,
            column = 0,
            presentation = 0,
            selected = true,
            backGuarded = false,
            isPlaceholder = false,
        )
        scene.entries.add(entry)
        scene.entryByNode[2] = entry

        requireEquals(42L, scene.enclosingEntryVisit(3), "routed field resolves enclosing visit")
        requireEquals(0L, scene.enclosingEntryVisit(4), "unrouted field resolves root scope 0")
        requireEquals(true, scene.hasEntryVisit(42L), "present visit reported live")
        requireEquals(false, scene.hasEntryVisit(99L), "popped visit reported absent")
        requireEquals(true, scene.isHiddenByCoverOrInert(3), "descendant of covered route is hidden")
        requireEquals(false, scene.isHiddenByCoverOrInert(4), "uncovered unrouted field is visible")
        unroutedField.inert = true
        requireEquals(true, scene.isHiddenByCoverOrInert(4), "inert unrouted field is hidden")
    }
}
