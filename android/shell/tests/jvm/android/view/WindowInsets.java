package android.view;

import android.graphics.Insets;

public final class WindowInsets {
    private final Insets status;

    public WindowInsets(int statusLeft) { status = new Insets(statusLeft, 13, 14, 15); }

    public Insets getInsetsIgnoringVisibility(int types) {
        if (types == Type.statusBars()) return status;
        if (types == Type.navigationBars()) return new Insets(21, 22, 23, 24);
        if (types == Type.captionBar()) return new Insets(31, 32, 33, 34);
        if (types == Type.displayCutout()) return new Insets(41, 42, 43, 44);
        if (types == (Type.systemBars() | Type.displayCutout())) {
            return new Insets(Math.max(status.left, 41), 42, 43, 44);
        }
        throw new AssertionError("Unexpected inset type " + types);
    }
    public static final class Type {
        public static int statusBars() { return 1; }
        public static int navigationBars() { return 2; }
        public static int captionBar() { return 4; }
        public static int displayCutout() { return 8; }
        public static int systemBars() { return 7; }
    }
}
