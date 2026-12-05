package dev.exact.shell;

import android.app.AlertDialog;
import android.os.Bundle;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.WindowInsets;

public final class ActivityStatusTest {
    private static native int openCalls();
    private static native String lifecycleCalls();
    private static native boolean openedWithDefaultGame();
    private static native int keyCalls();
    private static native int touchCalls();
    private static native int insetCalls();
    private static native int[] insetRectangles();
    private static native int surfaceCreateCalls();
    private static native int[] surfaceChange();
    private static native long[] holderCalls();
    private static native void reportLaunchFailure(ExactSurfaceActivity activity);
    private static native void reportReady(ExactSurfaceActivity activity);
    private static native void reportFrameFailure(ExactSurfaceActivity activity);

    public static void main(String[] args) throws InterruptedException {
        if (args[0].equals("fingerprint")) {
            rejectFingerprintMismatch();
            return;
        }
        ExactSurfaceActivity activity = new ExactSurfaceActivity();
        if (args[0].equals("lifecycle") || args[0].equals("default")) {
            boolean defaultGame = args[0].equals("default");
            if (!defaultGame) activity.getIntent().putExtra("game", "accepted");
            activity.onCreate(new Bundle());
            check(activity.contentView != null, "launch did not install a view");
            check(openedWithDefaultGame() == defaultGame, "nativeOpen received the wrong game selection");
            activity.onStart();
            activity.onWindowFocusChanged(true);
            activity.onResume();
            activity.onWindowFocusChanged(false);
            activity.onPause();
            activity.onStop();
            activity.onDestroy();
            String calls = lifecycleCalls();
            check("open;start:1;focus=true:1;resume:1;focus=false:1;pause:1;stop:1;destroy:1;".equals(calls),
                    "wrong JNI lifecycle order: " + calls);
            return;
        }
        if (args[0].equals("holders")) {
            activity.getIntent().putExtra("game", "accepted");
            activity.onCreate(new Bundle());
            checkHolders(activity.contentView);
            return;
        }
        if (args[0].equals("insets") || args[0].equals("extent")) {
            activity.getIntent().putExtra("game", "accepted");
            activity.onCreate(new Bundle());
            if (args[0].equals("insets")) checkInsets(activity);
            else checkExtent(activity);
            return;
        }
        if (args[0].equals("launch")) {
            activity.getIntent().putExtra("game", "refuse");
            activity.onCreate(new Bundle());
            check(activity.contentView == null, "refused launch installed a view");
            expectDialog(activity, "Choose a supported game.");
        } else if (args[0].equals("worker-launch")) {
            activity.getIntent().putExtra("game", "refuse-from-worker");
            activity.onCreate(new Bundle());
            check(activity.contentView != null, "worker launch did not return a live handle");
            activity.onStart();
            check("open;start:7;".equals(lifecycleCalls()), "worker launch lost its handle");
            activity.runMainCallbacks();
            check(activity.shownDialog == null && !activity.isFinishing(), "launch refused before the worker ran");
            activity.onResume();
            activity.onWindowFocusChanged(true);
            checkInputDisabled(activity);
            Thread worker = new Thread(() -> reportLaunchFailure(activity), "mount-worker");
            worker.start();
            worker.join();
            expectDialog(activity, "Choose a supported game.");
            checkInputDisabled(activity);
        } else if (args[0].equals("frame")) {
            activity.getIntent().putExtra("game", "accepted");
            activity.onCreate(new Bundle());
            check(activity.contentView != null, "accepted launch did not install a view");
            activity.onResume();
            activity.onWindowFocusChanged(true);
            KeyEvent key = new KeyEvent();
            MotionEvent touch = new MotionEvent();
            check(!activity.dispatchKeyEvent(key) && keyCalls() == 0,
                    "key reached native before the ready callback");
            check(!activity.contentView.dispatchTouchEvent(touch) && touchCalls() == 0,
                    "touch was handled before the ready callback");
            Thread ready = new Thread(() -> reportReady(activity), "frame-ready");
            ready.start();
            ready.join();
            check(!activity.dispatchKeyEvent(key) && keyCalls() == 0,
                    "key reached native before the main thread ran readiness");
            check(!activity.contentView.dispatchTouchEvent(touch) && touchCalls() == 0,
                    "touch was handled before the main thread ran readiness");
            activity.runMainCallbacks();
            check(activity.shownDialog == null, "successful launch showed a dialog");
            check(activity.dispatchKeyEvent(key) && keyCalls() == 1,
                    "key did not reach native once after main-thread readiness");
            boolean handled = activity.contentView.dispatchTouchEvent(touch);
            check(touchCalls() == 1, "touch did not reach native once after main-thread readiness");
            check(handled, "touch listener did not propagate the native result");
            handled = activity.contentView.dispatchTouchEvent(touch);
            check(touchCalls() == 2, "second touch did not reach native after readiness");
            check(!handled, "touch listener did not propagate the native refusal");
            activity.onWindowFocusChanged(false);
            check(!activity.dispatchKeyEvent(key) && keyCalls() == 2,
                    "native admitted a key after window focus loss");
            check(!activity.contentView.dispatchTouchEvent(touch) && touchCalls() == 3,
                    "native admitted a touch after window focus loss");
            activity.onWindowFocusChanged(true);
            check(activity.dispatchKeyEvent(key) && keyCalls() == 3,
                    "native did not resume admission after focus returned");
            activity.onPause();
            check(!activity.dispatchKeyEvent(key) && keyCalls() == 4,
                    "native admitted a key while the Activity was paused");
            Thread frame = new Thread(() -> reportFrameFailure(activity), "frame");
            frame.start();
            frame.join();
            expectDialog(activity, "Restore the Android display surface.");
        } else {
            throw new AssertionError("Unknown Activity status case " + args[0]);
        }
        System.out.println(args[0] + " displayed the exact failure and finished on dismissal");
    }

