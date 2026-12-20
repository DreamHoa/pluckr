package io.github.dreamhoa.pluckr.phone

// 首页（当前电脑的卡片 + 四个按钮）、设置 / 添加电脑、「选择电脑」底部弹出层：
// 结构照「连接至 Windows」、小米互传，样子照 Google Wallet / Google Home，配色 M3 中性灰（colors.xml）。
// 手机排法：整页切换，「切换」从底部弹出电脑列表。窗口宽 ≥ 600dp（Fold 内屏、平板、宽的分屏；断点在 values-w600dp/bools.xml）：
// 左栏电脑卡片 + 电脑列表固定不动，右栏在四个按钮和设置之间切换（照三星设置、谷歌大屏规范 list-detail）。
// 展开、折叠会重建页面：当前页、输入框内容、测试结果存在 onSaveInstanceState 里。
// 全部用平台控件，界面用代码搭（列表是动态的），控件小工具在 Ui.kt，文字都在 strings.xml。
// 占位一律用 Space，不用空白 View：父布局没给定高度时，空白 View 会撑满允许的最大高度、把别的控件挤出屏幕，Space 取 0。

import android.app.AlertDialog
import android.app.Dialog
import android.content.Intent
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Bundle
import android.provider.MediaStore
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.Window
import android.view.WindowInsets
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.Space
import android.widget.TextView
import android.widget.Toast
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher

class MainActivity : FlowActivity() {
    private lateinit var prefs: Prefs
    private lateinit var discovery: Discovery
    private var found: List<Discovery.Found> = emptyList()

    /** 选中的那台探测到的连接状态；别的电脑不探测 */
    private var statusAddress: Address? = null
    private var probed: Status? = null

    private var wide = false
    private var page = Page.HOME
    /** 安卓 13 起的返回键回调（OnBackInvokedCallback）；设置打开时登记，回到首页时撤掉 */
    private var backCallback: Any? = null

    // 手机排法：两个整页；大屏排法：右栏的两种内容
    private lateinit var homeView: View
    private lateinit var settingsView: View

    // 随状态重画的：电脑卡片、电脑列表（大屏左栏）、底部弹出层里的列表
    private lateinit var heroBox: FrameLayout
    private var listBox: LinearLayout? = null
    private var sheet: Dialog? = null
    /** 开着的确认框（移除、换了地址）：页面销毁时和弹出层一起关 */
    private var dialog: AlertDialog? = null
    private var sheetList: LinearLayout? = null

    private lateinit var settingsTitle: TextView
    private lateinit var addressEdit: EditText
    private lateinit var keyEdit: EditText
    private lateinit var resultRow: LinearLayout
    private var result: Result? = null
    /** 测试连接、探测各自的请求编号：晚到的旧结果对不上就不写（换了电脑、清了表单后） */
    private var testSeq = 0
    private var probeSeq = 0

