package com.xiaofengxfc.xfaccelerator

import android.content.Context

class AppPrefs(context: Context) {
    private val prefs = context.getSharedPreferences("xf_settings", Context.MODE_PRIVATE)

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
