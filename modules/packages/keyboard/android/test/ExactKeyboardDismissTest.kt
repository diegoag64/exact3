// JVM unit test for the Android `@exact/keyboard` adapter: two roots share one window, and
// a session's posted dismiss hides the IME only while the focused view is inside its own
// root. Views, windows and the input method are Android framework classes, so the test
// runs under Robolectric.
package exact.modules.exact_keyboard

import android.app.Activity
import android.content.Context
import android.os.Looper
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import exact.runtime.CallContext
import exact.runtime.CallOrigin
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf

@RunWith(RobolectricTestRunner::class)
class ExactKeyboardDismissTest {
    private val foreground = CallContext(
        sessionId = 1,
        generation = 1,
        owner = 1,
        requestId = 1,
        origin = CallOrigin.APP,
        userActivation = false,
        foreground = true,
    )

    /** One window holding two session roots, each with one input; `inputA` has focus. */
    private class Page(val activity: Activity) {
        val rootA = FrameLayout(activity)
        val rootB = FrameLayout(activity)
        val inputA = EditText(activity)
        val inputB = EditText(activity)
        val imm = activity.getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager
        val published = mutableListOf<KeyboardMetrics>()
        val session = ExactKeyboardSession(activity.window, rootA, KeyboardInsetsDispatcher(rootA))

        init {
            rootA.addView(inputA)
            rootB.addView(inputB)
            activity.setContentView(
                LinearLayout(activity).apply {
                    addView(rootA)
                    addView(rootB)
                },
            )
            idle()
            assertTrue(inputA.requestFocus())
            imm.showSoftInput(inputA, 0)
            idle()
            session.subscribeMetrics { published.add(it) }
        }

        fun imeVisible(): Boolean = shadowOf(imm).isSoftInputVisible
    }

    private fun page(): Page {
        val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
        return Page(activity).also { assertTrue("the IME starts visible", it.imeVisible()) }
    }

    /** Calls `dismiss`, whose action waits on the paused main looper; its result once run. */
    private fun dismissLater(session: ExactKeyboardSession): () -> Result<Unit>? {
        var result: Result<Unit>? = null
        val dismiss: suspend () -> Unit = { session.dismiss(foreground, ExactKeyboard_DismissArgs) }
        dismiss.startCoroutine(Continuation(EmptyCoroutineContext) { result = it })
        return { result }
    }

    @Test
    fun focusMovedToTheOtherRootKeepsTheImeVisible() {
        val page = page()
        val result = dismissLater(page.session)
        assertNull("the dismiss ran before its posted action", result())
        assertTrue(page.inputB.requestFocus())
        idle()
        assertSame(page.inputB, page.activity.window.currentFocus)
        assertTrue(result()!!.isSuccess)
        assertTrue("another root's IME was dismissed", page.imeVisible())
        assertEquals(emptyList<KeyboardMetrics>(), page.published)
        page.session.destroy(1)
    }

    @Test
    fun focusKeptInTheOwningRootDismissesTheIme() {
        val page = page()
        val result = dismissLater(page.session)
        idle()
        assertSame(page.inputA, page.activity.window.currentFocus)
        assertTrue(result()!!.isSuccess)
        assertFalse("the owning root's IME stayed visible", page.imeVisible())
        assertEquals(listOf(KeyboardMetrics(visible = false, heightPx = 0, durationMs = 0)), page.published)
        page.session.destroy(1)
    }

    private companion object {
        fun idle() = shadowOf(Looper.getMainLooper()).idle()
    }
}
