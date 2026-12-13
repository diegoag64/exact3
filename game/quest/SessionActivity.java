package dev.exact.quest;

import android.app.Activity;
import android.content.pm.PackageManager;
import android.util.Log;
import java.io.File;
import java.io.IOException;
import java.util.Arrays;
import android.os.Bundle;

/** Development diagnostics shared by both graphics hosts. */
abstract class SessionActivity extends Activity {
    protected int recordingFd = -1;

    // Only run-as can arm a debug launch. An exported activity intent cannot.
    private android.os.ParcelFileDescriptor recording() {
        File dir = getNoBackupFilesDir();
        if ((getApplicationInfo().flags & android.content.pm.ApplicationInfo.FLAG_DEBUGGABLE) == 0
                || !new File(dir, "record-next").delete()) return null;
        try {
            return android.os.ParcelFileDescriptor.open(new File(dir, "session.xrt"),
                    android.os.ParcelFileDescriptor.MODE_CREATE |
                    android.os.ParcelFileDescriptor.MODE_WRITE_ONLY |
                    android.os.ParcelFileDescriptor.MODE_TRUNCATE);
        } catch (IOException e) {
            Log.w("exact-xr", "Cannot open session recording", e);
            return null;
        }
    }
    // A development build can keep its own OpenXR and VrApi records even
    // when no USB host is connected. No storage or READ_LOGS permission.
    private Process startMetrics() {
        if ((getApplicationInfo().flags & android.content.pm.ApplicationInfo.FLAG_DEBUGGABLE) == 0) return null;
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

    // The native host duplicates the descriptor before returning. Neither
    // the UI thread nor a replacement activity owns the recording worker.
    final void runSession(Runnable render) {
        Process metrics = startMetrics();
        try (android.os.ParcelFileDescriptor trace = recording()) {
            recordingFd = trace == null ? -1 : trace.getFd();
            render.run();
        } catch (IOException e) {
            Log.w("exact-xr", "Cannot close session recording", e);
        } finally {
            recordingFd = -1;
            if (metrics != null) metrics.destroy();
        }
    }
}
