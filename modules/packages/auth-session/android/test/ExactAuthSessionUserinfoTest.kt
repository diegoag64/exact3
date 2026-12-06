// JVM unit test for the Android `@exact/auth-session` adapter's URL validation. `Uri.parse`
// is an Android framework class, so the test runs under Robolectric.
package exact.modules.exact_auth_session

import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class ExactAuthSessionUserinfoTest {
    @Test
    fun refusesUserinfoThatSpoofsALoopbackHost() {
        for (bad in listOf(
            "http://localhost@evil.com/auth",
            "http://localhost:80@evil.com/auth",
            "http://127.0.0.1@evil.com/auth",
            "https://user@idp.exact.example/auth",
            "https://user:pw@idp.exact.example/auth",
            "http://localhost.evil.com:8080/auth",
            "http://evil.example/auth",
        )) {
            val err = assertThrows(IllegalArgumentException::class.java) {
                ExactAuthSessionSlice.validateAuthUrl(bad)
            }
            assertEquals(true, err.message?.startsWith("InvalidUrl"))
        }
    }

    @Test
    fun acceptsHttpsAndStrictLoopback() {
        for (good in listOf(
            "https://idp.exact.example/auth",
            "http://127.0.0.1:8080/auth",
            "http://localhost/auth",
        )) {
            ExactAuthSessionSlice.validateAuthUrl(good)
        }
    }
}
