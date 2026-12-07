// Zero-dependency Java mirror of `ExactSduiTreeView.kt` for standalone Android APK builds
// (`LLP 1219.002` D2): profile-split, keyed by `nodeIdx`, SPT1 Forma styled, 120 Hz zero-teardown.
package dev.exact.sduidemo;

import android.content.Context;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.text.Editable;
import android.text.TextWatcher;
import android.util.SparseArray;
import android.util.SparseBooleanArray;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.SeekBar;
import android.widget.Switch;
import android.widget.TextView;
import dev.exact.sdui.ExactSduiBridge;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import org.json.JSONArray;
import org.json.JSONObject;

public final class ExactSduiTreeView extends LinearLayout {
    public static final int MAX_NODES = 512;

    public enum Profile {
        FIRST_PARTY("first_party", 32),
        SANDBOXED("sandboxed", 16);

        public final String wireName;
        public final int maxDepth;

        Profile(String wireName, int maxDepth) {
            this.wireName = wireName;
            this.maxDepth = maxDepth;
        }
    }

    public static final class IslandHost {
        public final View rootView;
        public final LinearLayout slotContainer;

        public IslandHost(View rootView, LinearLayout slotContainer) {
            this.rootView = rootView;
            this.slotContainer = slotContainer;
        }
    }

    public interface IslandBuilder {
        IslandHost build();
    }

    public interface ServerActionListener {
        void onServerAction(String name, Button button);
    }

    public interface ArtifactListener {
        void onOpenArtifact(int nodeIdx);
    }

    private interface ButtonAction {
        void run(Button button);
    }

    private interface IntConsumer {
        void accept(int value);
    }

    private interface BoolConsumer {
        void accept(boolean value);
    }

    private interface StringConsumer {
        void accept(String value);
    }

    private final Profile profile;
    private final ExactSduiBridge bridge;
    private final int arenaId;

    private final SparseArray<View> viewsByNode = new SparseArray<>();
    private final SparseArray<String> tagsByNode = new SparseArray<>();
    private final SparseArray<int[]> childOrderByParent = new SparseArray<>();
    private final SparseBooleanArray trackingSliders = new SparseBooleanArray();
    private final Map<String, IslandBuilder> islandBuilders = new HashMap<>();
    private final Map<String, IslandHost> islandInstances = new HashMap<>();
    private final SparseArray<ButtonAction> buttonHandlers = new SparseArray<>();
    private final SparseArray<IntConsumer> sliderHandlers = new SparseArray<>();
    private final SparseArray<BoolConsumer> switchHandlers = new SparseArray<>();
    private final SparseArray<StringConsumer> inputHandlers = new SparseArray<>();
    private boolean updatingControl = false;
    private String skeletonId = "";
    private ServerActionListener serverActionListener;
    private ArtifactListener artifactListener;

    public ExactSduiTreeView(Context context, Profile profile, ExactSduiBridge bridge, int arenaId) {
        super(context);
        this.profile = profile;
        this.bridge = bridge;
        this.arenaId = arenaId;
        setOrientation(VERTICAL);
    }

    public String getSkeletonId() {
        return skeletonId;
    }

    public void setServerActionListener(ServerActionListener listener) {
        this.serverActionListener = listener;
    }

    public void setArtifactListener(ArtifactListener listener) {
        this.artifactListener = listener;
    }

    public void registerIsland(String component, String slot, IslandBuilder builder) {
        if (profile != Profile.FIRST_PARTY) return;
        islandBuilders.put(component + ":" + slot, builder);
    }

    public boolean refreshFromBridge() {
        byte[] raw = bridge.copyArenaProjectedSceneJson(arenaId);
        return raw != null && renderProjectedSceneJson(raw);
    }

