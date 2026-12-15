package com.xiaofengxfc.xfaccelerator

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/**
 * 内置 GeoIP 库的落盘判定。
 *
 * 真机上"复制 assets"这一步要靠 Android 框架，跑不进 JVM 单测；这里只测纯文件逻辑：
 * 什么算一份能用的库、什么时候该重抄。判定口径与电脑端 `xf-net::geoip` 同源——
 * 只看体积会把下了一半的残文件当成可用，内核加载时判成
 * `MMDB invalid, remove and download`，连接直接卡死（真机踩过）。
 */
class GeoIpBundleTest {
    private fun tempDir(): File {
        val dir = File.createTempFile("geoip-bundle", "")
        dir.delete()
        dir.mkdirs()
        return dir
    }

    /** 结构上"像" metadb 的文件：体积过线 + 尾部有 MaxMind 标记。 */
    private fun fakeDatabase(size: Int = 1_100_000, marker: String = "MaxMind.com"): ByteArray {
        val bytes = ByteArray(size)
        val tail = marker.toByteArray(Charsets.ISO_8859_1)
        tail.copyInto(bytes, bytes.size - 64 - tail.size)
        return bytes
    }

    @Test
    fun a_complete_database_is_usable() {
        val dir = tempDir()
        val file = File(dir, GeoIpBundle.FILE_NAME)
        file.writeBytes(fakeDatabase())
        assertTrue(GeoIpBundle.isUsable(file))

        assertFalse("太小的文件不算库", GeoIpBundle.isUsable(File(dir, "tiny").apply { writeBytes(fakeDatabase(4096)) }))
        assertFalse("没有尾部标记的多半是错误页或半截文件", GeoIpBundle.isUsable(File(dir, "nomarker").apply { writeBytes(fakeDatabase(marker = "error page")) }))
        assertFalse("文件不存在", GeoIpBundle.isUsable(File(dir, "missing.metadb")))

        dir.deleteRecursively()
    }

    @Test
    fun the_installed_copy_survives_until_the_app_is_updated() {
        val dir = tempDir()
        File(dir, GeoIpBundle.FILE_NAME).writeBytes(fakeDatabase())
        File(dir, GeoIpBundle.FILE_NAME + ".stamp").writeText("1000")

        assertTrue("同一个版本不该重抄", GeoIpBundle.isInstalled(dir, "1000"))
        assertFalse("App 更新过就要重抄一份", GeoIpBundle.isInstalled(dir, "2000"))

        dir.deleteRecursively()
    }

    @Test
    fun a_broken_copy_is_not_counted_as_installed() {
        val dir = tempDir()
        // 抄了一半：体积够但尾部没有标记。
        File(dir, GeoIpBundle.FILE_NAME).writeBytes(ByteArray(1_200_000))
        File(dir, GeoIpBundle.FILE_NAME + ".stamp").writeText("1000")

        assertFalse(GeoIpBundle.isInstalled(dir, "1000"))

        dir.deleteRecursively()
    }
}
