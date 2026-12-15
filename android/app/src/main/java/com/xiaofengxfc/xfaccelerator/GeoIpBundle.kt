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
 *
 * 复制时机两个：App 启动后在后台先抄一份（[MihomoManager.init]），真正生成配置前再兜
 * 一次（[MihomoConfig.build]）。已经抄好的不再重抄，只有 App 更新过才换一份新的。
 */
object GeoIpBundle {
    const val FILE_NAME = "geoip.metadb"

    private const val ASSET_NAME = FILE_NAME

    /** 数据目录里那份 MMDB 至少这么大才算完整（残缺的库会让内核起不来）。 */
    private const val MIN_BYTES = 1_000_000L

    /** MMDB 的元数据标记在文件尾部：用它确认是数据库，而不是半截文件或错误页。 */
    private const val MMDB_MARKER = "MaxMind.com"

    private const val PART_SUFFIX = ".part"

    /** 抄库时记下 App 的安装/更新时间：App 更新过就重抄一次，等于"库随版本刷新"。 */
    private const val STAMP_SUFFIX = ".stamp"

    /** 文件像不像一份完整的 MMDB：只读尾部 512 字节，不必把 8MB 读进内存。 */
    fun isUsable(file: File): Boolean {
        if (!file.isFile || file.length() < MIN_BYTES) return false
        return try {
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
    }

    /** 现在的库能直接用吗：数据目录里有完整库，且是这次安装的 App 抄进去的。 */
    fun isInstalled(dataDir: File, stamp: String): Boolean =
        isUsable(File(dataDir, FILE_NAME)) && readStamp(File(dataDir, FILE_NAME + STAMP_SUFFIX)) == stamp

    /**
     * 确保数据目录里有一份可用的库，返回它到底能不能用。
     *
     * 从 assets 复制，先写 `.part` 再改名：抄一半被打断不能留下半个库。
     * APK 里没有这份库（打包漏了）或复制失败时保持现状，返回现有库是否可用——
     * 调用方照旧走"没有库就只用域名清单"的降级路径。
     */
    @Synchronized
    fun ensureInstalled(context: Context, dataDir: File): Boolean {
        val stamp = installStamp(context)
        if (isInstalled(dataDir, stamp)) return true
        val target = File(dataDir, FILE_NAME)
        val part = File(dataDir, FILE_NAME + PART_SUFFIX)
        return try {
            dataDir.mkdirs()
            context.assets.open(ASSET_NAME).use { input ->
                part.outputStream().use { output -> input.copyTo(output) }
            }
            if (!isUsable(part)) {
                part.delete()
                return isUsable(target)
            }
            if (!part.renameTo(target)) {
                // 目标已存在时 renameTo 的行为按实现而定：先删再改名。
                target.delete()
                if (!part.renameTo(target)) {
                    part.delete()
                    return isUsable(target)
                }
            }
            File(dataDir, FILE_NAME + STAMP_SUFFIX).writeText(stamp)
            isUsable(target)
        } catch (_: Exception) {
            runCatching { part.delete() }
            isUsable(target)
        }
    }

    /** App 的安装/更新时间，换版本就会变。拿不到时用常量，等于"只抄一次"。 */
    private fun installStamp(context: Context): String = try {
        context.packageManager.getPackageInfo(context.packageName, 0).lastUpdateTime.toString()
    } catch (_: Exception) {
        "0"
    }

    private fun readStamp(file: File): String = try {
        file.readText().trim()
    } catch (_: Exception) {
        ""
    }
}
