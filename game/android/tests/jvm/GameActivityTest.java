package dev.exact.shell;

import android.os.Bundle;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.WindowInsets;
import dev.exact.game.ExactGameActivity;

public final class GameActivityTest {
    public static void main(String[] args) {
        ExactGameActivity activity = new ExactGameActivity();
        activity.onCreate(new Bundle());
        SurfaceView view = activity.contentView;
        SurfaceHolder first = view.getHolder();
        view.dispatchSurfaceCreated(first);
        if (!args[0].equals("unsized")) {
            view.dispatchSurfaceChanged(first, 7, 1080, 2400);
            WindowInsets insets = new WindowInsets(47);
            if (view.dispatchApplyWindowInsets(insets) != insets) throw new AssertionError("insets were replaced");
        }
        if (args[0].equals("overlap")) {
            SurfaceHolder second = view.newHolder();
            view.dispatchSurfaceCreated(second);
            view.dispatchSurfaceChanged(second, 7, 720, 1600);
            view.dispatchSurfaceDestroyed(first);
            view.dispatchSurfaceChanged(second, 7, 800, 1600);
            view.dispatchSurfaceDestroyed(second);
        } else if (args[0].equals("close-first")) {
            activity.onDestroy();
            view.dispatchSurfaceDestroyed(first);
        } else {
            view.dispatchSurfaceDestroyed(first);
        }
        if (!args[0].equals("close-first")) activity.onDestroy();
        System.out.println("end");
    }
}
