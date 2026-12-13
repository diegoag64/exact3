package dev.exact.quest;

import android.app.Activity;
import android.os.Bundle;
import android.util.Log;
import android.view.WindowManager;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;

/** OpenXR owns the Vulkan swapchains. No Android window surface or EGL context. */
public final class QuestActivity extends Activity {
    static { System.loadLibrary("game"); }
    private static final Object SESSION = new Object();
    private volatile boolean destroyed;
    private byte[] cacheDir;

    private native void run(byte[] shaders);

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        new Thread(() -> {
            synchronized (SESSION) {
                if (destroyed) return;
                try (InputStream in = getAssets().open("shaders.vk")) {
                    ByteArrayOutputStream out = new ByteArrayOutputStream();
                    byte[] buffer = new byte[16384];
                    for (int n; (n = in.read(buffer)) != -1; ) out.write(buffer, 0, n);
                    java.io.File dir = getCacheDir();
                    if (dir != null) {
                        cacheDir = dir.getAbsolutePath().getBytes(java.nio.charset.StandardCharsets.UTF_8);
                    }
                    if (!destroyed) run(out.toByteArray());
                } catch (IOException e) {
                    Log.e("exact-xr", "Cannot read baked Vulkan shaders", e);
                } finally {
                    if (!destroyed) runOnUiThread(this::finish);
                }
            }
        }, "Exact OpenXR Vulkan").start();
    }

    @Override public void onDestroy() {
        // The old renderer exits before a replacement enters SESSION.
        destroyed = true;
        super.onDestroy();
    }
}
