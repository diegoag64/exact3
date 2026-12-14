package exact.android

import android.graphics.Canvas
import android.window.OnBackInvokedCallback

/**
 * Zero-cost Predictive Back stub compiled into Android APKs whose plan declares no router (`P9`).
 * Replaced by `predictiveback/ExactPredictiveBack.kt` and `predictiveback/ExactPredictiveBackRenderer.kt`
 * when `has_routes == 1`. Dialog-only apps handle sheet Predictive Back inside `dialogs/ExactDialogHost.kt`.
 */
internal object ExactPredictiveBack {
    const val ENABLED: Boolean = false
    const val EDGE_LEFT: Int = 0
    const val EDGE_RIGHT: Int = 1
    const val UNSET_VISIT: Long = -1L
    const val COMMIT_SAFETY_TIMEOUT_MS: Long = 500L
    const val SURFACE_DARK: Int = 0xFF0F172A.toInt()
    const val SURFACE_LIGHT: Int = 0xFFF8FAFC.toInt()

    internal enum class Phase {
        IDLE,
        SCRUBBING,
        SETTLING_CANCEL,
        COMMITTING,
        SETTLING_COMMIT,
    }

    internal class StackFrame(
        val outgoingTxPx: Float = 0f,
        val outgoingTyPx: Float = 0f,
        val outgoingScale: Float = 1f,
        val pivotXPx: Float = 0f,
        val pivotYPx: Float = 0f,
        val cornerRadiusPx: Float = 0f,
        val scrimAlpha: Float = 0f,
        val borderAlpha: Float = 0f,
        val incomingTxPx: Float = 0f,
        val incomingScale: Float = 1f,
    )

    fun isReducedMotion(): Boolean = false

    fun absOriginPx(
        @Suppress("UNUSED_PARAMETER") scene: SceneState,
        @Suppress("UNUSED_PARAMETER") nodeId: Int,
        @Suppress("UNUSED_PARAMETER") density: Float,
    ): Long = 0L

    fun unpackOriginX(@Suppress("UNUSED_PARAMETER") packed: Long): Float = 0f
    fun unpackOriginY(@Suppress("UNUSED_PARAMETER") packed: Long): Float = 0f

    fun isDescendantOrSelf(
        @Suppress("UNUSED_PARAMETER") scene: SceneState,
        @Suppress("UNUSED_PARAMETER") nodeId: Int,
        @Suppress("UNUSED_PARAMETER") ancestorId: Int,
    ): Boolean = false

    fun computeLocalFieldClip(
        @Suppress("UNUSED_PARAMETER") scene: SceneState,
        @Suppress("UNUSED_PARAMETER") fieldNodeId: Int,
        @Suppress("UNUSED_PARAMETER") outgoingRootId: Int,
        @Suppress("UNUSED_PARAMETER") fieldLeftPx: Int,
        @Suppress("UNUSED_PARAMETER") fieldTopPx: Int,
        @Suppress("UNUSED_PARAMETER") fieldWidthPx: Int,
        @Suppress("UNUSED_PARAMETER") fieldHeightPx: Int,
        @Suppress("UNUSED_PARAMETER") density: Float,
        @Suppress("UNUSED_PARAMETER") outClip: IntArray,
        @Suppress("UNUSED_PARAMETER") frame: StackFrame? = null,
        @Suppress("UNUSED_PARAMETER") outgoingAbsXPx: Float = 0f,
        @Suppress("UNUSED_PARAMETER") outgoingAbsYPx: Float = 0f,
    ): Boolean = false
}

internal class PredictiveBackController {
    val phase: ExactPredictiveBack.Phase = ExactPredictiveBack.Phase.IDLE
    val isActive: Boolean = false
    val outgoingNodeId: Int = 0
    val lastInvokedExpectedVisit: Long = ExactPredictiveBack.UNSET_VISIT
    val swipeEdge: Int = ExactPredictiveBack.EDGE_LEFT
    val commitExitProgress: Float = 0f

    fun isIncomingNode(@Suppress("UNUSED_PARAMETER") nodeId: Int): Boolean = false
    fun isBypassCacheNode(@Suppress("UNUSED_PARAMETER") nodeId: Int): Boolean = false

    fun onStarted(
        @Suppress("UNUSED_PARAMETER") scene: SceneState,
        @Suppress("UNUSED_PARAMETER") swipeEdge: Int,
        @Suppress("UNUSED_PARAMETER") touchYPx: Float,
        @Suppress("UNUSED_PARAMETER") reducedMotion: Boolean,
        @Suppress("UNUSED_PARAMETER") hasOpenDialog: Boolean,
        @Suppress("UNUSED_PARAMETER") renderConflict: Boolean = false,
    ): Boolean = false

    fun suppressVisualPreviewKeepSwipe() {}

    fun onProgressed(
        @Suppress("UNUSED_PARAMETER") progress: Float,
        @Suppress("UNUSED_PARAMETER") swipeEdge: Int,
        @Suppress("UNUSED_PARAMETER") touchYPx: Float,
    ): Boolean = false

