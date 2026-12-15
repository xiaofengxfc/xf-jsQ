package com.xiaofengxfc.xfaccelerator

import android.content.Context
import java.io.File
import java.io.RandomAccessFile

/**
 * 内置 GeoIP 库的落盘。
 *
 * 内核只从 `-d` 指定的数据目录读 `geoip.metadb`，APK 的 assets 它读不到，所以要把随包
 * 那份复制过去。缺库时内核会为 `GEOIP,CN,DIRECT` 现场去下载 mmdb，国内网络下经常卡到
 * 25 秒启动超时，所以「规则里有没有这条」和「库里在不在」必须同进同退。
 */
object GeoIpBundle {
    const val FILE_NAME = "geoip.metadb"

    /** 数据目录里那份 MMDB 至少这么大才算完整（残缺的库会让内核起不来）。 */
    private const val MIN_BYTES = 1_000_000L

    /** MMDB 的元数据标记在文件尾部：用它确认是数据库，而不是半截文件或错误页。 */
    private const val MMDB_MARKER = "MaxMind.com"

    private val db = BundledDb(FILE_NAME, MIN_BYTES, ::looksLikeMmdb)

    /** 文件像不像一份完整的 MMDB：只读尾部 512 字节，不必把 8MB 读进内存。 */
    fun isUsable(file: File): Boolean = file.isFile && file.length() >= MIN_BYTES && looksLikeMmdb(file)

    private fun looksLikeMmdb(file: File): Boolean = try {
        RandomAccessFile(file, "r").use { handle ->
            val tailLength = minOf(handle.length(), 512L)
            val tail = ByteArray(tailLength.toInt())
            handle.seek(handle.length() - tailLength)
            handle.readFully(tail)
            tail.toString(Charsets.ISO_8859_1).contains(MMDB_MARKER)
        }
    } catch (_: Exception) {
        false
    }

    fun isInstalled(dataDir: File, stamp: String): Boolean = db.isInstalled(dataDir, stamp)

    @Synchronized
    fun ensureInstalled(context: Context, dataDir: File): Boolean =
        db.ensureInstalled(context, dataDir)
}
