package dev.exact.shell;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.res.AssetManager;
import android.content.res.Configuration;
import android.graphics.Insets;
import android.os.Bundle;
import android.util.Log;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.Surface;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import java.util.IdentityHashMap;

public class ExactSurfaceActivity extends Activity implements SurfaceHolder.Callback {
    private static final long BOUNDARY_FINGERPRINT = 0xbbe7fba77d854d6eL;

    static {
        System.loadLibrary("exact_surface");
        if (nativeBoundaryFingerprint() != BOUNDARY_FINGERPRINT) {
            throw new LinkageError("Exact surface boundary differs. Rebuild the Activity and native library together.");
        }
    }

    private static native long nativeBoundaryFingerprint();
    private static native long nativeOpen(ExactSurfaceActivity activity, String game, AssetManager assets, String filesDir);
    private static native void nativeSurfaceCreated(long handle, long holder, Surface surface);
    private static native void nativeSurfaceChanged(long handle, long holder, int format, int width, int height, float density);
    private static native long nativeSurfaceDestroyed(long handle, long holder);
    private static native void nativeInsets(long handle, Insets status, Insets navigation, Insets caption, Insets cutout, float density);
    private static native void nativeStart(long handle);
    private static native void nativeStop(long handle);
    private static native void nativePause(long handle);
    private static native void nativeResume(long handle);
    private static native long nativeDestroy(long handle);
    private static native void nativeWindowFocus(long handle, boolean focused);
    private static native void nativeTrimMemory(long handle, int level);
    private static native boolean nativeTouch(long handle, MotionEvent event);
    private static native boolean nativeKey(long handle, KeyEvent event);

    private long handle;
    private long nextHolder;
    private final IdentityHashMap<SurfaceHolder, Long> holders = new IdentityHashMap<>();
    private SurfaceView view;
    private boolean ready;
    private AlertDialog failureDialog;

    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        handle = nativeOpen(this, getIntent().getStringExtra("game"), getAssets(), getFilesDir().getAbsolutePath());
        if (handle == 0) return;
        getWindow().setDecorFitsSystemWindows(false);
        WindowManager.LayoutParams attributes = getWindow().getAttributes();
        attributes.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS;
        getWindow().setAttributes(attributes);

        view = new SurfaceView(this);
        view.getHolder().addCallback(this);
        view.setOnTouchListener((surface, event) -> ready && handle != 0 && nativeTouch(handle, event));
        view.setOnApplyWindowInsetsListener((surface, insets) -> {
            try {
                nativeInsets(handle,
                        insets.getInsetsIgnoringVisibility(WindowInsets.Type.statusBars()),
                        insets.getInsetsIgnoringVisibility(WindowInsets.Type.navigationBars()),
                        insets.getInsetsIgnoringVisibility(WindowInsets.Type.captionBar()),
                        insets.getInsetsIgnoringVisibility(WindowInsets.Type.displayCutout()),
                        density());
            } catch (IllegalStateException refused) {
                reportViewRefusal(refused);
            }
            return insets;
        });
        setContentView(view);

        WindowInsetsController controller = getWindow().getInsetsController();
        controller.setSystemBarsBehavior(WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
        controller.hide(WindowInsets.Type.systemBars());
    }

    private void onNativeStatus(String failure) {
        getMainExecutor().execute(() -> {
            if (isDestroyed() || isFinishing() || failureDialog != null) return;
            ready = failure == null;
            if (ready) return;
            failureDialog = new AlertDialog.Builder(this)
                    .setMessage(failure)
                    .setPositiveButton(android.R.string.ok, null)
                    .create();
            failureDialog.setOnDismissListener(dialog -> finish());
            failureDialog.show();
        });
    }

    private float density() {
        return getResources().getDisplayMetrics().density;
    }

    private static void reportViewRefusal(IllegalStateException refused) {
        Log.w("ExactSurfaceActivity", refused.getMessage());
    }

    @Override public void surfaceCreated(SurfaceHolder holder) {
        if (handle == 0 || holders.containsKey(holder)) return;
        long token = ++nextHolder;
        holders.put(holder, token);
        nativeSurfaceCreated(handle, token, holder.getSurface());
    }

    @Override public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {
        Long token = holders.get(holder);
        try {
            if (handle != 0 && token != null) nativeSurfaceChanged(handle, token, format, width, height, density());
        } catch (IllegalStateException refused) {
            reportViewRefusal(refused);
        }
    }

    @Override public void surfaceDestroyed(SurfaceHolder holder) {
        Long token = holders.remove(holder);
        if (handle != 0 && token != null) handle = nativeSurfaceDestroyed(handle, token);
    }

    @Override public void onConfigurationChanged(Configuration configuration) {
        super.onConfigurationChanged(configuration);
        if (view != null) view.requestApplyInsets();
    }

    @Override protected void onStart() {
        super.onStart();
        if (handle != 0) nativeStart(handle);
    }

    @Override protected void onStop() {
        if (handle != 0) nativeStop(handle);
        super.onStop();
    }

    @Override protected void onPause() {
        if (handle != 0) nativePause(handle);
        super.onPause();
    }

    @Override protected void onResume() {
        super.onResume();
        if (handle != 0) nativeResume(handle);
    }

    @Override protected void onDestroy() {
        if (view != null) {
            view.setOnApplyWindowInsetsListener(null);
            view.setOnTouchListener(null);
        }
        if (failureDialog != null) {
            failureDialog.setOnDismissListener(null);
            failureDialog.dismiss();
        }
        if (handle != 0) handle = nativeDestroy(handle);
        super.onDestroy();
    }

    @Override public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        if (handle != 0) nativeWindowFocus(handle, focused);
    }

    @Override public void onTrimMemory(int level) {
        super.onTrimMemory(level);
        if (handle != 0) nativeTrimMemory(handle, level);
    }

    @Override public boolean dispatchKeyEvent(KeyEvent event) {
        return (ready && handle != 0 && nativeKey(handle, event)) || super.dispatchKeyEvent(event);
    }
}