    fun onCancelled(@Suppress("UNUSED_PARAMETER") nowMs: Long): Boolean = false
    fun stepAnimation(@Suppress("UNUSED_PARAMETER") nowMs: Long): Boolean = false
    fun onInvoked(): Long = -1L

    fun onSceneUpdated(
        @Suppress("UNUSED_PARAMETER") scene: SceneState,
        @Suppress("UNUSED_PARAMETER") hasOpenDialog: Boolean,
        @Suppress("UNUSED_PARAMETER") nowMs: Long = 0L,
        @Suppress("UNUSED_PARAMETER") videoAncestorCheck: ((Int) -> Boolean)? = null,
    ): Boolean = false

    fun onCommitSettled(
        @Suppress("UNUSED_PARAMETER") token: Long,
        @Suppress("UNUSED_PARAMETER") scene: SceneState,
        @Suppress("UNUSED_PARAMETER") hasOpenDialog: Boolean,
        @Suppress("UNUSED_PARAMETER") nowMs: Long,
        @Suppress("UNUSED_PARAMETER") videoAncestorCheck: ((Int) -> Boolean)? = null,
    ): Boolean = false

    fun onCallbackUnregistered() {}

    fun currentFrame(
        @Suppress("UNUSED_PARAMETER") containerWidthPx: Float,
        @Suppress("UNUSED_PARAMETER") containerHeightPx: Float,
        @Suppress("UNUSED_PARAMETER") density: Float,
    ): ExactPredictiveBack.StackFrame? = null

    fun onCommitTimeout(@Suppress("UNUSED_PARAMETER") token: Long): Boolean = false
    fun resetImmediate(@Suppress("UNUSED_PARAMETER") clearGestureFence: Boolean = false) {}
}

internal class ExactPredictiveBackRenderer(
    @Suppress("UNUSED_PARAMETER") density: Float,
    @Suppress("UNUSED_PARAMETER") onStep: () -> Unit,
) {
    val stepRunnable: Runnable = Runnable {}

    fun drawIncomingPreview(
        @Suppress("UNUSED_PARAMETER") canvas: Canvas,
        @Suppress("UNUSED_PARAMETER") scene: SceneState,
        @Suppress("UNUSED_PARAMETER") node: SceneNode,
        @Suppress("UNUSED_PARAMETER") isDarkMode: Boolean,
        @Suppress("UNUSED_PARAMETER") xPx: Float,
        @Suppress("UNUSED_PARAMETER") yPx: Float,
        @Suppress("UNUSED_PARAMETER") wPx: Float,
        @Suppress("UNUSED_PARAMETER") hPx: Float,
        @Suppress("UNUSED_PARAMETER") colClipWPx: Float,
        @Suppress("UNUSED_PARAMETER") viewHeightPx: Float,
        @Suppress("UNUSED_PARAMETER") density: Float,
        @Suppress("UNUSED_PARAMETER") gt: GestureController.TransformState?,
        @Suppress("UNUSED_PARAMETER") pbFrame: ExactPredictiveBack.StackFrame,
        @Suppress("UNUSED_PARAMETER") drawBody: (Canvas) -> Unit,
    ) {}

    fun drawOutgoingPreview(
        @Suppress("UNUSED_PARAMETER") canvas: Canvas,
        @Suppress("UNUSED_PARAMETER") scene: SceneState,
        @Suppress("UNUSED_PARAMETER") node: SceneNode,
        @Suppress("UNUSED_PARAMETER") isDarkMode: Boolean,
        @Suppress("UNUSED_PARAMETER") xPx: Float,
        @Suppress("UNUSED_PARAMETER") yPx: Float,
        @Suppress("UNUSED_PARAMETER") wPx: Float,
        @Suppress("UNUSED_PARAMETER") hPx: Float,
        @Suppress("UNUSED_PARAMETER") colClipWPx: Float,
        @Suppress("UNUSED_PARAMETER") viewHeightPx: Float,
        @Suppress("UNUSED_PARAMETER") pbFrame: ExactPredictiveBack.StackFrame,
        @Suppress("UNUSED_PARAMETER") hasVideoDescendant: Boolean,
        @Suppress("UNUSED_PARAMETER") drawBody: (Canvas) -> Unit,
    ) {}

    fun drawCommitExitOverlay(
        @Suppress("UNUSED_PARAMETER") canvas: Canvas,
        @Suppress("UNUSED_PARAMETER") density: Float,
        @Suppress("UNUSED_PARAMETER") pb: PredictiveBackController,
    ) {}

    fun discardExitSnapshot() {}
}

internal object Api34PredictiveBack {
    fun create(
        @Suppress("UNUSED_PARAMETER") onStarted: (swipeEdge: Int, touchYPx: Float) -> Unit,
        @Suppress("UNUSED_PARAMETER") onProgressed: (progress: Float, swipeEdge: Int, touchYPx: Float) -> Unit,
        @Suppress("UNUSED_PARAMETER") onCancelled: () -> Unit,
        onInvoked: () -> Unit,
    ): OnBackInvokedCallback = OnBackInvokedCallback { onInvoked() }
}
