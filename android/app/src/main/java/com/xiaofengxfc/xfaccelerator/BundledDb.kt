package com.xiaofengxfc.xfaccelerator

import android.content.Context
import java.io.File

/**
 * 随 APK 内置、启动时复制到数据目录的数据库文件（GeoIP / GeoSite 共用）。
 *
 * 内核只从 `-d` 指定的数据目录读数据库，APK 的 assets 它读不到，所以要把随包
 * 那份复制过去。已经抄好的不再重抄，只有 App 更新过才换一份新的。
 */
class BundledDb(
    val fileName: String,
    private val minBytes: Long,
    private val isValid: (File) -> Boolean,
) {
    private val assetName = fileName

    fun isUsable(file: File): Boolean =
        file.isFile && file.length() >= minBytes && isValid(file)

    /** 现在的库能直接用吗：数据目录里有完整库，且是这次安装的 App 抄进去的。 */
    fun isInstalled(dataDir: File, stamp: String): Boolean =
        isUsable(File(dataDir, fileName)) && readStamp(File(dataDir, fileName + STAMP_SUFFIX)) == stamp

    /**
     * 确保数据目录里有一份可用的库，返回它到底能不能用。
     *
     * 从 assets 复制，先写 `.part` 再改名：抄一半被打断不能留下半个库。
     * APK 里没有这份库（打包漏了）或复制失败时保持现状，返回现有库是否可用。
     */
    @Synchronized
    fun ensureInstalled(context: Context, dataDir: File): Boolean {
        val stamp = installStamp(context)
        if (isInstalled(dataDir, stamp)) return true
        val target = File(dataDir, fileName)
        val part = File(dataDir, fileName + PART_SUFFIX)
        return try {
            dataDir.mkdirs()
            context.assets.open(assetName).use { input ->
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
            File(dataDir, fileName + STAMP_SUFFIX).writeText(stamp)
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

    private companion object {
        const val PART_SUFFIX = ".part"

        /** 抄库时记下 App 的安装/更新时间：App 更新过就重抄一次，等于"库随版本刷新"。 */
        const val STAMP_SUFFIX = ".stamp"
    }
}
