package com.xiaofengxfc.xfaccelerator

import android.content.Context
import java.io.File
import java.io.RandomAccessFile

/**
 * 内置 GeoSite 库（`geosite.dat`）的落盘。
 *
 * 规则代理用 `GEOSITE,cn,DIRECT` 兜底国内域名，DNS 分流策略也用 `geosite:cn`。
 * 缺库时内核会现场下载，国内网络下常卡到启动超时——规则与库必须同进同退。
 * 判定口径与电脑端 `xf-net::geosite` 同源：体积过线且头部能找到域名样例。
 */
object GeositeBundle {
    const val FILE_NAME = "geosite.dat"

    private const val MIN_BYTES = 1_000_000L
    private const val DOMAIN_MARKER = "google.com"
    private const val HEAD_BYTES = 256 * 1024

    private val db = BundledDb(FILE_NAME, MIN_BYTES, ::looksLikeGeosite)

    fun isUsable(file: File): Boolean = file.isFile && file.length() >= MIN_BYTES && looksLikeGeosite(file)

    private fun looksLikeGeosite(file: File): Boolean = try {
        RandomAccessFile(file, "r").use { handle ->
            val length = minOf(handle.length(), HEAD_BYTES.toLong()).toInt()
            val head = ByteArray(length)
            handle.readFully(head)
            head.toString(Charsets.ISO_8859_1).contains(DOMAIN_MARKER)
        }
    } catch (_: Exception) {
        false
    }

    fun isInstalled(dataDir: File, stamp: String): Boolean = db.isInstalled(dataDir, stamp)

    @Synchronized
    fun ensureInstalled(context: Context, dataDir: File): Boolean =
        db.ensureInstalled(context, dataDir)
}
