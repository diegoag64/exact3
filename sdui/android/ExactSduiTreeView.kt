// Profile-split, keyed, 120 Hz native Android Views renderer for `ProjectedScene`
// (`LLP 1219.002` D2, `P1`, `P9`: opt-in only; `hello_android.so` links zero SDUI bytes).
package dev.exact.sdui

import android.content.Context
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.text.Editable
import android.text.TextWatcher
import android.util.SparseArray
import android.util.SparseBooleanArray
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.SeekBar
import android.widget.Switch
import android.widget.TextView
import java.nio.charset.StandardCharsets
import org.json.JSONArray
import org.json.JSONObject

class ExactSduiTreeView(
    context: Context,
    val profile: Profile,
    private val bridge: ExactSduiBridge,
    val arenaId: Int,
) : LinearLayout(context) {

    enum class Profile(val wireName: String, val maxDepth: Int) {
        FIRST_PARTY("first_party", 32),
        SANDBOXED("sandboxed", 16),
    }

    data class IslandHost(val rootView: View, val slotContainer: LinearLayout? = null)

    var onServerAction: ((String, Button) -> Unit)? = null
    var onOpenArtifact: ((Int) -> Unit)? = null
    var onChartUpdate: ((View, ByteArray?) -> Unit)? = null
    var chartFactory: ((Context) -> View)? = null

    private val viewsByNode = SparseArray<View>()
    private val tagsByNode = SparseArray<String>()
    private val childOrderByParent = SparseArray<IntArray>()
    private val trackingSliders = SparseBooleanArray()
    private val islandBuilders = HashMap<String, () -> IslandHost>()
    private val islandInstances = HashMap<String, IslandHost>()
    private val buttonHandlers = SparseArray<(Button) -> Unit>()
    private val sliderHandlers = SparseArray<(Int) -> Unit>()
    private val switchHandlers = SparseArray<(Boolean) -> Unit>()
    private val inputHandlers = SparseArray<(String) -> Unit>()
    private var updatingControl = false
    var skeletonId: String = ""
        private set

    init {
        orientation = VERTICAL
    }

    fun registerIsland(component: String, slot: String, builder: () -> IslandHost) {
        if (profile != Profile.FIRST_PARTY) return
        islandBuilders["$component:$slot"] = builder
    }

    fun refreshFromBridge(): Boolean {
        val raw = bridge.copyArenaProjectedSceneJson(arenaId) ?: return false
        return renderProjectedSceneJson(raw)
    }

    fun renderProjectedSceneJson(jsonBytes: ByteArray): Boolean {
        val rootObj = try {
            JSONObject(String(jsonBytes, StandardCharsets.UTF_8))
        } catch (_: Exception) {
            showFallback("Malformed SDUI scene JSON refused.")
            return false
        }
        val wireProfile = rootObj.optString("profile", "")
        if (wireProfile != profile.wireName) {
            showFallback("Profile mismatch refused: expected ${profile.wireName}, got $wireProfile.")
            return false
        }
        val nodesArr = rootObj.optJSONArray("nodes") ?: JSONArray()
        if (nodesArr.length() > MAX_NODES) {
            showFallback("Node budget exceeded (${nodesArr.length()} > $MAX_NODES).")
            return false
        }

        val byIdx = SparseArray<JSONObject>(nodesArr.length())
        val nodes = ArrayList<JSONObject>(nodesArr.length())
        for (i in 0 until nodesArr.length()) {
            val n = nodesArr.optJSONObject(i) ?: continue
            val tag = n.optString("tag", "")
            val act = n.optJSONObject("action")
            if (profile == Profile.SANDBOXED) {
                if (act?.optString("kind") == "server" || n.has("island") || tag == "component-island") {
                    showFallback("Sandboxed widget attempted privileged FirstParty construct ($tag).")
                    return false
                }
            }
            byIdx.put(n.optInt("nodeIdx", i), n)
            nodes.add(n)
        }
        for (n in nodes) {
            var depth = 0
            val visited = HashSet<Int>()
            val selfIdx = n.optInt("nodeIdx", -1)
            visited.add(selfIdx)
            var cur = if (n.isNull("parentIdx")) -1 else n.optInt("parentIdx", -1)
            while (cur >= 0) {
                depth += 1
                if (depth > profile.maxDepth || !visited.add(cur)) {
                    showFallback("Tree depth/cycle limit exceeded (max ${profile.maxDepth}).")
                    return false
                }
                val p = byIdx.get(cur) ?: break
                cur = if (p.isNull("parentIdx")) -1 else p.optInt("parentIdx", -1)
            }
        }

        skeletonId = rootObj.optString("skeletonId", "")
        val live = HashSet<Int>(nodes.size)
        for (n in nodes) live.add(n.optInt("nodeIdx", -1))
        for (i in viewsByNode.size() - 1 downTo 0) {
            val id = viewsByNode.keyAt(i)
            if (!live.contains(id)) {
                val v = viewsByNode.valueAt(i)
                (v.parent as? ViewGroup)?.removeView(v)
                viewsByNode.removeAt(i)
                tagsByNode.remove(id)
                buttonHandlers.remove(id)
                sliderHandlers.remove(id)
                switchHandlers.remove(id)
                inputHandlers.remove(id)
            }
        }

        val childrenByParent = SparseArray<ArrayList<Int>>()
        for (n in nodes) {
            val idx = n.optInt("nodeIdx", 0)
            val v = obtainView(n, idx)
            updateView(v, n, idx)
            val pKey = if (n.isNull("parentIdx")) -1 else n.optInt("parentIdx", -1)
            var list = childrenByParent.get(pKey)
            if (list == null) {
                list = ArrayList()
                childrenByParent.put(pKey, list)
            }
            list.add(idx)
        }

        reconcileChildren(-1, this, childrenByParent.get(-1))
        for (n in nodes) {
            val idx = n.optInt("nodeIdx", 0)
            val container = childContainer(n, idx) ?: continue
            reconcileChildren(idx, container, childrenByParent.get(idx))
        }
        return true
    }

    private fun showFallback(msg: String) {
        removeAllViews()
        viewsByNode.clear()
        tagsByNode.clear()
        childOrderByParent.clear()
        val tv = TextView(context)
        tv.setTextColor(0xFFDC2626.toInt())
        tv.text = msg
        addView(tv)
    }

    private fun childContainer(node: JSONObject, idx: Int): LinearLayout? {
        if (node.optString("tag") == "component-island") {
            val isl = node.optJSONObject("island") ?: return null
            val key = "${isl.optString("component")}:${isl.optString("slot")}"
            return islandInstances[key]?.slotContainer
        }
        return viewsByNode.get(idx) as? LinearLayout
    }

    private fun reconcileChildren(parentKey: Int, container: LinearLayout, childIds: List<Int>?) {
        val next = IntArray(childIds?.size ?: 0) { childIds!![it] }
        val prev = childOrderByParent.get(parentKey)
        if (prev != null && prev.contentEquals(next)) return
        childOrderByParent.put(parentKey, next)
        container.removeAllViews()
        for (cid in next) {
            val child = viewsByNode.get(cid) ?: continue
            (child.parent as? ViewGroup)?.removeView(child)
            container.addView(child)
        }
    }

    private fun obtainView(node: JSONObject, idx: Int): View {
        val tag = node.optString("tag", "text")
        val existing = viewsByNode.get(idx)
        if (existing != null && tagsByNode.get(idx) == tag) return existing
        if (existing != null) (existing.parent as? ViewGroup)?.removeView(existing)

        val v: View = when (tag) {
            "column", "card", "grid" -> LinearLayout(context).apply { orientation = VERTICAL }
            "row" -> LinearLayout(context).apply { orientation = HORIZONTAL }
            "button" -> Button(context).apply {
                setOnClickListener { buttonHandlers.get(idx)?.invoke(this) }
            }
            "slider" -> SeekBar(context).apply {
                setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
                    override fun onProgressChanged(sb: SeekBar, progress: Int, fromUser: Boolean) {
                        if (fromUser && !updatingControl) sliderHandlers.get(idx)?.invoke(progress)
                    }
                    override fun onStartTrackingTouch(sb: SeekBar) { trackingSliders.put(idx, true) }
                    override fun onStopTrackingTouch(sb: SeekBar) { trackingSliders.put(idx, false) }
                })
            }
            "switch" -> Switch(context).apply {
                setOnCheckedChangeListener { _, checked ->
                    if (!updatingControl) switchHandlers.get(idx)?.invoke(checked)
                }
            }
            "input" -> EditText(context).apply {
                addTextChangedListener(object : TextWatcher {
                    override fun beforeTextChanged(s: CharSequence?, st: Int, c: Int, a: Int) {}
                    override fun onTextChanged(s: CharSequence?, st: Int, b: Int, c: Int) {}
                    override fun afterTextChanged(s: Editable?) {
                        if (!updatingControl) inputHandlers.get(idx)?.invoke(s?.toString() ?: "")
                    }
                })
            }
            "chart" -> chartFactory?.invoke(context) ?: View(context)
            "preview-card" -> Button(context).apply {
                setOnClickListener { onOpenArtifact?.invoke(idx) }
            }
            "component-island" -> {
                val isl = node.optJSONObject("island")
                if (profile == Profile.FIRST_PARTY && isl != null) {
                    val key = "${isl.optString("component")}:${isl.optString("slot")}"
                    val inst = islandInstances[key] ?: islandBuilders[key]?.invoke()?.also {
                        islandInstances[key] = it
                    }
                    inst?.rootView ?: LinearLayout(context).apply { orientation = VERTICAL }
                } else {
                    View(context)
                }
            }
            else -> TextView(context)
        }
        viewsByNode.put(idx, v)
        tagsByNode.put(idx, tag)
        return v
    }

    private fun updateView(v: View, node: JSONObject, idx: Int) {
        val tag = node.optString("tag", "text")
        val styleWord = node.optInt("style", 0)
        when (tag) {
            "text", "kpi", "deferred-slot" -> {
                val tv = v as? TextView ?: return
                val lbl = node.optString("label", "")
                val body = node.optString("text", node.optString("value", ""))
                val full = if (tag == "kpi" && lbl.isNotEmpty() && body.isNotEmpty()) "$lbl: $body" else if (body.isNotEmpty()) body else lbl
                if (tv.text.toString() != full) tv.text = full
                applyStyle(styleWord, tv, tv)
            }
            "button" -> {
                val btn = v as? Button ?: return
                val label = node.optString("label", node.optString("text", "Action"))
                if (btn.text.toString() != label) btn.text = label
                val act = node.optJSONObject("action")
                if (profile == Profile.FIRST_PARTY && act?.optString("kind") == "server") {
                    val name = act.optString("name", "")
                    buttonHandlers.put(idx) { b -> onServerAction?.invoke(name, b) }
                } else if (profile == Profile.SANDBOXED) {
                    buttonHandlers.put(idx) {
                        bridge.pressWidgetNode(arenaId, idx, true)
                        refreshFromBridge()
                    }
                }
            }
            "slider" -> {
                val sb = v as? SeekBar ?: return
                val minV = node.optDouble("min", 0.0)
                val maxV = node.optDouble("max", 100.0)
                val step = node.optDouble("step", 1.0).let { if (it > 0.0) it else 1.0 }
                val steps = Math.max(1, Math.round((maxV - minV) / step).toInt())
                updatingControl = true
                if (sb.max != steps) sb.max = steps
                if (!trackingSliders.get(idx, false) && node.has("numberValue")) {
                    val prog = Math.round((node.optDouble("numberValue", minV) - minV) / step).toInt()
                    sb.progress = prog.coerceIn(0, steps)
                }
                updatingControl = false
                if (profile == Profile.SANDBOXED && node.has("boundCell")) {
                    val cell = node.optInt("boundCell")
                    sliderHandlers.put(idx) { prog ->
                        val nextVal = minV + prog * step
                        bridge.setWidgetNumberCell(arenaId, cell, nextVal)
                        refreshFromBridge()
                    }
                }
            }
            "switch" -> {
                val sw = v as? Switch ?: return
                sw.text = node.optString("label", node.optString("text", ""))
                if (node.has("boolValue")) {
                    updatingControl = true
                    sw.isChecked = node.optBoolean("boolValue")
                    updatingControl = false
                }
                if (profile == Profile.SANDBOXED && node.has("boundCell")) {
                    val cell = node.optInt("boundCell")
                    switchHandlers.put(idx) { checked ->
                        bridge.setWidgetBoolCell(arenaId, cell, checked)
                        refreshFromBridge()
                    }
                }
            }
            "input" -> {
                val et = v as? EditText ?: return
                et.hint = node.optString("placeholder", node.optString("label", ""))
                if (!et.hasFocus() && node.has("value")) {
                    val nextTxt = node.optString("value", "")
                    if (et.text.toString() != nextTxt) {
                        updatingControl = true
                        et.setText(nextTxt)
                        updatingControl = false
                    }
                }
                if (profile == Profile.SANDBOXED && node.has("boundCell")) {
                    val cell = node.optInt("boundCell")
                    inputHandlers.put(idx) { txt ->
                        bridge.setWidgetStringCell(arenaId, cell, txt)
                        refreshFromBridge()
                    }
                }
            }
            "chart" -> {
                val ci = node.optInt("chartIndex", 0)
                val wire = bridge.lowerChartVectorWire(arenaId, ci, 360f, 200f)
                onChartUpdate?.invoke(v, wire)
            }
            else -> applyStyle(styleWord, v, null)
        }
    }

    private fun applyStyle(word: Int, view: View, tv: TextView?) {
        if (word == 0) return
        val dp = resources.displayMetrics.density
        val surface = word and 0xF
        val tone = (word ushr 4) and 0xF
        val emphasis = (word ushr 8) and 0xF
        val padding = (word ushr 12) and 0xF
        val spaces = intArrayOf(0, 4, 8, 12, 16, 24)
        if (surface > 0) {
            val bg = GradientDrawable()
            bg.cornerRadius = 10f * dp
            val fill = when (surface) {
                1, 7 -> 0xFFF8FAFC.toInt()
                2 -> 0xFFF1F5F9.toInt()
                3 -> 0xFFEFF6FF.toInt()
                4 -> 0xFFFEF2F2.toInt()
                5 -> 0xFFF0FDF4.toInt()
                else -> Color.TRANSPARENT
            }
            bg.setColor(fill)
            if (surface == 1 || surface == 6 || surface == 7) {
                bg.setStroke((1f * dp).toInt().coerceAtLeast(1), 0xFFCBD5E1.toInt())
            }
            view.background = bg
        }
        if (padding in 1 until spaces.size) {
            val px = (spaces[padding] * dp).toInt()
            view.setPadding(px, px, px, px)
        }
        if (tv != null) {
            tv.setTextColor(
                when (tone) {
                    1 -> 0xFF64748B.toInt()
                    2 -> 0xFF2563EB.toInt()
                    3 -> 0xFF15803D.toInt()
                    4 -> 0xFFB45309.toInt()
                    5 -> 0xFFDC2626.toInt()
                    6 -> Color.WHITE
                    else -> 0xFF0F172A.toInt()
                }
            )
            when (emphasis) {
                1 -> { tv.textSize = 19f; tv.setTypeface(null, Typeface.BOLD) }
                2 -> { tv.textSize = 15f; tv.setTypeface(null, Typeface.BOLD) }
                3 -> { tv.textSize = 12f; tv.setTypeface(null, Typeface.NORMAL) }
                4 -> { tv.textSize = 22f; tv.setTypeface(Typeface.MONOSPACE, Typeface.BOLD) }
                5 -> { tv.textSize = 13f; tv.setTypeface(Typeface.MONOSPACE, Typeface.NORMAL) }
                6 -> { tv.textSize = 14f; tv.setTypeface(null, Typeface.BOLD) }
                else -> { tv.textSize = 14f; tv.setTypeface(null, Typeface.NORMAL) }
            }
            tv.gravity = Gravity.START
        }
    }

    companion object {
        const val MAX_NODES = 512
    }
}
