package io.github.dreamhoa.pluckr.phone

// 界面用的小工具：dp、圆角背景（按下带水波纹）、文字、图标、输入框、药丸按钮、限宽容器。
// 样子照 Google Wallet / Google Home，数值照 Material 3；全部用平台控件和 Drawable，不加库。

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.graphics.drawable.StateListDrawable
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.TextView

fun Context.dp(v: Int) = (v * resources.displayMetrics.density).toInt()

fun Context.color(res: Int) = getColor(res)

val MEDIUM: Typeface = Typeface.create(Typeface.DEFAULT, 500, false)
val SEMIBOLD: Typeface = Typeface.create(Typeface.DEFAULT, 600, false)

fun Context.roundRect(fill: Int, radiusDp: Int, stroke: Int? = null) = GradientDrawable().apply {
    setColor(fill)
    cornerRadius = dp(radiusDp).toFloat()
    if (stroke != null) setStroke(dp(2), stroke)
}

fun Context.oval(fill: Int) = GradientDrawable().apply {
    shape = GradientDrawable.OVAL
    setColor(fill)
}

/** 可点：按下有水波纹。有底色的用底色当形状；透明的（列表行）给一个同样圆角的遮罩 */
fun View.pressable(fill: Int?, radiusDp: Int, onClick: () -> Unit) {
    val c = context
    val content = fill?.let { c.roundRect(it, radiusDp) }
    val mask = if (fill == null) c.roundRect(Color.WHITE, radiusDp) else null
    background = RippleDrawable(ColorStateList.valueOf(c.color(R.color.ripple)), content, mask)
    isClickable = true
    isFocusable = true
    setOnClickListener { onClick() }
}

fun Context.text(value: CharSequence, sp: Float, colorRes: Int = R.color.text, face: Typeface? = null) = TextView(this).apply {
    text = value
    setTextSize(TypedValue.COMPLEX_UNIT_SP, sp)
    setTextColor(color(colorRes))
    if (face != null) typeface = face
}

/** 单行，放不下时末尾省略（电脑名、地址） */
fun TextView.oneLine() = apply {
    maxLines = 1
    ellipsize = TextUtils.TruncateAt.END
}

fun Context.icon(res: Int, tint: Int) = ImageView(this).apply {
    setImageResource(res)
    imageTintList = ColorStateList.valueOf(tint)
}

/** 圆底里放一个图标（卡片、按钮、列表行的头像） */
fun Context.circleIcon(res: Int, boxDp: Int, iconDp: Int, fill: Int, tint: Int) = FrameLayout(this).apply {
    background = oval(fill)
    addView(icon(res, tint), FrameLayout.LayoutParams(dp(iconDp), dp(iconDp), Gravity.CENTER))
}

/** 灰底圆角输入框；获得焦点时变白底加蓝色描边（照 Google Wallet 的填充式输入框） */
fun Context.field(type: Int) = EditText(this).apply {
    background = StateListDrawable().apply {
        addState(intArrayOf(android.R.attr.state_focused), roundRect(color(R.color.bg), 16, color(R.color.primary)))
        addState(intArrayOf(), roundRect(color(R.color.surface), 16))
    }
    inputType = type
    setSingleLine()
    setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
    setTextColor(color(R.color.text))
    gravity = Gravity.CENTER_VERTICAL
    minHeight = dp(52)
    setPadding(dp(16), 0, dp(16), 0)
}

/** 药丸形主按钮 */
fun Context.pillButton(label: Int, onClick: () -> Unit) = text(getString(label), 15f, R.color.on_primary, SEMIBOLD).apply {
    gravity = Gravity.CENTER
    minHeight = dp(52)
    pressable(color(R.color.primary), 26, onClick)
}

/** 宽度不超过 maxWidthDp（大屏上的设置页、底部弹出层）；放在父布局里水平居中 */
class MaxWidthFrame(context: Context, maxWidthDp: Int) : FrameLayout(context) {
    private val maxWidth = context.dp(maxWidthDp)

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val size = MeasureSpec.getSize(widthMeasureSpec)
        val spec = if (size > maxWidth) MeasureSpec.makeMeasureSpec(maxWidth, MeasureSpec.EXACTLY) else widthMeasureSpec
        super.onMeasure(spec, heightMeasureSpec)
    }
}
