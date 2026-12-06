// ExactModules: the runtime types every generated Kotlin slice interface and Android
// module adapter imports (LLP 1172.008 E3, E4, E9). They mirror
// `modules/apple-runtime/ExactModules.swift` field for field.
package exact.runtime

/** Who started a call. */
enum class CallOrigin {
    APP,
    USER_GESTURE,
    SYSTEM_WAKE,
    INTERNAL,
}

/** A resource lease the door granted. */
@JvmInline
value class LeaseId(val rawValue: Long)

/** Immutable per-call context passed explicitly to every operation (LLP 1172.008 E3, E9). */
data class CallContext(
    val sessionId: Long,
    val generation: Long,
    val owner: Long,
    val requestId: Long,
    val origin: CallOrigin,
    val userActivation: Boolean,
    val foreground: Boolean,
    val parentLease: LeaseId? = null,
    val presentationId: Long? = null,
)

/** Mandatory `(session, generation, owner, leaseId)` stamp on outliving platform callbacks (E4, E9). */
data class CallbackAuthority(
    val sessionId: Long,
    val generation: Long,
    val owner: Long,
    val requestId: Long,
    val leaseId: LeaseId?,
)

/** Generation-stamped, runtime-owned shared native object handle (LLP 1172.008 E9). */
data class ModuleHandleRef(
    val id: Long,
    val kind: String,
    val sessionId: Long,
    val generation: Long,
)