    private static void checkInputDisabled(ExactSurfaceActivity activity) {
        check(!activity.dispatchKeyEvent(new KeyEvent()) && keyCalls() == 0,
                "key reached native before worker launch readiness");
        check(!activity.contentView.dispatchTouchEvent(new MotionEvent()) && touchCalls() == 0,
                "touch reached native before worker launch readiness");
    }

    private static void checkInsets(ExactSurfaceActivity activity) {
        WindowInsets valid = new WindowInsets(12);
        check(activity.contentView.dispatchApplyWindowInsets(valid) == valid,
                "listener did not return the initial WindowInsets");
        check(insetCalls() == 1, "initial inset did not reach native");
        int[] expected = {12, 13, 14, 15, 21, 22, 23, 24, 31, 32, 33, 34, 41, 42, 43, 44};
        check(java.util.Arrays.equals(insetRectangles(), expected),
                "JNI did not receive status, navigation, caption and cutout in order");
        WindowInsets negative = new WindowInsets(-1);
        check(activity.contentView.dispatchApplyWindowInsets(negative) == negative,
                "listener did not return the refused WindowInsets");
        check(insetCalls() == 2 && java.util.Arrays.equals(insetRectangles(), expected),
                "negative inset replaced the previous rectangles");
        activity.runMainCallbacks();
        check(activity.shownDialog == null && !activity.isFinishing(), "inset refusal ended the Activity");
    }

    private static void checkExtent(ExactSurfaceActivity activity) {
        activity.contentView.dispatchSurfaceCreated();
        check(surfaceCreateCalls() == 1, "surfaceCreated did not reach native once");
        activity.contentView.dispatchSurfaceChanged(7, 100, 200);
        int[] changed = surfaceChange();
        check(changed[0] == 1, "surfaceChanged did not reach native once");
        check(changed[1] == 100 && changed[2] == 200,
                "surfaceChanged delivered " + changed[1] + " x " + changed[2]);
        activity.contentView.dispatchSurfaceChanged(7, -1, 200);
        changed = surfaceChange();
        check(changed[0] == 2 && changed[1] == 100 && changed[2] == 200,
                "negative holder width replaced the previous extent");
        activity.runMainCallbacks();
        check(activity.shownDialog == null && !activity.isFinishing(), "holder refusal ended the Activity");
    }

    private static void checkHolders(SurfaceView view) {
        SurfaceHolder first = view.getHolder();
        SurfaceHolder second = view.newHolder();
        view.dispatchSurfaceCreated(first);
        view.dispatchSurfaceChanged(first, 7, 100, 200);
        long[] calls = holderCalls();
        long a = calls[0];
        check(a != 0 && calls[1] == a, "first size did not name its holder");

        view.dispatchSurfaceCreated(second);
        long b = holderCalls()[0];
        check(b != 0 && b != a, "replacement reused the first holder token");
        view.dispatchSurfaceDestroyed(first);
        calls = holderCalls();
        check(calls[2] == 1, "surfaceDestroyed did not reach native once");
        check(calls[3] == a && calls[4] == 1, "destruction did not name the first holder and Activity");

        view.dispatchSurfaceChanged(first, 7, 11, 12);
        check(surfaceChange()[0] == 1, "late size for a destroyed holder reached native");
        view.dispatchSurfaceChanged(second, 7, 120, 240);
        calls = holderCalls();
        check(calls[1] == b && calls[5] == 2, "replacement size did not use its token and the returned handle");
        int[] changed = surfaceChange();
        check(changed[0] == 2 && changed[1] == 120 && changed[2] == 240,
                "replacement size did not reach native");
        view.dispatchSurfaceDestroyed(second);
        calls = holderCalls();
        check(calls[2] == 2 && calls[3] == b && calls[4] == 2, "replacement destruction reached the wrong holder");
        view.dispatchSurfaceCreated(view.newHolder());
        check(surfaceCreateCalls() == 2, "zero handle did not stop holder callbacks");
    }

    private static void rejectFingerprintMismatch() {
        try {
            ExactSurfaceActivity activity = new ExactSurfaceActivity();
            activity.getIntent().putExtra("game", "accepted");
            activity.onCreate(new Bundle());
        } catch (LinkageError error) {
            check(error.getClass() == LinkageError.class, "unexpected linkage error " + error);
            check("Exact surface boundary differs. Rebuild the Activity and native library together."
                    .equals(error.getMessage()), "unexpected linkage error " + error);
            check(openCalls() == 0, "nativeOpen ran before the fingerprint refusal");
            System.out.println("fingerprint mismatch raised LinkageError before nativeOpen");
            return;
        }
        throw new AssertionError("fingerprint mismatch reached nativeOpen " + openCalls() + " time(s)");
    }

    private static void expectDialog(ExactSurfaceActivity activity, String reason) {
        check(activity.shownDialog == null, "dialog bypassed the main executor");
        activity.runMainCallbacks();
        AlertDialog dialog = activity.shownDialog;
        check(dialog != null, "no dialog was shown for " + reason);
        check(reason.equals(dialog.message), "dialog message differs: " + dialog.message);
        check(activity.finishCalls == 0, "Activity finished before dismissal");
        dialog.dismiss();
        check(activity.finishCalls == 1, "dismissal did not finish the Activity once");
    }

    private static void check(boolean condition, String reason) {
        if (!condition) throw new AssertionError(reason);
    }
}