    public boolean renderProjectedSceneJson(byte[] jsonBytes) {
        JSONObject rootObj;
        try {
            rootObj = new JSONObject(new String(jsonBytes, StandardCharsets.UTF_8));
        } catch (Exception e) {
            showFallback("Malformed SDUI scene JSON refused.");
            return false;
        }
        String wireProfile = rootObj.optString("profile", "");
        if (!profile.wireName.equals(wireProfile)) {
            showFallback("Profile mismatch refused: expected " + profile.wireName + ", got " + wireProfile);
            return false;
        }
        JSONArray nodesArr = rootObj.optJSONArray("nodes");
        if (nodesArr == null) nodesArr = new JSONArray();
        if (nodesArr.length() > MAX_NODES) {
            showFallback("Node budget exceeded (" + nodesArr.length() + " > " + MAX_NODES + ").");
            return false;
        }

        SparseArray<JSONObject> byIdx = new SparseArray<>(nodesArr.length());
        List<JSONObject> nodes = new ArrayList<>(nodesArr.length());
        for (int i = 0; i < nodesArr.length(); i++) {
            JSONObject n = nodesArr.optJSONObject(i);
            if (n == null) continue;
            String tag = n.optString("tag", "");
            JSONObject act = n.optJSONObject("action");
            if (profile == Profile.SANDBOXED) {
                if ((act != null && "server".equals(act.optString("kind")))
                    || n.has("island")
                    || "component-island".equals(tag)) {
                    showFallback("Sandboxed widget attempted privileged FirstParty construct (" + tag + ").");
                    return false;
                }
            }
            byIdx.put(n.optInt("nodeIdx", i), n);
            nodes.add(n);
        }
        for (JSONObject n : nodes) {
            int depth = 0;
            Set<Integer> visited = new HashSet<>();
            visited.add(n.optInt("nodeIdx", -1));
            int cur = n.isNull("parentIdx") ? -1 : n.optInt("parentIdx", -1);
            while (cur >= 0) {
                depth += 1;
                if (depth > profile.maxDepth || !visited.add(cur)) {
                    showFallback("Tree depth/cycle limit exceeded (max " + profile.maxDepth + ").");
                    return false;
                }
                JSONObject p = byIdx.get(cur);
                if (p == null) break;
                cur = p.isNull("parentIdx") ? -1 : p.optInt("parentIdx", -1);
            }
        }

        skeletonId = rootObj.optString("skeletonId", "");
        Set<Integer> live = new HashSet<>(nodes.size());
        for (JSONObject n : nodes) live.add(n.optInt("nodeIdx", -1));
        for (int i = viewsByNode.size() - 1; i >= 0; i--) {
            int id = viewsByNode.keyAt(i);
            if (!live.contains(id)) {
                View old = viewsByNode.valueAt(i);
                if (old.getParent() instanceof ViewGroup) {
                    ((ViewGroup) old.getParent()).removeView(old);
                }
                viewsByNode.removeAt(i);
                tagsByNode.remove(id);
                buttonHandlers.remove(id);
                sliderHandlers.remove(id);
                switchHandlers.remove(id);
                inputHandlers.remove(id);
            }
        }

        SparseArray<List<Integer>> childrenByParent = new SparseArray<>();
        for (JSONObject n : nodes) {
            int idx = n.optInt("nodeIdx", 0);
            View v = obtainView(n, idx);
            updateView(v, n, idx);
            int pKey = n.isNull("parentIdx") ? -1 : n.optInt("parentIdx", -1);
            List<Integer> list = childrenByParent.get(pKey);
            if (list == null) {
                list = new ArrayList<>();
                childrenByParent.put(pKey, list);
            }
            list.add(idx);
        }

        reconcileChildren(-1, this, childrenByParent.get(-1));
        for (JSONObject n : nodes) {
            int idx = n.optInt("nodeIdx", 0);
            LinearLayout container = childContainer(n, idx);
            if (container != null) {
                reconcileChildren(idx, container, childrenByParent.get(idx));
            }
        }
        return true;
    }

    private void showFallback(String message) {
        removeAllViews();
        viewsByNode.clear();
        tagsByNode.clear();
        childOrderByParent.clear();
        TextView tv = new TextView(getContext());
        tv.setTextColor(0xFFDC2626);
        tv.setText(message);
        addView(tv);
    }

    private LinearLayout childContainer(JSONObject node, int idx) {
        if ("component-island".equals(node.optString("tag"))) {
            JSONObject isl = node.optJSONObject("island");
            if (isl == null) return null;
            String key = isl.optString("component") + ":" + isl.optString("slot");
            IslandHost host = islandInstances.get(key);
            return host != null ? host.slotContainer : null;
        }
        View v = viewsByNode.get(idx);
        return (v instanceof LinearLayout) ? (LinearLayout) v : null;
    }

