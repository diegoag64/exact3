// Native Android session adapter for `@exact/oauth`
// (LLP 1209.003 D1 row 2, LLP 1172.008 E2/E3/E7/E12).
// Conforms directly to generated `ExactOauthProtocolSlice` (`package exact.modules.exact_oauth`).
package exact.modules.exact_oauth

import exact.runtime.CallContext
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Base64
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.CompletableDeferred

data class ExchangeOutcome(
    val bundle: TokenBundle,
    val refreshToken: String?,
    val returnedState: String? = null,
)

interface OAuthTransport {
    fun signIn(
        issuer: String,
        codeChallenge: String,
        codeVerifier: String,
        state: String,
    ): ExchangeOutcome

    fun refresh(issuer: String, refreshToken: String): ExchangeOutcome

    fun revoke(issuer: String, token: String)
}

/**
 * Session-scoped Android OAuth 2.0 / OIDC PKCE adapter conforming to [ExactOauthProtocolSlice] (P12).
 */
class ExactOAuthSession(
    private val transport: OAuthTransport,
) : ExactOauthProtocolSlice, AutoCloseable {
    companion object {
        const val PACKAGE_ID: String = "@exact/oauth"
        const val SLICE_NAME: String = "protocol"
        private val RFC7636_VERIFIER_REGEX = Regex("^[A-Za-z0-9\\-._~]{43,128}$")

        fun generateRandomToken(): String {
            val bytes = ByteArray(32)
            SecureRandom().nextBytes(bytes)
            return Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)
        }

        fun generatePkceVerifier(): String = generateRandomToken()

        fun pkceS256Challenge(verifier: String): String {
            require(RFC7636_VERIFIER_REGEX.matches(verifier)) {
                "InvalidPkce: verifier must be 43..128 RFC 7636 unreserved ASCII chars"
            }
            val bytes = verifier.toByteArray(Charsets.US_ASCII)
            val digest = MessageDigest.getInstance("SHA-256").digest(bytes)
            return Base64.getUrlEncoder().withoutPadding().encodeToString(digest)
        }

        fun constantTimeEquals(a: String, b: String): Boolean {
            val ab = a.toByteArray(Charsets.UTF_8)
            val bb = b.toByteArray(Charsets.UTF_8)
            return MessageDigest.isEqual(ab, bb)
        }
    }

    private val destroyed = AtomicBoolean(false)
    private val lock = Any()
    private var issuer: String? = null
    private var refreshToken: String? = null
    private var rotationEpoch: Long = 0L
    private var authEpoch: Long = 0L
    private var nextFlightId: Long = 0L
    private var activeRefreshFlightId: Long? = null
    private var inFlightRefresh: CompletableDeferred<TokenBundle>? = null

    override suspend fun signIn(
        context: CallContext,
        args: ExactOauth_SignInArgs,
    ): TokenBundle {
        args.validate()
        // Starting a sign-in advances authEpoch and supersedes any in-flight refresh; the result
        // commits only if no later signIn, signOut or destroy advanced it again.
        val (capturedEpoch, supersededAtStart) = synchronized(lock) {
            ensureAlive()
            authEpoch += 1L
            val prev = inFlightRefresh
            inFlightRefresh = null
            activeRefreshFlightId = null
            Pair(authEpoch, prev)
        }
        supersededAtStart?.cancel()
        val verifier = generatePkceVerifier()
        val challenge = pkceS256Challenge(verifier)
        val state = generateRandomToken()
        val outcome = transport.signIn(
            issuer = args.issuer,
            codeChallenge = challenge,
            codeVerifier = verifier,
            state = state,
        )
        val returnedState = outcome.returnedState
            ?: throw IllegalStateException("StateMismatch: OAuth exchange missing returnedState")
        if (!constantTimeEquals(returnedState, state)) {
            throw IllegalStateException("StateMismatch: returned OAuth state did not match request state")
        }
        val superseded = synchronized(lock) {
            ensureAlive()
            if (authEpoch != capturedEpoch) {
                throw IllegalStateException("AuthEpochStale: signIn superseded by signOut or a newer signIn")
            }
            // A refresh admitted while this sign-in was pending used the previous token: fence it.
            authEpoch += 1L
            val prev = inFlightRefresh
            inFlightRefresh = null
            activeRefreshFlightId = null
            issuer = args.issuer
            refreshToken = outcome.refreshToken
            rotationEpoch += 1L
            prev
        }
        superseded?.cancel()
        return outcome.bundle
    }

    /** Coalesces concurrent callers onto one rotating refresh exchange fenced by [authEpoch]. */
    override suspend fun refresh(
        context: CallContext,
        args: ExactOauth_RefreshArgs,
    ): TokenBundle {
        args.validate()
        val flight = synchronized(lock) {
            ensureAlive()
            val existing = inFlightRefresh
            if (existing != null) {
                RefreshFlight(
                    deferred = existing,
                    isLeader = false,
                    issuer = null,
                    refreshToken = null,
                    capturedEpoch = authEpoch,
                    flightId = activeRefreshFlightId ?: 0L,
                )
            } else {
                val iss = issuer ?: error("NoRefreshToken: missing issuer")
                val rt = refreshToken ?: error("NoRefreshToken: no refresh token stored")
                val created = CompletableDeferred<TokenBundle>()
                nextFlightId += 1L
                val fid = nextFlightId
                activeRefreshFlightId = fid
                inFlightRefresh = created
                RefreshFlight(
                    deferred = created,
                    isLeader = true,
                    issuer = iss,
                    refreshToken = rt,
                    capturedEpoch = authEpoch,
                    flightId = fid,
                )
            }
        }
        if (!flight.isLeader) {
            return flight.deferred.await()
        }
        return try {
            val outcome = transport.refresh(flight.issuer!!, flight.refreshToken!!)
            synchronized(lock) {
                if (destroyed.get()) {
                    error("$PACKAGE_ID session is destroyed")
                }
                if (authEpoch != flight.capturedEpoch || activeRefreshFlightId != flight.flightId) {
                    throw IllegalStateException("AuthEpochStale: refresh superseded by signOut or new signIn")
                }
                if (outcome.refreshToken != null) {
                    refreshToken = outcome.refreshToken
                }
                rotationEpoch += 1L
                inFlightRefresh = null
                activeRefreshFlightId = null
            }
            flight.deferred.complete(outcome.bundle)
            outcome.bundle
        } catch (t: Throwable) {
            synchronized(lock) {
                if (activeRefreshFlightId == flight.flightId) {
                    inFlightRefresh = null
                    activeRefreshFlightId = null
                }
            }
            flight.deferred.completeExceptionally(t)
            throw t
        }
    }

    fun signOut() {
        val (iss, tok, pending) = synchronized(lock) {
            ensureAlive()
            authEpoch += 1L
            val prev = inFlightRefresh
            inFlightRefresh = null
            activeRefreshFlightId = null
            val currentIssuer = issuer
            val currentTok = refreshToken
            refreshToken = null
            Triple(currentIssuer, currentTok, prev)
        }
        pending?.cancel()
        if (iss != null && tok != null) {
            transport.revoke(iss, tok)
        }
    }

    override fun destroy(sessionId: Long) {
        if (!destroyed.compareAndSet(false, true)) {
            return
        }
        val pending = synchronized(lock) {
            authEpoch += 1L
            val prev = inFlightRefresh
            inFlightRefresh = null
            activeRefreshFlightId = null
            refreshToken = null
            issuer = null
            prev
        }
        pending?.cancel()
    }

    override fun close() = destroy(0L)

    private fun ensureAlive() {
        check(!destroyed.get()) { "$PACKAGE_ID session is destroyed" }
    }

    private data class RefreshFlight(
        val deferred: CompletableDeferred<TokenBundle>,
        val isLeader: Boolean,
        val issuer: String?,
        val refreshToken: String?,
        val capturedEpoch: Long,
        val flightId: Long,
    )
}
