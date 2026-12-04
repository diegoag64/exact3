// Thin declarative Android Activity shell (LLP 1183.014 N3, LLP 1183.026 A3).
// Decides no game or layout logic; forwards raw platform values and checks ABI_VERSION.
package dev.exact.game;

import android.app.Activity;
import android.os.Bundle;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.Surface;
import android.view.SurfaceHolder;
import android.view.SurfaceView;

public final class ExactGameActivity extends Activity implements SurfaceHolder.Callback {
    public static final int ABI_VERSION = 0x705A_743F;

    static {
        System.loadLibrary("exact_game_android");
        nativeVerifyAbi(ABI_VERSION);
    }

    private static native void nativeVerifyAbi(int abiVersion);
    private static native void nativeOnSurfaceCreated(long handle, Surface surface);
    private static native void nativeOnSurfaceChanged(long handle, int widthPx, int heightPx, float density);
    private static native void nativeOnSurfaceDestroyed(long handle);
    private static native void nativeOnLifecycle(long handle, int edge, long bootTimeNs);
    private static native void nativeOnFocusChanged(long handle, boolean hasFocus, long monoNs);
    private static native void nativeOnInsetsChanged(long handle, int topPx, int rightPx, int bottomPx, int leftPx, float density);
    private static native void nativeOnTouchBatch(long handle, MotionEvent event);
    private static native void nativeOnKeyEvent(long handle, KeyEvent event);
    private static native void nativeOnTrimMemory(long handle, int level);
    private static native void nativeOnThermalStatus(long handle, int status);

    private long handle = 0L;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        SurfaceView view = new SurfaceView(this);
        view.getHolder().addCallback(this);
        setContentView(view);
    }

    @Override
    public void surfaceCreated(SurfaceHolder holder) {
        nativeOnSurfaceCreated(handle, holder.getSurface());
    }

    @Override
    public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {
        float density = getResources().getDisplayMetrics().density;
        nativeOnSurfaceChanged(handle, width, height, density);
    }

    @Override
    public void surfaceDestroyed(SurfaceHolder holder) {
        nativeOnSurfaceDestroyed(handle);
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        nativeOnFocusChanged(handle, hasFocus, System.nanoTime());
    }

    @Override
    public void onTrimMemory(int level) {
        super.onTrimMemory(level);
        nativeOnTrimMemory(handle, level);
    }
}
