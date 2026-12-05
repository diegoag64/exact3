package dev.exact.shell;

public final class NativeStatusTarget {
    public int count;
    private final String[] received = new String[2];

    public void onNativeStatus(String failure) {
        received[count++] = failure;
    }

    public String status(int index) {
        return received[index];
    }
}