    private enum class Status { CONNECTED, CHECKING, UNREACHABLE, WRONG_KEY, NO_KEY, MOVED }
    private enum class ResultKind { PENDING, OK, FAIL }
    private data class Result(val kind: ResultKind, val text: String)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        prefs = Prefs(this)
        discovery = Discovery(this) { list ->
            if (!isDestroyed) {
                found = list
                renderList()
            }
        }
        wide = resources.getBoolean(R.bool.wide)
        setContentView(buildUi())
        renderList()
        if (savedInstanceState != null) {
            // 展开、折叠、转屏后重建：回到原来那一页，输入框内容照旧；测试还没出结果的那次作废（结果会回到已经销毁的旧页面）
            addressEdit.setText(savedInstanceState.getString(S_ADDRESS, ""))
            keyEdit.setText(savedInstanceState.getString(S_KEY, ""))
            val kind = savedInstanceState.getString(S_RESULT_KIND)?.let { ResultKind.valueOf(it) }
            val text = savedInstanceState.getString(S_RESULT)
            if (kind != null && kind != ResultKind.PENDING && text != null) showResult(kind, text)
            showPage(Page.valueOf(savedInstanceState.getString(S_PAGE, Page.HOME.name)))
        } else {
            fillSettings()
            showPage(Page.HOME)
            if (intent.getBooleanExtra(EXTRA_OPEN_SETTINGS, false)) openSettings()
            // 只在第一次打开时问；展开、折叠重建时不再问
            if (Build.VERSION.SDK_INT >= 37 && localNetworkDenied()) requestPermissions(arrayOf(LOCAL_NETWORK_PERMISSION), REQ_LOCAL_NETWORK)
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString(S_PAGE, page.name)
        outState.putString(S_ADDRESS, addressEdit.text.toString())
        outState.putString(S_KEY, keyEdit.text.toString())
        result?.let {
            outState.putString(S_RESULT_KIND, it.kind.name)
            outState.putString(S_RESULT, it.text)
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        if (intent.getBooleanExtra(EXTRA_OPEN_SETTINGS, false)) openSettings()
    }

    override fun onStart() {
        super.onStart()
        discovery.start()
        probe()
    }

    override fun onStop() {
        discovery.stop()
        super.onStop()
    }

    override fun onDestroy() {
        sheet?.dismiss()
        dialog?.dismiss()
        super.onDestroy()
    }

    @Deprecated("Deprecated in Java")
    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        @Suppress("DEPRECATION")
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode == REQ_LOCAL_NETWORK) {
            discovery.stop()
            discovery.start()
            probe()
        }
    }

    // 返回键：设置、添加电脑先收起（Screen.backTarget）。安卓 13 起走 OnBackInvokedCallback（目标 36 起不再调 onBackPressed），更早的走 onBackPressed
    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        val to = backTarget(page)
        if (to != null) showPage(to) else @Suppress("DEPRECATION") super.onBackPressed()
    }

    private fun updateBackCallback() {
        if (Build.VERSION.SDK_INT >= 33) {
            val cb = backCallback as? OnBackInvokedCallback
                ?: OnBackInvokedCallback { backTarget(page)?.let { showPage(it) } }.also { backCallback = it }
            onBackInvokedDispatcher.unregisterOnBackInvokedCallback(cb)
            if (backTarget(page) != null) onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, cb)
        }
    }

    // ───────────── 搭界面 ─────────────

    private fun buildUi(): View {
        heroBox = FrameLayout(this)
        settingsView = buildSettings()
        val content: View = if (wide) {
            // 左栏：标题、电脑卡片、电脑列表（固定不动）；右栏：按钮（顶上一行是齿轮）或设置
            val left = column().apply {
                setPadding(dp(24), 0, dp(12), dp(16))
                addView(appBar(gear = false))
                addView(heroBox)
                addView(sectionLabel(R.string.computers))
                listBox = column().also { addView(it) }
            }
            homeView = scroll(column().apply {
                setPadding(dp(12), 0, dp(24), dp(16))
                addView(appBar(gear = true, title = false))
                addView(tiles(tall = true))
                addView(hint())
            })
            val right = FrameLayout(this).apply {
                addView(homeView)
                addView(settingsView)
            }
            val leftScroll = scroll(left)
            LinearLayout(this).apply {
                addView(leftScroll, LinearLayout.LayoutParams(dp(leftPaneDp(resources.configuration.screenWidthDp)), MATCH))
                addView(right, LinearLayout.LayoutParams(0, MATCH, 1f))
                // 大屏里缩放窗口但没越过 600dp 时页面不重建：按实际宽度重算左栏（在下一帧改，不在布局过程中改）
                addOnLayoutChangeListener { v, left0, _, right0, _, oldLeft, _, oldRight, _ ->
                    if (right0 - left0 == oldRight - oldLeft) return@addOnLayoutChangeListener
                    val want = dp(leftPaneDp(((right0 - left0) / resources.displayMetrics.density).toInt()))
                    val lp = leftScroll.layoutParams
                    if (lp.width != want) v.post { leftScroll.layoutParams = lp.apply { width = want } }
                }
            }
        } else {
            homeView = scroll(column().apply {
                setPadding(dp(16), 0, dp(16), dp(16))
                addView(appBar(gear = true))
                addView(heroBox)
                addView(tiles(tall = false), LinearLayout.LayoutParams(MATCH, WRAP).apply { topMargin = dp(8) })
                addView(hint())
            })
            FrameLayout(this).apply {
                addView(homeView)
                addView(settingsView)
            }
        }

        // 安卓 15 起强制铺满全屏：状态栏、导航栏、键盘占的地方由自己让出来
        return FrameLayout(this).apply {
            addView(content)
            setOnApplyWindowInsetsListener { v, w ->
                if (Build.VERSION.SDK_INT >= 30) {
                    val i = w.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.ime())
                    v.setPadding(i.left, i.top, i.right, i.bottom)
                } else {
                    @Suppress("DEPRECATION")
                    v.setPadding(w.systemWindowInsetLeft, w.systemWindowInsetTop, w.systemWindowInsetRight, w.systemWindowInsetBottom)
                }
                w
            }
        }
    }

    private fun column() = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }

    private fun scroll(content: View) = ScrollView(this).apply {
        isFillViewport = true
        addView(content, ViewGroup.LayoutParams(MATCH, WRAP))
    }

    /** 顶上一行：标题（应用名），右边齿轮（大屏右栏只有齿轮） */
    private fun appBar(gear: Boolean, title: Boolean = true) = LinearLayout(this).apply {
        gravity = Gravity.CENTER_VERTICAL
        minimumHeight = dp(64)
        // 大屏右栏没有标题，只占位把齿轮推到右边
        addView(if (title) text(getString(R.string.app_name), 22f, face = MEDIUM).oneLine() else Space(context), LinearLayout.LayoutParams(0, WRAP, 1f))
        if (gear) addView(iconButton(R.drawable.ic_settings, R.string.settings_title) { openSettings() })
    }

    /** 48dp 的圆形可点区域里放一个 24dp 图标（齿轮、返回） */
    private fun iconButton(res: Int, label: Int, onClick: () -> Unit) = FrameLayout(this).apply {
        contentDescription = getString(label)
        pressable(null, 24, onClick)
        addView(icon(res, color(R.color.text_variant)), FrameLayout.LayoutParams(dp(24), dp(24), Gravity.CENTER))
        layoutParams = LinearLayout.LayoutParams(dp(48), dp(48))
    }

    private fun sectionLabel(res: Int) = text(getString(res), 14f, R.color.text_variant, SEMIBOLD).apply {
        setPadding(dp(4), dp(20), dp(4), dp(8))
    }

    private fun hint() = text(getString(R.string.share_hint), 12f, R.color.text_variant).apply {
        setPadding(dp(4), dp(16), dp(4), 0)
        setLineSpacing(0f, 1.3f)
    }

    // 四个按钮：两行两列，「发送剪贴板」用浅蓝底，其余灰底；大屏上更高。
    // 高度不写死，只给最小高度、由内容撑开：系统字号调大时文字不会被裁掉（写死高度时小字会被裁）；
    // 按钮的高是 MATCH_PARENT，同一行两个跟着较高的那个一样高
    private fun tiles(tall: Boolean) = column().apply {
        val gap = dp(6)
        fun row(a: View, b: View) = LinearLayout(context).apply {
            addView(a, LinearLayout.LayoutParams(0, MATCH, 1f).apply { setMargins(0, gap, gap, gap) })
            addView(b, LinearLayout.LayoutParams(0, MATCH, 1f).apply { setMargins(gap, gap, 0, gap) })
        }
        addView(row(
            tile(R.drawable.ic_paste, R.string.btn_send_clipboard, R.string.btn_send_clipboard_sub, main = true, tall = tall) { sendClipboard {} },
            tile(R.drawable.ic_download, R.string.btn_receive, R.string.btn_receive_sub, main = false, tall = tall) {
                if (requireReady()) withNotificationPermission { TransferService.receive(this@MainActivity) }
            },
        ))
        addView(row(
            tile(R.drawable.ic_image, R.string.btn_photos, R.string.btn_multi_sub, main = false, tall = tall) { if (requireReady()) pickPhotos() },
            tile(R.drawable.ic_file, R.string.btn_files, R.string.btn_multi_sub, main = false, tall = tall) { if (requireReady()) pickFiles() },
        ))
    }

    private fun tile(icon: Int, label: Int, sub: Int, main: Boolean, tall: Boolean, onClick: () -> Unit) = column().apply {
        val pad = dp(if (tall) 20 else 16)
        setPadding(pad, pad, pad, pad)
        minimumHeight = dp(if (tall) 150 else 104)
        pressable(color(if (main) R.color.main_tile else R.color.surface), 20, onClick)
        val box = if (tall) 44 else 36
        addView(circleIcon(icon, box, if (tall) 26 else 22, color(R.color.icon_bg), color(R.color.primary)), LinearLayout.LayoutParams(dp(box), dp(box)))
        addView(Space(context), LinearLayout.LayoutParams(0, 0, 1f))
        // 标题最多两行：窄的大屏右栏、英文（「Receive from PC」）一行放不下
        addView(text(getString(label), if (tall) 17f else 15f, if (main) R.color.on_main_tile else R.color.text, SEMIBOLD).oneLine().apply { maxLines = 2 })
        addView(text(getString(sub), 12f, R.color.text_variant).oneLine().apply { setPadding(0, dp(2), 0, 0) })
    }

    // ───────────── 电脑卡片、电脑列表 ─────────────

    private fun rows() = pcRows(found.map { PcRow(it.name, it.address) }, prefs.manual)

    /** 电脑有变化（找到、选中、探测结果、移除）：卡片、左栏列表、开着的弹出层一起重画 */
    private fun renderList() {
        val rows = rows()
        heroBox.removeAllViews()
        heroBox.addView(heroCard(heroState(rows, prefs.selected, prefs.selectedName)))
        listBox?.let { fillList(it, rows) }
        sheetList?.let { fillList(it, rows) }
    }

    private fun heroCard(h: Hero) = column().apply {
        setPadding(dp(20), dp(20), dp(20), dp(20))
        background = roundRect(color(R.color.hero), 24)
        val head = LinearLayout(context).apply { gravity = Gravity.CENTER_VERTICAL }
        head.addView(circleIcon(R.drawable.ic_laptop, 56, 28, color(R.color.icon_bg), color(R.color.primary)), LinearLayout.LayoutParams(dp(56), dp(56)))
        val names = column().apply { setPadding(dp(16), 0, 0, 0) }
        head.addView(names, LinearLayout.LayoutParams(0, WRAP, 1f))
        addView(head)
        when (h) {
            Hero.NoComputers -> {
                names.addView(text(getString(R.string.no_computer_title), 20f, face = MEDIUM))
                addView(text(getString(R.string.no_computer_hint), 13f, R.color.text_variant).apply {
                    setPadding(0, dp(12), 0, 0)
                    setLineSpacing(0f, 1.3f)
                })
                // 大屏左栏下面本来就有「添加电脑」
                if (!wide) addView(chip(R.string.add_computer, expand = false) { openAdd() }, LinearLayout.LayoutParams(WRAP, WRAP).apply { topMargin = dp(16) })
            }
            Hero.NotSelected -> {
                names.addView(text(getString(R.string.not_selected_title), 20f, face = MEDIUM))
                if (!wide) addView(chip(R.string.choose, expand = true) { openSheet() }, LinearLayout.LayoutParams(WRAP, WRAP).apply {
                    topMargin = dp(16)
                    gravity = Gravity.END
                })
            }
            is Hero.Selected -> {
                names.addView(text(h.name, 22f, face = MEDIUM).oneLine())
                val status = statusOf(h.address)
                names.addView(LinearLayout(context).apply {
                    gravity = Gravity.CENTER_VERTICAL
                    setPadding(0, dp(4), 0, 0)
                    addView(View(context).apply { background = oval(dotColor(status)) }, LinearLayout.LayoutParams(dp(8), dp(8)).apply { marginEnd = dp(6) })
                    addView(text(status?.let { statusText(it) } ?: "", 13f).oneLine())
                })
                addView(LinearLayout(context).apply {
                    gravity = Gravity.CENTER_VERTICAL
                    setPadding(0, dp(16), 0, 0)
                    addView(text(h.address.text, 12f, R.color.text_variant).oneLine(), LinearLayout.LayoutParams(0, WRAP, 1f))
                    if (!wide) addView(chip(R.string.switch_computer, expand = true) { openSheet() })
                })
            }
        }
    }

    /** 卡片上的小药丸按钮（「切换 ▾」「选择 ▾」「添加电脑」） */
    private fun chip(label: Int, expand: Boolean, onClick: () -> Unit) = LinearLayout(this).apply {
        gravity = Gravity.CENTER_VERTICAL
        minimumHeight = dp(32)
        setPadding(dp(14), dp(6), dp(if (expand) 8 else 14), dp(6))
        pressable(color(R.color.icon_bg), 16, onClick)
        addView(text(getString(label), 13f, R.color.primary, SEMIBOLD))
        if (expand) addView(icon(R.drawable.ic_expand, color(R.color.primary)), LinearLayout.LayoutParams(dp(18), dp(18)).apply { marginStart = dp(2) })
    }

    private fun fillList(box: LinearLayout, rows: List<PcRow>) {
        box.removeAllViews()
        val selected = prefs.selected
        for (r in rows) box.addView(pcRow(r, r.address == selected))
        box.addView(listRow(R.drawable.ic_add, null) {
            sheet?.dismiss()
            openAdd()
        }.apply {
            addView(text(getString(R.string.add_computer), 16f, R.color.primary).apply { setPadding(dp(16), 0, 0, 0) })
        })
    }

    /** 列表的一行：48dp 以上高，按下有水波纹；图标位在左 */
    private fun listRow(iconRes: Int, iconBg: Int?, onClick: () -> Unit) = LinearLayout(this).apply {
        gravity = Gravity.CENTER_VERTICAL
        minimumHeight = dp(64)
        setPadding(dp(8), dp(10), dp(8), dp(10))
        pressable(null, 16, onClick)
        val tint = color(R.color.primary)
        addView(if (iconBg != null) circleIcon(iconRes, 40, 22, iconBg, tint) else circleIcon(iconRes, 40, 24, Color.TRANSPARENT, tint),
            LinearLayout.LayoutParams(dp(40), dp(40)))
    }

    private fun pcRow(r: PcRow, selected: Boolean) = listRow(R.drawable.ic_laptop, color(R.color.surface)) {
        sheet?.dismiss()
        select(r.name, r.address)
    }.apply {
        if (r.address in prefs.manual) setOnLongClickListener { confirmRemove(r.address) }
        val status = statusOf(r.address)
        addView(column().apply {
            setPadding(dp(16), 0, dp(8), 0)
            addView(text(r.name, 16f).oneLine())
            addView(text(status?.let { statusText(it) } ?: r.address.text, 12f, statusColor(status)).oneLine())
        }, LinearLayout.LayoutParams(0, WRAP, 1f))
        addView(icon(if (selected) R.drawable.ic_radio_on else R.drawable.ic_radio_off, color(if (selected) R.color.primary else R.color.text_variant)),
            LinearLayout.LayoutParams(dp(24), dp(24)))
    }

    private fun statusOf(a: Address): Status? = when {
        movedFrom(a) != null -> Status.MOVED
        prefs.key(a).isEmpty() -> Status.NO_KEY
        a == statusAddress && probed != null -> probed
        a == prefs.selected -> Status.CHECKING
        else -> null
    }

    private fun statusText(s: Status) = getString(when (s) {
        Status.CONNECTED -> R.string.status_connected
        Status.CHECKING -> R.string.status_checking
        Status.UNREACHABLE -> R.string.status_unreachable
        Status.WRONG_KEY -> R.string.status_wrong_key
        Status.NO_KEY -> R.string.status_no_key
        Status.MOVED -> R.string.status_moved
    })

    private fun statusColor(s: Status?) = when (s) {
        Status.CONNECTED -> R.color.ok
        Status.UNREACHABLE, Status.WRONG_KEY -> R.color.error
        else -> R.color.text_variant
    }

    private fun dotColor(s: Status?) = color(when (s) {
        Status.CONNECTED -> R.color.dot_ok
        Status.UNREACHABLE, Status.WRONG_KEY -> R.color.error
        else -> R.color.text_variant
    })

    // 「选择电脑」底部弹出层（手机排法）：系统 Dialog 放在底部，顶上大圆角，最宽 640dp（照 Material 3 底部弹出层）
    private fun openSheet() {
        if (sheet != null) return
        val list = column()
        val content = column().apply {
            val r = dp(28).toFloat()
            background = GradientDrawable().apply {
                setColor(color(R.color.sheet))
                cornerRadii = floatArrayOf(r, r, r, r, 0f, 0f, 0f, 0f)
            }
            addView(View(context).apply { background = roundRect(color(R.color.text_variant), 2).apply { alpha = 100 } },
                LinearLayout.LayoutParams(dp(32), dp(4)).apply {
                    gravity = Gravity.CENTER_HORIZONTAL
                    setMargins(0, dp(14), 0, dp(14))
                })
            addView(text(getString(R.string.choose_computer), 20f, face = MEDIUM).apply { setPadding(dp(12), 0, dp(12), dp(8)) })
            // 电脑多、窗口矮时列表滚动，末尾的「添加电脑」也够得到
            addView(ScrollView(context).apply { addView(list) }, LinearLayout.LayoutParams(MATCH, WRAP))
            setOnApplyWindowInsetsListener { v, w ->
                val bottom = if (Build.VERSION.SDK_INT >= 30) w.getInsets(WindowInsets.Type.navigationBars()).bottom
                else @Suppress("DEPRECATION") w.systemWindowInsetBottom
                v.setPadding(dp(8), 0, dp(8), dp(16) + bottom)
                w
            }
            setPadding(dp(8), 0, dp(8), dp(16))
        }
        val d = Dialog(this)
        d.requestWindowFeature(Window.FEATURE_NO_TITLE)
        d.setContentView(content)
        d.setCanceledOnTouchOutside(true)
        d.window?.apply {
            setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
            setGravity(Gravity.BOTTOM)
            setLayout(minOf(dp(resources.configuration.screenWidthDp), dp(SHEET_MAX_DP)), ViewGroup.LayoutParams.WRAP_CONTENT)
            setWindowAnimations(android.R.style.Animation_InputMethod)
            setDimAmount(0.32f)
        }
        d.setOnDismissListener {
            sheet = null
            sheetList = null
        }
        sheet = d
        sheetList = list
        fillList(list, rows())
        d.show()
    }

    private fun confirmRemove(a: Address): Boolean {
        dialog = AlertDialog.Builder(this)
            .setTitle(getString(R.string.remove_title, a.text))
            .setPositiveButton(R.string.remove) { _, _ ->
                val wasSelected = a == prefs.selected
                prefs.remove(a)
                renderList()
                // 正在改的就是这台：没了就变成添加；移除别的电脑不动右边正在填的内容
                if (wasSelected && page == Page.SETTINGS) openSettings()
            }
            .setNegativeButton(R.string.cancel, null)
            .show()
        return true
    }

    /**
     * 选中的电脑好像换了地址：找到的这台和选中的那台同名、地址不同、还没填密钥，返回原来的地址。
     * 只凭名字不能认定是同一台（别的网络里谁都能起同样的名字），所以不自动换过去，要用户点一下确认
     */
    private fun movedFrom(a: Address): Address? {
        val old = prefs.selected ?: return null
        val sameName = found.any { it.address == a && it.name == prefs.selectedName }
        return old.takeIf { sameName && it != a && prefs.key(a).isEmpty() && prefs.key(it).isNotEmpty() }
    }

    private fun confirmMove(name: String, from: Address, to: Address) {
        dialog = AlertDialog.Builder(this)
            .setTitle(getString(R.string.moved_title, name))
            .setMessage(getString(R.string.moved_message, from.text, to.text))
            .setPositiveButton(R.string.moved_use) { _, _ ->
                prefs.moveSelected(to)
                select(name, to)
            }
            .setNegativeButton(R.string.cancel, null)
            .show()
    }

    private fun select(name: String, address: Address) {
        movedFrom(address)?.let { return confirmMove(name, it, address) }
        // 大屏上点的就是右边正在改的这台：什么都不换，草稿留着
        if (address == prefs.selected && page == Page.SETTINGS) return
        prefs.selected = address
        prefs.selectedName = name.takeIf { n -> found.any { it.name == n } }
        statusAddress = null
        probed = null
        renderList()
        fillSettings()
        // 大屏上「添加电脑」开着时点了左栏的电脑：右栏改成这台的设置（表单已换成它的地址、密钥）
        if (page == Page.ADD) showPage(Page.SETTINGS)
        if (prefs.key(address).isEmpty()) {
            Toast.makeText(this, R.string.need_key, Toast.LENGTH_SHORT).show()
            showPage(Page.SETTINGS)
            keyEdit.requestFocus()
        } else {
            probe()
        }
    }

    // ───────────── 设置 / 添加电脑 ─────────────

    private fun buildSettings(): View {
        val c = column().apply {
            setPadding(dp(if (wide) 12 else 16), 0, dp(if (wide) 24 else 16), dp(12))
            addView(LinearLayout(context).apply {
                gravity = Gravity.CENTER_VERTICAL
                minimumHeight = dp(64)
                addView(iconButton(R.drawable.ic_back, R.string.back) { backTarget(page)?.let { showPage(it) } })
                settingsTitle = text("", 20f, face = MEDIUM).oneLine().apply { setPadding(dp(8), 0, 0, 0) }
                addView(settingsTitle)
            })
            addView(text(getString(R.string.settings_desc), 14f, R.color.text_variant).apply {
                setPadding(dp(4), dp(4), dp(4), 0)
                setLineSpacing(0f, 1.3f)
            })
            addView(fieldLabel(R.string.settings_address))
            addressEdit = field(InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS)
            addView(withClearButton(addressEdit))
            addView(text(getString(R.string.settings_address_help), 12f, R.color.text_variant).apply { setPadding(dp(4), dp(6), dp(4), 0) })
            addView(fieldLabel(R.string.settings_key))
            keyEdit = field(InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS)
            addView(keyEdit, LinearLayout.LayoutParams(MATCH, WRAP))
            addView(pillButton(R.string.settings_test) { saveAndTest() }, LinearLayout.LayoutParams(MATCH, WRAP).apply { topMargin = dp(28) })
            resultRow = LinearLayout(context).apply {
                gravity = Gravity.CENTER
                setPadding(dp(4), dp(14), dp(4), dp(14))
            }
            addView(resultRow, LinearLayout.LayoutParams(MATCH, WRAP))
            addView(Space(context), LinearLayout.LayoutParams(0, 0, 1f))
            addView(text(getString(R.string.settings_version, packageManager.getPackageInfo(packageName, 0).versionName), 12f, R.color.text_variant).apply {
                gravity = Gravity.CENTER
                setPadding(0, dp(24), 0, 0)
            }, LinearLayout.LayoutParams(MATCH, WRAP))
        }
        // 大屏上内容限宽 560dp 居中，输入框不会拉成一长条
        val limited = MaxWidthFrame(this, SETTINGS_MAX_DP).apply { addView(c, FrameLayout.LayoutParams(MATCH, MATCH)) }
        return ScrollView(this).apply {
            isFillViewport = true
            addView(FrameLayout(context).apply {
                addView(limited, FrameLayout.LayoutParams(MATCH, MATCH, Gravity.CENTER_HORIZONTAL))
            }, ViewGroup.LayoutParams(MATCH, WRAP))
        }
    }

    private fun fieldLabel(res: Int) = text(getString(res), 14f, face = SEMIBOLD).apply { setPadding(dp(4), dp(18), dp(4), dp(8)) }

    /** 输入框右边的「清空」：有字时才显示 */
    private fun withClearButton(edit: EditText) = FrameLayout(this).apply {
        edit.setPadding(dp(16), 0, dp(48), 0)
        addView(edit, FrameLayout.LayoutParams(MATCH, WRAP))
        val clear = FrameLayout(context).apply {
            contentDescription = getString(R.string.clear)
            pressable(null, 20) { edit.setText("") }
            addView(icon(R.drawable.ic_clear, color(R.color.text_variant)), FrameLayout.LayoutParams(dp(20), dp(20), Gravity.CENTER))
            visibility = View.GONE
        }
        addView(clear, FrameLayout.LayoutParams(dp(44), dp(44), Gravity.END or Gravity.CENTER_VERTICAL).apply { marginEnd = dp(4) })
        edit.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
            override fun afterTextChanged(s: Editable?) {
                clear.visibility = if (s.isNullOrEmpty()) View.GONE else View.VISIBLE
            }
        })
    }

    private fun showResult(kind: ResultKind, msg: String) {
        result = Result(kind, msg)
        resultRow.removeAllViews()
        val colorRes = when (kind) {
            ResultKind.PENDING -> R.color.text_variant
            ResultKind.OK -> R.color.ok
            ResultKind.FAIL -> R.color.error
        }
        if (kind != ResultKind.PENDING) {
            resultRow.addView(icon(if (kind == ResultKind.OK) R.drawable.ic_check_circle else R.drawable.ic_error, color(colorRes)),
                LinearLayout.LayoutParams(dp(18), dp(18)).apply { marginEnd = dp(8) })
        }
        resultRow.addView(text(msg, 14f, colorRes), LinearLayout.LayoutParams(WRAP, WRAP))
    }

    private fun clearResult() {
        testSeq++
        result = null
        resultRow.removeAllViews()
    }

    /** 设置页填当前选中那台的地址和密钥 */
    private fun fillSettings() {
        val a = prefs.selected
        addressEdit.setText(a?.text ?: "")
        keyEdit.setText(a?.let { prefs.key(it) } ?: "")
        clearResult()
    }

    /** 齿轮（以及别处要求先设置时）：选了电脑就改它，没选就是添加 */
    private fun openSettings() {
        fillSettings()
        if (prefs.selected == null) {
            showPage(Page.ADD)
            addressEdit.requestFocus()
        } else {
            showPage(Page.SETTINGS)
        }
    }

    private fun openAdd() {
        addressEdit.setText("")
        keyEdit.setText("")
        clearResult()
        showPage(Page.ADD)
        addressEdit.requestFocus()
    }

    /** 保存地址和密钥（地址是新的就加进手动列表并选中），再 ping 一下 */
    private fun saveAndTest() {
        // 再次提交就作废上一次还没回来的测试：它的结果不能盖掉这次的校验提示
        testSeq++
        val address = parseAddress(addressEdit.text.toString())
        if (address == null) {
            showResult(ResultKind.FAIL, getString(R.string.add_invalid))
            return
        }
        val key = keyEdit.text.toString().trim()
        if (key.isEmpty()) {
            showResult(ResultKind.FAIL, getString(R.string.settings_need_key))
            return
        }
        prefs.setKey(address, key)
        val known = found.firstOrNull { it.address == address }
        if (known == null && address !in prefs.manual) prefs.manual = prefs.manual + address
        prefs.selected = address
        prefs.selectedName = known?.name
        statusAddress = null
        probed = null
        probeSeq++  // 改了地址或密钥：用旧配置发出的探测作废
        renderList()
        if (page == Page.ADD) showPage(Page.SETTINGS)
        showResult(ResultKind.PENDING, getString(R.string.settings_testing))
        val seq = ++testSeq
        Thread {
            val (kind, msg) = try {
                ResultKind.OK to getString(R.string.settings_ok, PcClient(address, key).ping())
            } catch (e: Exception) {
                ResultKind.FAIL to describeError(e)
            }
            runOnUiThread {
                if (!isDestroyed && seq == testSeq) {
                    showResult(kind, msg)
                    probe()
                }
            }
        }.start()
    }

    /** 探一下选中的电脑通不通（卡片上写「已连接」等） */
    private fun probe() {
        val (address, key) = prefs.ready() ?: return
        val seq = ++probeSeq
        Thread {
            val status = try {
                PcClient(address, key).ping()
                Status.CONNECTED
            } catch (e: TransferException) {
                if (e.status == 401) Status.WRONG_KEY else Status.UNREACHABLE
            } catch (e: Exception) {
                Status.UNREACHABLE
            }
            runOnUiThread {
                if (isDestroyed || seq != probeSeq || address != prefs.selected) return@runOnUiThread
                statusAddress = address
                probed = status
                renderList()
            }
        }.start()
    }

    /** 手机排法整页切换；大屏排法只换右栏，左栏不动 */
    private fun showPage(p: Page) {
        page = p
        homeView.visibility = if (p == Page.HOME) View.VISIBLE else View.GONE
        settingsView.visibility = if (p == Page.HOME) View.GONE else View.VISIBLE
        settingsTitle.setText(if (p == Page.ADD) R.string.add_computer else R.string.settings_title)
        if (p == Page.HOME) {
            currentFocus?.clearFocus()
            getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(window.decorView.windowToken, 0)
        }
        updateBackCallback()
    }

    // ───────────── 选照片、选文件 ─────────────

    private fun pickPhotos() {
        val intent = if (Build.VERSION.SDK_INT >= 33) {
            Intent(MediaStore.ACTION_PICK_IMAGES).putExtra(MediaStore.EXTRA_PICK_IMAGES_MAX, MediaStore.getPickImagesMaxLimit())
        } else {
            Intent(Intent.ACTION_GET_CONTENT).setType("image/*").putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true).addCategory(Intent.CATEGORY_OPENABLE)
        }
        @Suppress("DEPRECATION")
        startActivityForResult(intent, REQ_PICK)
    }

    private fun pickFiles() {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).setType("*/*").putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true).addCategory(Intent.CATEGORY_OPENABLE)
        @Suppress("DEPRECATION")
        startActivityForResult(intent, REQ_PICK)
    }

    @Deprecated("Deprecated in Java")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        @Suppress("DEPRECATION")
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != REQ_PICK || resultCode != RESULT_OK || data == null) return
        val clip = data.clipData
        val uris = if (clip != null) (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).uri } else listOfNotNull(data.data)
        if (uris.isEmpty() || !requireReady()) return
        withNotificationPermission { TransferService.sendFiles(this, uris) }
    }

    companion object {
        const val EXTRA_OPEN_SETTINGS = "openSettings"
        private const val REQ_PICK = 10
        private const val MATCH = ViewGroup.LayoutParams.MATCH_PARENT
        private const val WRAP = ViewGroup.LayoutParams.WRAP_CONTENT
        private const val SETTINGS_MAX_DP = 560
        private const val SHEET_MAX_DP = 640
        private const val S_PAGE = "page"
        private const val S_ADDRESS = "address"
        private const val S_KEY = "key"
        private const val S_RESULT_KIND = "resultKind"
        private const val S_RESULT = "result"
    }
}
