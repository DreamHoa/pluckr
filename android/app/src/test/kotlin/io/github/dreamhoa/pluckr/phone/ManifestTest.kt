package io.github.dreamhoa.pluckr.phone

// 清单和备份规则里几条写错了编译也过、只在真机上才出事的约定。单元测试的工作目录是 android/app。

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.w3c.dom.Element
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory

class ManifestTest {
    private fun xml(path: String): Element =
        DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(File("src/main/$path")).documentElement

    private fun Element.all(tag: String): List<Element> = getElementsByTagName(tag).let { l -> (0 until l.length).map { l.item(it) as Element } }

    /** noHistory 的界面收不到 onRequestPermissionsResult：要申请权限的界面用了它，点完授权框就没有下文 */
    @Test fun activitiesThatRequestPermissionsKeepHistory() {
        val activities = xml("AndroidManifest.xml").all("activity")
        assertEquals(listOf(".MainActivity", ".ShareActivity", ".ClipboardActivity"), activities.map { it.getAttribute("android:name") })
        assertEquals(emptyList<String>(), activities.filter { it.getAttribute("android:noHistory") == "true" }.map { it.getAttribute("android:name") })
        // 透明的两个不进最近任务
        assertEquals(
            listOf(".ShareActivity", ".ClipboardActivity"),
            activities.filter { it.getAttribute("android:excludeFromRecents") == "true" }.map { it.getAttribute("android:name") },
        )
    }

    /** 密钥（pc）和「问过通知权限」（perm）只对这台手机、这次安装有效，三处规则都要排除 */
    @Test fun everyPreferenceFileStaysOutOfBackups() {
        val used = File("src/main/kotlin").walk().filter { it.extension == "kt" }
            .flatMap { Regex("getSharedPreferences\\(\"([^\"]+)\"").findAll(it.readText()).map { m -> m.groupValues[1] + ".xml" } }.toSet()
        assertEquals(setOf("pc.xml", "perm.xml"), used)
        val rules = xml("res/xml/data_extraction_rules.xml")
        val sections = listOf(xml("res/xml/backup_rules.xml"), rules.all("cloud-backup").single(), rules.all("device-transfer").single())
        for (s in sections) {
            val excluded = s.all("exclude").filter { it.getAttribute("domain") == "sharedpref" }.map { it.getAttribute("path") }.toSet()
            assertTrue("${s.tagName}: $excluded", excluded.containsAll(used))
        }
    }
}
