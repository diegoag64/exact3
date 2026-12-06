// JVM unit test for the Android `@exact/auth-session` adapter: a cancel or destroy never resolves
// a flow and then lets its auth page open. `Uri` and the application `Context` are Android
// framework classes, so the test runs under Robolectric.
package exact.modules.exact_auth_session

import android.net.Uri
import java.util.Collections
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import kotlin.concurrent.thread
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment

@RunWith(RobolectricTestRunner::class)
class ExactAuthSessionLaunchCancelTest {
    private val callback = "exact://auth/callback"

    /** One slice whose launch boundary or launcher blocks until the test releases it. */
    private inner class Harness(pauseAtBoundary: Boolean, pauseInLauncher: Boolean) {
        val atBoundary = CountDownLatch(1)
        val releaseBoundary = CountDownLatch(if (pauseAtBoundary) 1 else 0)
        val inLauncher = CountDownLatch(1)
        val releaseLauncher = CountDownLatch(if (pauseInLauncher) 1 else 0)
        val launches = AtomicInteger()
        val events: MutableList<String> = Collections.synchronizedList(mutableListOf())
        val result = AtomicReference<Result<AuthResult>>()

        val slice = ExactAuthSessionSlice(
            RuntimeEnvironment.getApplication(),
            setOf(callback),
            launcher = { _, _, _ ->
                inLauncher.countDown()
                await(releaseLauncher)
                launches.incrementAndGet()
                events.add("launch")
            },
            atLaunchBoundary = {
                atBoundary.countDown()
                await(releaseBoundary)
            },
        )

        fun start(): Thread {
            val uri = Uri.parse("https://idp.exact.example/auth")
            return thread(name = "auth-flow") {
                result.set(runCatching { runBlocking { slice.awaitFlow(callback, "s1", false, uri) } })
            }
        }
    }

    private fun await(latch: CountDownLatch) {
        assertTrue("timed out waiting on a pause point", latch.await(10, TimeUnit.SECONDS))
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

    private fun assertFailedWith(message: String, result: Result<AuthResult>?) {
        val err = result?.exceptionOrNull()
        assertTrue("expected failure \"$message\", got $result", err is IllegalStateException)
        assertEquals(message, err?.message)
    }

    @Test
    fun cancelBeforeTheLaunchBoundaryLaunchesNothing() {
        val h = Harness(pauseAtBoundary = true, pauseInLauncher = false)
        val flow = h.start()
        await(h.atBoundary)
        assertTrue(h.slice.cancelActive())
        h.releaseBoundary.countDown()
        join(flow)
        assertFailedWith("Cancelled", h.result.get())
        assertEquals(0, h.launches.get())
    }

    @Test
    fun destroyBeforeTheLaunchBoundaryLaunchesNothing() {
        val h = Harness(pauseAtBoundary = true, pauseInLauncher = false)
        val flow = h.start()
        await(h.atBoundary)
        h.slice.destroy(1L)
        h.releaseBoundary.countDown()
        join(flow)
        assertFailedWith("Cancelled", h.result.get())
        assertEquals(0, h.launches.get())
        assertFalse(h.slice.handleRedirect("$callback?state=s1"))
    }

    @Test
    fun cancelDuringTheLaunchWaitsForItAndResolvesOnce() {
        val h = Harness(pauseAtBoundary = false, pauseInLauncher = true)
        val flow = h.start()
        await(h.inLauncher)
        val cancelled = AtomicBoolean(false)
        val canceller = thread(name = "cancel") {
            cancelled.set(h.slice.cancelActive())
            h.events.add("resolved")
        }
        awaitBlockedOrDone(canceller)
        h.releaseLauncher.countDown()
        join(canceller)
        join(flow)
        assertEquals(listOf("launch", "resolved"), h.events.toList())
        assertTrue(cancelled.get())
        assertFailedWith("Cancelled", h.result.get())
        assertEquals(1, h.launches.get())
        assertFalse(h.slice.cancelActive())
    }

    @Test
    fun destroyDuringTheLaunchWaitsForItAndResolvesOnce() {
        val h = Harness(pauseAtBoundary = false, pauseInLauncher = true)
        val flow = h.start()
        await(h.inLauncher)
        val destroyer = thread(name = "destroy") {
            h.slice.destroy(1L)
            h.events.add("resolved")
        }
        awaitBlockedOrDone(destroyer)
        h.releaseLauncher.countDown()
        join(destroyer)
        join(flow)
        assertEquals(listOf("launch", "resolved"), h.events.toList())
        assertFailedWith("Cancelled", h.result.get())
        assertEquals(1, h.launches.get())
        assertFalse(h.slice.handleRedirect("$callback?state=s1"))
    }
}
