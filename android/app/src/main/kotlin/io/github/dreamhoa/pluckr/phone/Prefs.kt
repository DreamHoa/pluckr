package io.github.dreamhoa.pluckr.phone

import android.content.Context

/** 设置：SharedPreferences。选中的电脑、每台电脑的密钥、手动添加的电脑。电脑用 `host:port` 作标识。 */
class Prefs(context: Context) {
    private val sp = context.applicationContext.getSharedPreferences("pc", Context.MODE_PRIVATE)

    /** 选中的电脑；没选是 null */
    var selected: Address?
        get() = sp.getString("selected", null)?.let(::parseAddress)
        set(v) = sp.edit().putString("selected", v?.text).apply()

    /** 选中的那台的设备名（NSD 找到的才有）：它换了 IP 时，同名的那台会提示用户确认（见 MainActivity.movedFrom） */
    var selectedName: String?
        get() = sp.getString("selectedName", null)
        set(v) = sp.edit().putString("selectedName", v).apply()

    fun key(a: Address): String = sp.getString("key|${a.text}", "") ?: ""

    fun setKey(a: Address, key: String) = sp.edit().putString("key|${a.text}", key.trim()).apply()

    /** 手动添加的电脑 */
    var manual: List<Address>
        get() = (sp.getStringSet("manual", emptySet()) ?: emptySet()).mapNotNull(::parseAddress).sortedBy { it.text }
        set(v) = sp.edit().putStringSet("manual", v.map { it.text }.toSet()).apply()

    fun remove(a: Address) {
        manual = manual - a
        sp.edit().remove("key|${a.text}").apply()
        if (selected == a) selected = null
    }

    /** 用户确认选中的电脑换了 IP：选中项和密钥跟着搬过去 */
    fun moveSelected(to: Address) {
        val from = selected ?: return
        if (from == to) return
        setKey(to, key(from))
        sp.edit().remove("key|${from.text}").apply()
        if (from in manual) manual = manual - from + to
        selected = to
    }

    /** 能发了：选了电脑、也填了密钥 */
    fun ready(): Pair<Address, String>? {
        val a = selected ?: return null
        val k = key(a)
        return if (k.isEmpty()) null else a to k
    }
}
