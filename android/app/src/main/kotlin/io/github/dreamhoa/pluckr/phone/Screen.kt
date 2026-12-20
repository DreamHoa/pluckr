package io.github.dreamhoa.pluckr.phone

// 首页和设置的状态（纯逻辑，不碰安卓接口，JVM 单元测试直接测）：大屏左栏多宽、返回键去哪、电脑卡片显示什么、列表里有哪些电脑。
// 「多宽算大屏」不在这里：写在资源 values-w600dp/bools.xml（谷歌大屏规范「中等」宽度起点 600dp）。
// 放资源里系统才知道这是断点，拖分屏分隔线越过它时会重建页面（不越过断点的尺寸变化不重建）。

/** 大屏左栏宽（dp）：卡片 340 + 两边留白，窗口窄时按 45% 收，右栏的按钮标题才放得下 */
fun leftPaneDp(widthDp: Int) = minOf(376, widthDp * 45 / 100)

/** 当前页：手机排法是整页切换；大屏排法是右栏切换，左栏不动 */
enum class Page { HOME, SETTINGS, ADD }

/** 返回键：设置、添加电脑先收起回首页；在首页返回 null，交给系统 */
fun backTarget(page: Page): Page? = if (page == Page.HOME) null else Page.HOME

data class PcRow(val name: String, val address: Address)

/** 列表里的电脑：找到的在前，手动添加的跟在后面（找到的里已有的不重复，名字用主机名） */
fun pcRows(found: List<PcRow>, manual: List<Address>): List<PcRow> =
    found + manual.filter { m -> found.none { it.address == m } }.map { PcRow(it.host, it) }

/** 电脑卡片显示哪种 */
sealed interface Hero {
    data object NoComputers : Hero
    data object NotSelected : Hero
    data class Selected(val name: String, val address: Address) : Hero
}

/** 选了就显示选中的那台（列表里暂时没有也一样：可能还没找到），名字优先用列表里的；没选时看列表空不空 */
fun heroState(rows: List<PcRow>, selected: Address?, selectedName: String?): Hero = when {
    selected != null -> Hero.Selected(rows.firstOrNull { it.address == selected }?.name ?: selectedName ?: selected.host, selected)
    rows.isEmpty() -> Hero.NoComputers
    else -> Hero.NotSelected
}
