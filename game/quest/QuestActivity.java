package dev.exact.quest;

import android.app.Activity;
import android.opengl.*;
import android.content.pm.PackageManager;
import android.util.Log;
import java.io.File;
import java.io.IOException;
import java.util.Arrays;
import android.os.Bundle;
import android.view.WindowManager;
import static android.opengl.EGL14.*;

/** The session and EGL objects live on one thread, including during a system menu. */
public final class QuestActivity extends Activity {
    static { System.loadLibrary("game"); }
    private static final Object SESSION = new Object();
    private Thread renderer;
    private volatile boolean destroyed;
    private native void run(long display, long config, long context);

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        renderer = new Thread(() -> {
            synchronized (SESSION) {
                if (destroyed) return;
                Process metrics = startMetrics();
                try {
                    render();
                } finally {
                    if (metrics != null) metrics.destroy();
                }
            }
        }, "Exact OpenXR");
        renderer.start();
    }

    @Override public void onDestroy() {
        destroyed = true;
        try {
            if (renderer != null) renderer.join(250);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
        super.onDestroy();
    }

    // A development build can keep its own OpenXR and VrApi records even
    // when no USB host is connected. No storage or READ_LOGS permission.
    private Process startMetrics() {
        try {
            Bundle meta = getPackageManager().getApplicationInfo(
                    getPackageName(), PackageManager.GET_META_DATA).metaData;
            if (meta == null || !meta.getBoolean("dev.exact.quest.performanceLog")) return null;
            File dir = new File(getNoBackupFilesDir(), "performance");
            if (!dir.isDirectory() && !dir.mkdirs()) throw new IOException("no log directory");
            File[] prior = dir.listFiles(f -> f.getName().matches("xr-[0-9]+-[0-9]+[.]log"));
            if (prior != null) {
                Arrays.sort(prior);
                for (int i = 0; i < prior.length - 7; i++) {
                    new File(prior[i].getPath() + ".1").delete();
                    prior[i].delete();
                }
            }
            int pid = android.os.Process.myPid();
            File out = new File(dir, "xr-" + System.currentTimeMillis() + "-" + pid + ".log");
            Process process = new ProcessBuilder("/system/bin/logcat", "-b", "main",
                    "--pid=" + pid, "-T", "1", "-v", "epoch", "-f", out.getPath(),
                    "-r", "2048", "-n", "1", "-s", "exact-xr:I", "VrApi:I").start();
            Log.i("exact-xr", "performance log " + out.getName());
            return process;
        } catch (IOException | PackageManager.NameNotFoundException | SecurityException e) {
            Log.w("exact-xr", "Performance capture unavailable", e);
            return null;
        }
    }

    private void render() {
        EGLDisplay display = eglGetDisplay(EGL_DEFAULT_DISPLAY);
        require(eglInitialize(display, null, 0, null, 0));
        int[] attrs = { EGL_RENDERABLE_TYPE, 0x40, EGL_SURFACE_TYPE, EGL_PBUFFER_BIT,
            EGL_RED_SIZE,8,EGL_GREEN_SIZE,8,EGL_BLUE_SIZE,8,EGL_ALPHA_SIZE,8,EGL_NONE };
        EGLConfig[] configs = new EGLConfig[1];
        int[] count = new int[1];
        require(eglChooseConfig(display,attrs,0,configs,0,1,count,0) && count[0] > 0);
        EGLConfig config = configs[0];
        EGLContext context = eglCreateContext(display,config,EGL_NO_CONTEXT,
                new int[]{EGL_CONTEXT_CLIENT_VERSION,3,EGL_NONE},0);
        EGLSurface surface = eglCreatePbufferSurface(display,config,
                new int[]{EGL_WIDTH,16,EGL_HEIGHT,16,EGL_NONE},0);
        require(eglMakeCurrent(display,surface,surface,context));
        try {
            run(display.getNativeHandle(),config.getNativeHandle(),context.getNativeHandle());
        } finally {
            eglMakeCurrent(display,EGL_NO_SURFACE,EGL_NO_SURFACE,EGL_NO_CONTEXT);
            eglDestroySurface(display,surface);
            eglDestroyContext(display,context);
            eglTerminate(display);
            if (!destroyed) runOnUiThread(this::finish);
        }
    }

    private static void require(boolean ok) {
        if (!ok) throw new IllegalStateException("EGL error " + eglGetError());
    }
}
