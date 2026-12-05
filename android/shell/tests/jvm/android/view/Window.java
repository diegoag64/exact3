package android.view;

public final class Window {
    public void setDecorFitsSystemWindows(boolean fits) {}
    public WindowManager.LayoutParams getAttributes() { return new WindowManager.LayoutParams(); }
    public void setAttributes(WindowManager.LayoutParams attributes) {}
    public WindowInsetsController getInsetsController() { return new WindowInsetsController(); }
}
