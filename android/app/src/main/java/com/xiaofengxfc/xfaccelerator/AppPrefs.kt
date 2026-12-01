package com.xiaofengxfc.xfaccelerator

import android.content.Context

class AppPrefs(context: Context) {
    private val prefs = context.getSharedPreferences("xf_settings", Context.MODE_PRIVATE)

    init {
        // 旧版本用 accelScope 选择加速范围，现在范围由连接入口决定，顺手清掉遗留键。
        prefs.edit().remove("accelScope").apply()
    }

    var subscriptionUrl: String
        get() = prefs.getString("subscriptionUrl", "") ?: ""
        set(value) = prefs.edit().putString("subscriptionUrl", value).apply()

    var autoSelect: Boolean
        get() = prefs.getBoolean("autoSelect", true)
        set(value) = prefs.edit().putBoolean("autoSelect", value).apply()

    var selectedNode: String
        get() = prefs.getString("selectedNode", "") ?: ""
        set(value) = prefs.edit().putString("selectedNode", value).apply()

    var githubToken: String
        get() = prefs.getString("githubToken", "") ?: ""
        set(value) = prefs.edit().putString("githubToken", value).apply()

    /** 勾选要加速的游戏包名，逗号分隔。 */
    var gamePackages: String
        get() = prefs.getString("gamePackages", "") ?: ""
        set(value) = prefs.edit().putString("gamePackages", value).apply()

    /** 当前线路探测间隔（秒）：到点只重测当前线路，不再每轮全量测 178 个节点。 */
    var autoInterval: Int
        get() = prefs.getInt("autoInterval", 60)
        set(value) = prefs.edit().putInt("autoInterval", value).apply()

    /** 全量测速间隔（秒）：定期重新扫一遍全部节点，用于自动选路。 */
    var fullTestInterval: Int
        get() = prefs.getInt("fullTestInterval", 300)
        set(value) = prefs.edit().putInt("fullTestInterval", value).apply()

    /** 用户手动指定过节点：为 true 时自动选路不再抢用户的选择。 */
    var pinnedNode: Boolean
        get() = prefs.getBoolean("pinnedNode", false)
        set(value) = prefs.edit().putBoolean("pinnedNode", value).apply()

    var testUrl: String
        get() = prefs.getString("testUrl", "https://www.gstatic.com/generate_204") ?: "https://www.gstatic.com/generate_204"
        set(value) = prefs.edit().putString("testUrl", value).apply()

    var downloadedApkPath: String
        get() = prefs.getString("downloadedApkPath", "") ?: ""
        set(value) = prefs.edit().putString("downloadedApkPath", value).apply()

    var downloadedVersion: String
        get() = prefs.getString("downloadedVersion", "") ?: ""
        set(value) = prefs.edit().putString("downloadedVersion", value).apply()

    var downloadedNotes: String
        get() = prefs.getString("downloadedNotes", "") ?: ""
        set(value) = prefs.edit().putString("downloadedNotes", value).apply()

    var lastUpdateCheckAt: Long
        get() = prefs.getLong("lastUpdateCheckAt", 0L)
        set(value) = prefs.edit().putLong("lastUpdateCheckAt", value).apply()

    var pendingVersion: String
        get() = prefs.getString("pendingVersion", "") ?: ""
        set(value) = prefs.edit().putString("pendingVersion", value).apply()

    var pendingNotes: String
        get() = prefs.getString("pendingNotes", "") ?: ""
        set(value) = prefs.edit().putString("pendingNotes", value).apply()

    fun clearPendingUpdate() {
        prefs.edit().remove("pendingVersion").remove("pendingNotes").apply()
    }
}
