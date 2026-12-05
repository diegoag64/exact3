package android.content.res;

public final class Resources {
    public static final class DisplayMetrics {
        public float density = 2.5f;
    }
    public DisplayMetrics getDisplayMetrics() { return new DisplayMetrics(); }
}
