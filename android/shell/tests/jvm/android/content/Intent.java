package android.content;

import java.util.HashMap;

public final class Intent {
    private final HashMap<String, String> extras = new HashMap<>();
    public String getStringExtra(String key) { return extras.get(key); }
    public void putExtra(String key, String value) { extras.put(key, value); }
}
