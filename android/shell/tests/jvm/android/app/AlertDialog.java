package android.app;

import java.util.function.Consumer;

public final class AlertDialog {
    private final Activity activity;
    private Consumer<AlertDialog> listener;
    public final String message;

    private AlertDialog(Activity activity, String message) {
        this.activity = activity;
        this.message = message;
    }

    public void show() {
        activity.requireMainThread();
        if (activity.shownDialog != null) throw new AssertionError("two dialogs were shown");
        activity.shownDialog = this;
    }

    public void setOnDismissListener(Consumer<AlertDialog> listener) {
        this.listener = listener;
    }

    public void dismiss() {
        activity.requireMainThread();
        if (activity.shownDialog != this) throw new AssertionError("dismissed a hidden dialog");
        activity.shownDialog = null;
        if (listener != null) listener.accept(this);
    }

    public static final class Builder {
        private final Activity activity;
        private String message;

        public Builder(Activity activity) { this.activity = activity; }
        public Builder setMessage(String message) { this.message = message; return this; }
        public Builder setPositiveButton(int text, Object listener) { return this; }
        public AlertDialog create() { return new AlertDialog(activity, message); }
    }
}
