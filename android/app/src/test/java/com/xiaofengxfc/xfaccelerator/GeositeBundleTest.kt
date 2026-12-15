package com.xiaofengxfc.xfaccelerator

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/**
 * 内置 GeoSite 库的落盘判定。
 *
 * 真机上"复制 assets"这一步靠 Android 框架，跑不进 JVM 单测；这里只测纯文件逻辑：
 * 什么算一份能用的库、什么时候该重抄。口径与电脑端 `xf-net::geosite` 同源。
 */
class GeositeBundleTest {
    private fun tempDir(): File {
        val dir = File.createTempFile("geosite-bundle", "")
        dir.delete()
        dir.mkdirs()
        return dir
    }

    private fun fakeDatabase(size: Int = 1_100_000, marker: String = "google.com"): ByteArray {
        val bytes = ByteArray(size)
        val head = marker.toByteArray(Charsets.ISO_8859_1)
        head.copyInto(bytes, 32)
        return bytes
    }

    @Test
    fun a_complete_database_is_usable() {
        val dir = tempDir()
        val file = File(dir, GeositeBundle.FILE_NAME)
        file.writeBytes(fakeDatabase())
        assertTrue(GeositeBundle.isUsable(file))

        assertFalse("太小的文件不算库", GeositeBundle.isUsable(File(dir, "tiny").apply { writeBytes(fakeDatabase(4096)) }))
        assertFalse("没有域名标记的多半是错误页或半截文件", GeositeBundle.isUsable(File(dir, "nomarker").apply { writeBytes(fakeDatabase(marker = "error page")) }))
        assertFalse("文件不存在", GeositeBundle.isUsable(File(dir, "missing.dat")))

        dir.deleteRecursively()
    }

    @Test
    fun the_installed_copy_survives_until_the_app_is_updated() {
        val dir = tempDir()
        File(dir, GeositeBundle.FILE_NAME).writeBytes(fakeDatabase())
        File(dir, GeositeBundle.FILE_NAME + ".stamp").writeText("1000")

        assertTrue("同一个版本不该重抄", GeositeBundle.isInstalled(dir, "1000"))
        assertFalse("App 更新过就要重抄一份", GeositeBundle.isInstalled(dir, "2000"))

        dir.deleteRecursively()
    }
}
