// Native Android session adapter for `@exact/sign-in` (`google` slice)
// (LLP 1209.003 D1 row 3, LLP 1172.008 E2/E3/E7/E12).
// Conforms directly to generated `ExactSignInGoogleSlice` (`package exact.modules.exact_sign_in`).
package exact.modules.exact_sign_in

import android.content.Context
import android.os.CancellationSignal
import androidx.core.content.ContextCompat
import androidx.credentials.ClearCredentialStateRequest
import androidx.credentials.CredentialManager
import androidx.credentials.CredentialManagerCallback
import androidx.credentials.GetCredentialRequest
import androidx.credentials.GetCredentialResponse
import androidx.credentials.exceptions.GetCredentialException
import com.google.android.libraries.identity.googleid.GetGoogleIdOption
import com.google.android.libraries.identity.googleid.GoogleIdTokenCredential
import exact.runtime.CallContext
import java.security.MessageDigest
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.suspendCancellableCoroutine

/**
 * Session-scoped Android Google Credential Manager adapter conforming to [ExactSignInGoogleSlice].
 */
class ExactSignInSession(
    private val context: Context,
    private val googleServerClientId: String,
) : ExactSignInGoogleSlice, AutoCloseable {
    companion object {
        const val PACKAGE_ID: String = "@exact/sign-in"
        const val SLICE_NAME: String = "google"

        fun hashNonceSha256Hex(rawNonce: String): String {
            val bytes = rawNonce.toByteArray(Charsets.UTF_8)
            require(bytes.size in 16..256) { "InvalidNonce: nonce must be 16..256 bytes" }
            val digest = MessageDigest.getInstance("SHA-256").digest(bytes)
            return digest.joinToString("") { "%02x".format(it) }
        }
    }

    private val destroyed = AtomicBoolean(false)
    private val activeCancel = AtomicReference<CancellationSignal?>(null)
    private val revokedUsers = ConcurrentHashMap.newKeySet<String>()
    private val credentialManager = CredentialManager.create(context)

    override suspend fun signInWithGoogle(
        context: CallContext,
        args: ExactSignIn_SignInWithGoogleArgs,
    ): SignInCredential {
        ensureAlive()
        args.validate()
        require(context.foreground) { "FOREGROUND_REQUIRED: signInWithGoogle requires foreground state" }
        require(context.userActivation) {
            "USER_ACTIVATION_REQUIRED: signInWithGoogle requires user activation"
        }
        require(googleServerClientId.isNotBlank()) {
            "ClientIdGrantDenied: missing google.serverClientId"
        }
        val hashedNonce = hashNonceSha256Hex(args.nonce)

        val signal = CancellationSignal()
        check(activeCancel.compareAndSet(null, signal)) { "Busy: google-sheet already active" }
        try {
            val option = GetGoogleIdOption.Builder()
                .setServerClientId(googleServerClientId)
                .setFilterByAuthorizedAccounts(false)
                .setNonce(hashedNonce)
                .build()
            val request = GetCredentialRequest.Builder()
                .addCredentialOption(option)
                .build()
            val response: GetCredentialResponse = suspendCancellableCoroutine { continuation ->
                continuation.invokeOnCancellation {
                    signal.cancel()
                }
                if (destroyed.get()) {
                    signal.cancel()
                    continuation.resumeWithException(IllegalStateException("$PACKAGE_ID session is destroyed"))
                    return@suspendCancellableCoroutine
                }
                val executor = ContextCompat.getMainExecutor(this.context)
                try {
                    credentialManager.getCredentialAsync(
                        this.context,
                        request,
                        signal,
                        executor,
                        object : CredentialManagerCallback<GetCredentialResponse, GetCredentialException> {
                            override fun onResult(result: GetCredentialResponse) {
                                if (continuation.isActive) {
                                    continuation.resume(result)
                                }
                            }

                            override fun onError(e: GetCredentialException) {
                                if (continuation.isActive) {
                                    continuation.resumeWithException(e)
                                }
                            }
                        },
                    )
                } catch (t: Throwable) {
                    signal.cancel()
                    if (continuation.isActive) {
                        continuation.resumeWithException(t)
                    }
                }
            }
            ensureAlive()
            val googleCred = GoogleIdTokenCredential.createFrom(response.credential.data)
            revokedUsers.remove(googleCred.id)
            return SignInCredential(
                provider = SignInProvider.GOOGLE,
                identityToken = googleCred.idToken,
                userId = googleCred.id,
            )
        } finally {
            activeCancel.compareAndSet(signal, null)
        }
    }

    suspend fun signOut(userId: String) {
        ensureAlive()
        revokedUsers.add(userId)
        credentialManager.clearCredentialState(ClearCredentialStateRequest())
    }

    override fun destroy(sessionId: Long) {
        if (!destroyed.compareAndSet(false, true)) {
            return
        }
        activeCancel.getAndSet(null)?.cancel()
        revokedUsers.clear()
    }

    override fun close() = destroy(0L)

    private fun ensureAlive() {
        check(!destroyed.get()) { "$PACKAGE_ID session is destroyed" }
    }
}
