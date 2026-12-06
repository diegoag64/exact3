// JVM unit test for the Android `@exact/media` camera slice: a capture written while the session
// is torn down is always deleted. The session takes an application `Context`, so the test runs
// under Robolectric.
package exact.modules.exact_media

import java.io.File
import java.nio.file.Files
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment

@RunWith(RobolectricTestRunner::class)
class ExactMediaCameraTeardownTest {
    private val dir: File = Files.createTempDirectory("exact-camera-teardown").toFile()

    @After
    fun removeDir() {
        dir.deleteRecursively()
    }

    /** A temp-file list whose `add` pauses, before storing, until the test releases it. */
    private class PausingList : ArrayList<File>() {
        val inAdd = CountDownLatch(1)
        val release = CountDownLatch(1)

        override fun add(element: File): Boolean {
            inAdd.countDown()
            assertTrue("add was never released", release.await(10, TimeUnit.SECONDS))
            return super.add(element)
        }
    }

    private fun writtenCapture(): File {
        val file = File(dir, "exact-photo-test.jpg")
        file.writeBytes(byteArrayOf(0xFF.toByte(), 0xD8.toByte(), 0xFF.toByte(), 0xD9.toByte()))
        assertTrue(file.length() > 0)
        return file
    }

    private fun join(t: Thread) {
        t.join(10_000)
        assertFalse("${t.name} did not finish", t.isAlive)
    }

    /** Returns once [t] is blocked on a monitor or has finished. */
    private fun awaitBlockedOrDone(t: Thread) {
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(10)
        while (t.isAlive && t.state != Thread.State.BLOCKED) {
            assertTrue("${t.name} neither blocked nor finished", System.nanoTime() < deadline)
            Thread.sleep(1)
        }
    }

    @Test
    fun destroyDuringRegistrationDeletesTheCapture() {
        val tempFiles = PausingList()
        val session = ExactMediaCameraSession(RuntimeEnvironment.getApplication(), null, dir, tempFiles)
        val file = writtenCapture()
        val recorded = AtomicReference<Result<String>>()
        val recorder = thread(name = "record") { recorded.set(runCatching { session.recordCapture(file) }) }
        assertTrue(tempFiles.inAdd.await(10, TimeUnit.SECONDS))
        val destroyer = thread(name = "destroy") { session.destroy(1L) }
        awaitBlockedOrDone(destroyer)
        tempFiles.release.countDown()
        join(recorder)
        join(destroyer)
        assertEquals(file.absolutePath, recorded.get().getOrThrow())
        assertFalse("capture registered during destroy() was left on disk", file.exists())
    }

    @Test
    fun registrationAfterDestroyDeletesTheCaptureAndThrows() {
        val session = ExactMediaCameraSession(RuntimeEnvironment.getApplication(), null, dir, ArrayList())
        val file = writtenCapture()
        session.destroy(1L)
        val err = assertThrows(IllegalStateException::class.java) { session.recordCapture(file) }
        assertEquals("@exact/media camera session is destroyed", err.message)
        assertFalse(file.exists())
    }
}
