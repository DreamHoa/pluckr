package io.github.dreamhoa.pluckr.phone

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ScreenTest {
    private val office = Address("office-pc.local", 53320)
    private val home = Address("192.168.1.30", 53320)

    // ───────────── 排法、返回键 ─────────────

    @Test fun leftPaneShrinksOnNarrowWideWindows() {
        assertEquals("刚到 600dp 时按 45% 收", 270, leftPaneDp(600))
        assertEquals("Fold 内屏这么宽就用满 376", 376, leftPaneDp(860))
    }

    @Test fun backClosesSettingsFirstThenLeavesToSystem() {
        assertEquals(Page.HOME, backTarget(Page.SETTINGS))
        assertEquals(Page.HOME, backTarget(Page.ADD))
        assertNull(backTarget(Page.HOME))
    }

    // ───────────── 电脑列表、电脑卡片 ─────────────

    @Test fun manualComputersFollowFoundOnesWithoutDuplicates() {
        val found = listOf(PcRow("OFFICE-PC", office))
        assertEquals(listOf(PcRow("OFFICE-PC", office), PcRow("192.168.1.30", home)), pcRows(found, listOf(home, office)))
    }

    @Test fun heroWithoutSelection() {
        // 只差「列表里有没有电脑」
        assertEquals(Hero.NoComputers, heroState(emptyList(), null, null))
        assertEquals(Hero.NotSelected, heroState(listOf(PcRow("OFFICE-PC", office)), null, null))
    }

    @Test fun heroShowsSelectedEvenIfNotInListYet() {
        // 只差「选没选」：列表都是空的，选了就显示选中的那台（还没找到时用记下的名字，没有名字用主机名）
        assertEquals(Hero.Selected("OFFICE-PC", office), heroState(emptyList(), office, "OFFICE-PC"))
        assertEquals(Hero.Selected("192.168.1.30", home), heroState(emptyList(), home, null))
    }

    @Test fun heroPrefersNameFromList() {
        assertEquals(Hero.Selected("OFFICE-PC", office), heroState(listOf(PcRow("OFFICE-PC", office)), office, "OLD-NAME"))
    }
}
