// Native Android camera-slice session adapter for `@exact/media`
// (LLP 1209.003 D1 row 9, LLP 1172.008 E2/E3/E7/E12, LLP 1172.008.000 §3.5).
// Separate P9 link unit conforming directly to generated `ExactMediaCameraSlice`,
// capturing real still image bytes via CameraX `ImageCapture.takePicture` into a unique
// temp file before returning its path (never returning a fabricated nonexistent path).
// Recording a finished file and `destroy()`'s snapshot-and-clear share one lock, so a file
// either lands in the set `destroy()` deletes or is deleted at once because destroy won.
package exact.modules.exact_media

import android.content.Context
import androidx.camera.core.ImageCapture
import androidx.camera.core.ImageCaptureException
import androidx.core.content.ContextCompat
import exact.runtime.CallContext
import java.io.File
import java.util.UUID
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.suspendCancellableCoroutine

/**
 * Session-scoped Android still-camera adapter conforming to [ExactMediaCameraSlice] (P12).
 *
 * [tempFiles] holds the captures `destroy()` deletes; tests pass a list that pauses inside `add`.
 */
class ExactMediaCameraSession internal constructor(
    private val context: Context,
    private val imageCapture: ImageCapture?,
    private val tempDir: File,
    // Guarded by tempFilesLock; `destroyed` flips to true only while holding it.
    private val tempFiles: MutableList<File>,
) : ExactMediaCameraSlice, AutoCloseable {
    constructor(
        context: Context,
        imageCapture: ImageCapture? = null,
        tempDir: File = context.cacheDir,
    ) : this(context, imageCapture, tempDir, ArrayList())

    companion object {
        const val PACKAGE_ID: String = "@exact/media"
        const val SLICE_NAME: String = "camera"
    }

    private val destroyed = AtomicBoolean(false)
    private val inFlight = AtomicBoolean(false)
    private val tempFilesLock = Any()

    override suspend fun takePhoto(
        context: CallContext,
        args: ExactMedia_TakePhotoArgs,
    ): String {
        ensureAlive()
        args.validate()
        require(context.foreground) { "FOREGROUND_REQUIRED: takePhoto requires foreground session state" }
        val capture = imageCapture
            ?: throw IllegalStateException("CameraUnavailable: no CameraX ImageCapture controller bound")

        if (!inFlight.compareAndSet(false, true)) {
            throw IllegalStateException("Busy: camera capture already in progress")
        }

        val file = File(tempDir, "exact-photo-${UUID.randomUUID()}.jpg")
        try {
            if (!tempDir.exists()) {
                tempDir.mkdirs()
            }
            val outputOptions = ImageCapture.OutputFileOptions.Builder(file).build()
            val executor = ContextCompat.getMainExecutor(this.context)

            suspendCancellableCoroutine<Unit> { continuation ->
                continuation.invokeOnCancellation {
                    runCatching { file.delete() }
                }
                if (destroyed.get()) {
                    runCatching { file.delete() }
                    continuation.resumeWithException(IllegalStateException("$PACKAGE_ID camera session is destroyed"))
                    return@suspendCancellableCoroutine
                }
                try {
                    capture.takePicture(
                        outputOptions,
                        executor,
                        object : ImageCapture.OnImageSavedCallback {
                            override fun onImageSaved(outputFileResults: ImageCapture.OutputFileResults) {
                                if (!continuation.isActive) {
                                    runCatching { file.delete() }
                                    return
                                }
                                if (destroyed.get()) {
                                    runCatching { file.delete() }
                                    continuation.resumeWithException(
                                        IllegalStateException("$PACKAGE_ID camera session is destroyed"),
                                    )
                                    return
                                }
                                if (!file.exists() || file.length() <= 0L) {
                                    runCatching { file.delete() }
                                    continuation.resumeWithException(
                                        IllegalStateException("CameraUnavailable: captured photo file is empty"),
                                    )
                                    return
                                }
                                continuation.resume(Unit)
                            }

                            override fun onError(exception: ImageCaptureException) {
                                runCatching { file.delete() }
                                if (continuation.isActive) {
                                    continuation.resumeWithException(
                                        IllegalStateException(
                                            "CameraUnavailable: ${exception.message ?: "capture failed"}",
                                            exception,
                                        ),
                                    )
                                }
                            }
                        },
                    )
                } catch (t: Throwable) {
                    runCatching { file.delete() }
                    if (continuation.isActive) {
                        continuation.resumeWithException(t)
                    }
                }
            }

            return recordCapture(file)
        } finally {
            inFlight.set(false)
        }
    }

    /**
     * Registers a written capture so `destroy()` deletes it, or deletes it at once and throws
     * when the session was destroyed first. Holding [tempFilesLock] across the check and the add
     * keeps `destroy()` from taking its snapshot between them.
     */
    internal fun recordCapture(file: File): String {
        val recorded = synchronized(tempFilesLock) {
            if (destroyed.get()) {
                false
            } else {
                tempFiles.add(file)
                true
            }
        }
        if (!recorded) {
            runCatching { file.delete() }
            throw IllegalStateException("$PACKAGE_ID camera session is destroyed")
        }
        return file.absolutePath
    }

    override fun destroy(sessionId: Long) {
        val files = synchronized(tempFilesLock) {
            if (!destroyed.compareAndSet(false, true)) {
                return
            }
            val snapshot = tempFiles.toList()
            tempFiles.clear()
            snapshot
        }
        for (file in files) {
            runCatching { file.delete() }
        }
    }

    override fun close() = destroy(0L)

    private fun ensureAlive() {
        check(!destroyed.get()) { "$PACKAGE_ID camera session is destroyed" }
    }
}
