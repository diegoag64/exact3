// Native Android session adapter for `@exact/local-auth`
// (LLP 1209.003 D1 row 4, LLP 1172.008 E2/E3/E7/E12).
// Conforms directly to generated `ExactLocalAuthCoreSlice` (`package exact.modules.exact_local_auth`).
package exact.modules.exact_local_auth

import android.os.Build
import androidx.biometric.BiometricManager
import androidx.biometric.BiometricManager.Authenticators
import androidx.biometric.BiometricPrompt
import androidx.core.content.ContextCompat
import androidx.fragment.app.FragmentActivity
import exact.runtime.CallContext
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.suspendCancellableCoroutine

/**
 * Session-scoped Android BiometricPrompt adapter conforming to [ExactLocalAuthCoreSlice] (P12).
 */
class ExactLocalAuthSession(
    private val activity: FragmentActivity,
) : ExactLocalAuthCoreSlice, AutoCloseable {
    companion object {
        const val PACKAGE_ID: String = "@exact/local-auth"
        const val SLICE_NAME: String = "core"
    }

    private val destroyed = AtomicBoolean(false)
    private val activePrompt = AtomicReference<BiometricPrompt?>(null)
    private val inFlight = AtomicBoolean(false)

    override suspend fun canAuthenticate(
        context: CallContext,
        args: ExactLocalAuth_CanAuthenticateArgs,
    ): LocalAuthCapabilities {
        ensureAlive()
        args.validate()
        val manager = BiometricManager.from(activity.applicationContext)
        val strong = manager.canAuthenticate(Authenticators.BIOMETRIC_STRONG) ==
            BiometricManager.BIOMETRIC_SUCCESS
        val weak = !strong &&
            manager.canAuthenticate(Authenticators.BIOMETRIC_WEAK) ==
            BiometricManager.BIOMETRIC_SUCCESS
        val deviceCred = manager.canAuthenticate(Authenticators.DEVICE_CREDENTIAL) ==
            BiometricManager.BIOMETRIC_SUCCESS
        val strength = when {
            strong -> BiometricStrength.STRONG_CLASS3
            weak -> BiometricStrength.WEAK_CLASS2
            else -> BiometricStrength.NONE
        }
        return LocalAuthCapabilities(
            biometry = strength,
            canProtectSecrets = strong || deviceCred,
        )
    }

    override suspend fun authenticate(
        context: CallContext,
        args: ExactLocalAuth_AuthenticateArgs,
    ): Boolean {
        ensureAlive()
        args.validate()
        require(context.foreground) { "FOREGROUND_REQUIRED: authenticate requires foreground session state" }
        require(context.userActivation) {
            "USER_ACTIVATION_REQUIRED: authenticate requires user activation"
        }
        require(args.reason.isNotBlank()) { "INVALID_ARGUMENT: localized reason must be non-empty" }

        if (!inFlight.compareAndSet(false, true)) {
            throw IllegalStateException("Busy: biometric prompt already active")
        }

        val executor = ContextCompat.getMainExecutor(activity)
        try {
            return suspendCancellableCoroutine { continuation ->
                continuation.invokeOnCancellation {
                    activePrompt.getAndSet(null)?.cancelAuthentication()
                }
                executor.execute {
                    if (destroyed.get()) {
                        if (continuation.isActive) {
                            continuation.resumeWithException(
                                IllegalStateException("$PACKAGE_ID session is destroyed"),
                            )
                        }
                        return@execute
                    }
                    try {
                        val callback = object : BiometricPrompt.AuthenticationCallback() {
                            override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                                activePrompt.set(null)
                                if (!continuation.isActive) return
                                if (!destroyed.get()) {
                                    continuation.resume(true)
                                } else {
                                    continuation.resumeWithException(
                                        IllegalStateException("$PACKAGE_ID session is destroyed"),
                                    )
                                }
                            }

                            override fun onAuthenticationError(errorCode: Int, errString: CharSequence) {
                                activePrompt.set(null)
                                if (!continuation.isActive) return
                                val code = when (errorCode) {
                                    BiometricPrompt.ERROR_USER_CANCELED,
                                    BiometricPrompt.ERROR_CANCELED,
                                    BiometricPrompt.ERROR_NEGATIVE_BUTTON,
                                    -> "UserCancelled"
                                    BiometricPrompt.ERROR_LOCKOUT,
                                    BiometricPrompt.ERROR_LOCKOUT_PERMANENT,
                                    -> "BiometryLockedOut"
                                    else -> "LocalAuthFailed"
                                }
                                continuation.resumeWithException(IllegalStateException("$code: $errString"))
                            }
                        }

                        val prompt = BiometricPrompt(activity, executor, callback)
                        activePrompt.set(prompt)
                        if (destroyed.get() || !continuation.isActive) {
                            activePrompt.compareAndSet(prompt, null)
                            prompt.cancelAuthentication()
                            if (continuation.isActive) {
                                continuation.resumeWithException(
                                    IllegalStateException("$PACKAGE_ID session is destroyed"),
                                )
                            }
                            return@execute
                        }

                        val builder = BiometricPrompt.PromptInfo.Builder()
                            .setTitle(args.reason)
                        // API 28-29 does not allow combining BIOMETRIC_STRONG with DEVICE_CREDENTIAL.
                        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                            builder.setAllowedAuthenticators(
                                Authenticators.BIOMETRIC_STRONG or Authenticators.DEVICE_CREDENTIAL,
                            )
                        } else {
                            builder.setAllowedAuthenticators(
                                Authenticators.BIOMETRIC_WEAK or Authenticators.DEVICE_CREDENTIAL,
                            )
                        }
                        prompt.authenticate(builder.build())
                    } catch (t: Throwable) {
                        activePrompt.set(null)
                        if (continuation.isActive) {
                            continuation.resumeWithException(t)
                        }
                    }
                }
            }
        } finally {
            activePrompt.set(null)
            inFlight.set(false)
        }
    }

    override fun destroy(sessionId: Long) {
        if (!destroyed.compareAndSet(false, true)) {
            return
        }
        val prompt = activePrompt.getAndSet(null)
        if (prompt != null) {
            ContextCompat.getMainExecutor(activity).execute {
                runCatching { prompt.cancelAuthentication() }
            }
        }
    }

    override fun close() = destroy(0L)

    private fun ensureAlive() {
        check(!destroyed.get()) { "$PACKAGE_ID session is destroyed" }
    }
}