    private void reconcileChildren(int parentKey, LinearLayout container, List<Integer> childIds) {
        int n = childIds == null ? 0 : childIds.size();
        int[] next = new int[n];
        for (int i = 0; i < n; i++) next[i] = childIds.get(i);
        int[] prev = childOrderByParent.get(parentKey);
        if (prev != null && Arrays.equals(prev, next)) return;
        childOrderByParent.put(parentKey, next);
        container.removeAllViews();
        int marginPx = dp(6);
        for (int cid : next) {
            View child = viewsByNode.get(cid);
            if (child == null) continue;
            if (child.getParent() instanceof ViewGroup) {
                ((ViewGroup) child.getParent()).removeView(child);
            }
            LayoutParams lp = container.getOrientation() == HORIZONTAL
                ? new LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f)
                : new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT);
            lp.setMargins(0, marginPx, marginPx, marginPx);
            container.addView(child, lp);
        }
    }

    private View obtainView(JSONObject node, final int idx) {
        String tag = node.optString("tag", "text");
        View existing = viewsByNode.get(idx);
        if (existing != null && tag.equals(tagsByNode.get(idx))) return existing;
        if (existing != null && existing.getParent() instanceof ViewGroup) {
            ((ViewGroup) existing.getParent()).removeView(existing);
        }

        View v;
        if ("column".equals(tag) || "card".equals(tag) || "grid".equals(tag)) {
            LinearLayout col = new LinearLayout(getContext());
            col.setOrientation(VERTICAL);
            v = col;
        } else if ("row".equals(tag)) {
            LinearLayout row = new LinearLayout(getContext());
            row.setOrientation(HORIZONTAL);
            v = row;
        } else if ("button".equals(tag)) {
            final Button btn = new Button(getContext());
            btn.setAllCaps(false);
            btn.setOnClickListener(view -> {
                ButtonAction act = buttonHandlers.get(idx);
                if (act != null) act.run(btn);
            });
            v = btn;
        } else if ("slider".equals(tag)) {
            SeekBar sb = new SeekBar(getContext());
            sb.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
                @Override
                public void onProgressChanged(SeekBar seekBar, int progress, boolean fromUser) {
                    if (fromUser && !updatingControl) {
                        IntConsumer fn = sliderHandlers.get(idx);
                        if (fn != null) fn.accept(progress);
                    }
                }

                @Override
                public void onStartTrackingTouch(SeekBar seekBar) {
                    trackingSliders.put(idx, true);
                }

                @Override
                public void onStopTrackingTouch(SeekBar seekBar) {
                    trackingSliders.put(idx, false);
                }
            });
            v = sb;
        } else if ("switch".equals(tag)) {
            Switch sw = new Switch(getContext());
            sw.setOnCheckedChangeListener((btn, checked) -> {
                if (!updatingControl) {
                    BoolConsumer fn = switchHandlers.get(idx);
                    if (fn != null) fn.accept(checked);
                }
            });
            v = sw;
        } else if ("input".equals(tag)) {
            EditText et = new EditText(getContext());
            et.addTextChangedListener(new TextWatcher() {
                @Override public void beforeTextChanged(CharSequence s, int st, int c, int a) {}
                @Override public void onTextChanged(CharSequence s, int st, int b, int c) {}
                @Override
                public void afterTextChanged(Editable s) {
                    if (!updatingControl) {
                        StringConsumer fn = inputHandlers.get(idx);
                        if (fn != null) fn.accept(s == null ? "" : s.toString());
                    }
                }
            });
            v = et;
        } else if ("chart".equals(tag)) {
            LinearLayout box = new LinearLayout(getContext());
            box.setOrientation(VERTICAL);
            final TextView scrub = new TextView(getContext());
            scrub.setTextSize(11f);
            scrub.setTextColor(0xFF64748B);
            scrub.setText("Touch & drag chart for 120 Hz scrub reticle (0 engine wakes)");
            VectorChartView chart = new VectorChartView(getContext());
            chart.setScrubListener(nx -> {
                int step = Math.max(1, Math.min(30, Math.round(nx * 29f) + 1));
                scrub.setText("Scrubbing point " + step + " (0 engine wakes)");
            });
            box.addView(chart, new LayoutParams(LayoutParams.MATCH_PARENT, dp(200)));
            box.addView(scrub);
            box.setTag(chart);
            v = box;
        } else if ("preview-card".equals(tag)) {
            Button btn = new Button(getContext());
            btn.setOnClickListener(view -> {
                if (artifactListener != null) artifactListener.onOpenArtifact(idx);
            });
            v = btn;
        } else if ("component-island".equals(tag)) {
            JSONObject isl = node.optJSONObject("island");
            if (profile == Profile.FIRST_PARTY && isl != null) {
                String key = isl.optString("component") + ":" + isl.optString("slot");
                IslandHost inst = islandInstances.get(key);
                if (inst == null) {
                    IslandBuilder builder = islandBuilders.get(key);
                    if (builder != null) {
                        inst = builder.build();
                        islandInstances.put(key, inst);
                    }
                }
                if (inst != null) {
                    v = inst.rootView;
                } else {
                    LinearLayout fallback = new LinearLayout(getContext());
                    fallback.setOrientation(VERTICAL);
                    v = fallback;
                }
            } else {
                v = new View(getContext());
            }
        } else {
            TextView tv = new TextView(getContext());
            tv.setTextColor(0xFF0F172A);
            v = tv;
        }
        viewsByNode.put(idx, v);
        tagsByNode.put(idx, tag);
        return v;
    }

    private void updateView(View v, JSONObject node, final int idx) {
        String tag = node.optString("tag", "text");
        int styleWord = node.optInt("style", 0);
        if ("text".equals(tag) || "kpi".equals(tag) || "deferred-slot".equals(tag)) {
            if (!(v instanceof TextView)) return;
            TextView tv = (TextView) v;
            String lbl = node.optString("label", "");
            String body = node.has("text") ? node.optString("text", "") : node.optString("value", "");
            String full = ("kpi".equals(tag) && !lbl.isEmpty() && !body.isEmpty())
                ? (lbl + ": " + body)
                : (!body.isEmpty() ? body : lbl);
            if (!full.equals(tv.getText().toString())) tv.setText(full);
            applyStyle(styleWord, tv, tv);
        } else if ("button".equals(tag)) {
            if (!(v instanceof Button)) return;
            Button btn = (Button) v;
            String label = node.has("label") ? node.optString("label", "") : node.optString("text", "Action");
            if (!label.equals(btn.getText().toString())) btn.setText(label);
            JSONObject act = node.optJSONObject("action");
            if (profile == Profile.FIRST_PARTY && act != null && "server".equals(act.optString("kind"))) {
                final String actName = act.optString("name", "");
                buttonHandlers.put(idx, b -> {
                    if (serverActionListener != null) serverActionListener.onServerAction(actName, b);
                });
            } else if (profile == Profile.SANDBOXED) {
                buttonHandlers.put(idx, b -> {
                    bridge.pressWidgetNode(arenaId, idx, true);
                    refreshFromBridge();
                });
            }
        } else if ("slider".equals(tag)) {
            if (!(v instanceof SeekBar)) return;
            SeekBar sb = (SeekBar) v;
            final double minV = node.optDouble("min", 0.0);
            final double maxV = node.optDouble("max", 100.0);
            double rawStep = node.optDouble("step", 1.0);
            final double step = rawStep > 0.0 ? rawStep : 1.0;
            int steps = Math.max(1, (int) Math.round((maxV - minV) / step));
            updatingControl = true;
            if (sb.getMax() != steps) sb.setMax(steps);
            if (!trackingSliders.get(idx, false) && node.has("numberValue")) {
                int prog = (int) Math.round((node.optDouble("numberValue", minV) - minV) / step);
                sb.setProgress(Math.max(0, Math.min(steps, prog)));
            }
            updatingControl = false;
            if (profile == Profile.SANDBOXED && node.has("boundCell")) {
                final int cell = node.optInt("boundCell");
                sliderHandlers.put(idx, prog -> {
                    bridge.setWidgetNumberCell(arenaId, cell, minV + prog * step);
                    refreshFromBridge();
                });
            }
        } else if ("switch".equals(tag)) {
            if (!(v instanceof Switch)) return;
            Switch sw = (Switch) v;
            sw.setText(node.optString("label", node.optString("text", "")));
            if (node.has("boolValue")) {
                updatingControl = true;
                sw.setChecked(node.optBoolean("boolValue"));
                updatingControl = false;
            }
            if (profile == Profile.SANDBOXED && node.has("boundCell")) {
                final int cell = node.optInt("boundCell");
                switchHandlers.put(idx, checked -> {
                    bridge.setWidgetBoolCell(arenaId, cell, checked);
                    refreshFromBridge();
                });
            }
        } else if ("input".equals(tag)) {
            if (!(v instanceof EditText)) return;
            EditText et = (EditText) v;
            et.setHint(node.optString("placeholder", node.optString("label", "")));
            if (!et.hasFocus() && node.has("value")) {
                String nextTxt = node.optString("value", "");
                if (!nextTxt.equals(et.getText().toString())) {
                    updatingControl = true;
                    et.setText(nextTxt);
                    updatingControl = false;
                }
            }
            if (profile == Profile.SANDBOXED && node.has("boundCell")) {
                final int cell = node.optInt("boundCell");
                inputHandlers.put(idx, txt -> {
                    bridge.setWidgetStringCell(arenaId, cell, txt);
                    refreshFromBridge();
                });
            }
        } else if ("chart".equals(tag)) {
            if (v.getTag() instanceof VectorChartView) {
                VectorChartView chart = (VectorChartView) v.getTag();
                int ci = node.optInt("chartIndex", 0);
                byte[] wire = bridge.lowerChartVectorWire(arenaId, ci, 360f, 200f);
                chart.setVectorWire(wire);
            }
        } else {
            applyStyle(styleWord, v, null);
        }
    }

    private void applyStyle(int word, View view, TextView tv) {
        if (word == 0) return;
        int surface = word & 0xF;
        int tone = (word >>> 4) & 0xF;
        int emphasis = (word >>> 8) & 0xF;
        int padding = (word >>> 12) & 0xF;
        int[] spaces = new int[] { 0, 4, 8, 12, 16, 24 };
        if (surface > 0) {
            GradientDrawable bg = new GradientDrawable();
            bg.setCornerRadius(dp(10));
            int fill;
            switch (surface) {
                case 1: case 7: fill = 0xFFF8FAFC; break;
                case 2: fill = 0xFFF1F5F9; break;
                case 3: fill = 0xFFEFF6FF; break;
                case 4: fill = 0xFFFEF2F2; break;
                case 5: fill = 0xFFF0FDF4; break;
                default: fill = Color.TRANSPARENT; break;
            }
            bg.setColor(fill);
            if (surface == 1 || surface == 6 || surface == 7) {
                bg.setStroke(Math.max(1, dp(1)), 0xFFCBD5E1);
            }
            view.setBackground(bg);
        }
        if (padding > 0 && padding < spaces.length) {
            int px = dp(spaces[padding]);
            view.setPadding(px, px, px, px);
        }
        if (tv != null) {
            switch (tone) {
                case 1: tv.setTextColor(0xFF64748B); break;
                case 2: tv.setTextColor(0xFF2563EB); break;
                case 3: tv.setTextColor(0xFF15803D); break;
                case 4: tv.setTextColor(0xFFB45309); break;
                case 5: tv.setTextColor(0xFFDC2626); break;
                case 6: tv.setTextColor(Color.WHITE); break;
                default: tv.setTextColor(0xFF0F172A); break;
            }
            switch (emphasis) {
                case 1: tv.setTextSize(19f); tv.setTypeface(null, Typeface.BOLD); break;
                case 2: tv.setTextSize(15f); tv.setTypeface(null, Typeface.BOLD); break;
                case 3: tv.setTextSize(12f); tv.setTypeface(null, Typeface.NORMAL); break;
                case 4: tv.setTextSize(22f); tv.setTypeface(Typeface.MONOSPACE, Typeface.BOLD); break;
                case 5: tv.setTextSize(13f); tv.setTypeface(Typeface.MONOSPACE, Typeface.NORMAL); break;
                case 6: tv.setTextSize(14f); tv.setTypeface(null, Typeface.BOLD); break;
                default: tv.setTextSize(14f); tv.setTypeface(null, Typeface.NORMAL); break;
            }
        }
    }

    private int dp(int value) {
        return Math.round(value * getResources().getDisplayMetrics().density);
    }
}
