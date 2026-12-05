#include "fixture_methods.h"
#include "dev_exact_shell_ExactSurfaceActivity.h"
#include <stdio.h>
#include <stdlib.h>

// Each callback waits for the Rust crossing to answer before Java proceeds.
static jlong answer(JNIEnv *env) {
    long long value;
    fflush(stdout);
    if (scanf("%lld", &value) != 1) {
        jclass eof = (*env)->FindClass(env, "java/io/EOFException");
        if (eof) (*env)->ThrowNew(env, eof, "The holder fixture closed the callback stream.");
        return 0;
    }
    return value;
}

JNIEXPORT jlong JNICALL fixture_nativeBoundaryFingerprint(
        JNIEnv *env, jclass type) {
    return BOUNDARY_FINGERPRINT;
}

JNIEXPORT jlong JNICALL fixture_nativeOpen(
        JNIEnv *env, jclass type, jobject activity, jstring game, jobject assets, jstring files) {
    puts("open");
    return answer(env);
}

JNIEXPORT void JNICALL fixture_nativeSurfaceCreated(
        JNIEnv *env, jclass type, jlong handle, jlong holder, jobject surface) {
    jint identity = 0;
    if (surface) {
        jclass surface_type = (*env)->GetObjectClass(env, surface);
        jfieldID field = (*env)->GetFieldID(env, surface_type, "identity", "I");
        if (!field) return;
        identity = (*env)->GetIntField(env, surface, field);
    }
    printf("created %lld %lld %d\n", (long long)handle, (long long)holder, identity);
    answer(env);
}

JNIEXPORT void JNICALL fixture_nativeSurfaceChanged(
        JNIEnv *env, jclass type, jlong handle, jlong holder, jint format, jint width, jint height, jfloat density) {
    printf("size %lld %lld %d %d %g\n", (long long)handle, (long long)holder, width, height, density);
    answer(env);
}

JNIEXPORT void JNICALL fixture_nativeInsets(
        JNIEnv *env, jclass type, jlong handle, jobject status, jobject navigation,
        jobject caption, jobject cutout, jfloat density) {
    jobject rectangles[] = {status, navigation, caption, cutout};
    const char *names[] = {"left", "top", "right", "bottom"};
    printf("insets %lld %g", (long long)handle, density);
    for (int rectangle = 0; rectangle < 4; rectangle++) {
        jclass insets_type = (*env)->GetObjectClass(env, rectangles[rectangle]);
        for (int side = 0; side < 4; side++) {
            jfieldID field = (*env)->GetFieldID(env, insets_type, names[side], "I");
            printf(" %d", (*env)->GetIntField(env, rectangles[rectangle], field));
        }
    }
    puts("");
    answer(env);
}

JNIEXPORT jlong JNICALL fixture_nativeSurfaceDestroyed(
        JNIEnv *env, jclass type, jlong handle, jlong holder) {
    printf("destroyed %lld %lld\n", (long long)handle, (long long)holder);
    return answer(env);
}

JNIEXPORT jlong JNICALL fixture_nativeDestroy(
        JNIEnv *env, jclass type, jlong handle) {
    printf("close %lld\n", (long long)handle);
    return answer(env);
}

// These callbacks are registered too. The holder fixture does not call them.
#define UNUSED_STAMP(name) \
    JNIEXPORT void JNICALL fixture_##name(JNIEnv *env, jclass type, jlong handle) { abort(); }
UNUSED_STAMP(nativeStart)
UNUSED_STAMP(nativeStop)
UNUSED_STAMP(nativePause)
UNUSED_STAMP(nativeResume)

JNIEXPORT void JNICALL fixture_nativeWindowFocus(JNIEnv *env, jclass type, jlong handle, jboolean focused) {
    abort();
}

JNIEXPORT void JNICALL fixture_nativeTrimMemory(JNIEnv *env, jclass type, jlong handle, jint level) {
    abort();
}

JNIEXPORT jboolean JNICALL fixture_nativeTouch(JNIEnv *env, jclass type, jlong handle, jobject event) {
    abort();
}

JNIEXPORT jboolean JNICALL fixture_nativeKey(JNIEnv *env, jclass type, jlong handle, jobject event) {
    abort();
}

static jint (*register_activity)(JavaVM *);

JNIEXPORT void fixture_set_registration(jint (*registration)(JavaVM *)) {
    register_activity = registration;
}

JNIEXPORT jint JNICALL JNI_OnLoad(JavaVM *vm, void *reserved) {
    if (!register_activity) abort();
    jint result = register_activity(vm);
    printf("registration %d\n", result);
    fflush(stdout);
    return result;
}
