package com.kongeskog.skriv

import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.text.format.DateUtils

/**
 * Detection, guidance, and force-stop recovery for MediaTek DuraSpeed.
 *
 * On devices that ship DuraSpeed, non-allowlisted SMS apps can be force-stopped
 * shortly after the screen locks, causing incoming SMS broadcasts to be skipped
 * until the app is explicitly switched ON in DuraSpeed's allow-list.
 */
object DuraSpeedHelper {

    private const val DURASPEED_PACKAGE = "com.mediatek.duraspeed"
    private const val KEY_ALLOWED = "duraspeed_allowed"
    private const val KEY_LAST_STOP_WARNED_MS = "duraspeed_last_stop_warned_ms"

    /** True when the DuraSpeed package is installed on this device. */
    fun isPresent(context: Context): Boolean = runCatching {
        context.packageManager.getApplicationInfo(DURASPEED_PACKAGE, 0)
        true
    }.getOrDefault(false)

    /** Reads DuraSpeed's global enabled switch when readable; null if unavailable. */
    fun isEnabled(context: Context): Boolean? = runCatching {
        val cr = context.contentResolver
        val raw = Settings.Global.getString(cr, "setting.duraspeed.enabled")
            ?: Settings.System.getString(cr, "setting.duraspeed.enabled")
        raw?.let { it != "0" }
    }.getOrNull()

    fun isMarkedAllowed(prefs: SharedPreferences): Boolean =
        prefs.getBoolean(KEY_ALLOWED, false)

    fun setMarkedAllowed(prefs: SharedPreferences, allowed: Boolean) {
        prefs.edit().putBoolean(KEY_ALLOWED, allowed).apply()
    }

    /**
     * Checks Android 11+ process exit history for a new system force-stop recorded after
     * the last warned timestamp. Returns a human-readable time string if a new DuraSpeed
     * kill was detected (and resets the "allowed" flag so the user is prompted to re-check).
     */
    fun detectNewForceStopLabel(context: Context, prefs: SharedPreferences): String? {
        if (!isPresent(context)) return null
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return null
        val afterMs = prefs.getLong(KEY_LAST_STOP_WARNED_MS, 0L)
        val am = context.getSystemService(ActivityManager::class.java) ?: return null
        val stoppedAt = runCatching {
            am.getHistoricalProcessExitReasons(context.packageName, 0, 0)
        }.getOrDefault(emptyList())
            .filter {
                it.reason == ApplicationExitInfo.REASON_USER_REQUESTED &&
                    it.description?.contains("due to from pid") == true &&
                    it.timestamp > afterMs
            }
            .maxOfOrNull { it.timestamp }
            ?: return null

        prefs.edit().putLong(KEY_LAST_STOP_WARNED_MS, stoppedAt).apply()
        if (isEnabled(context) == false) return null

        // If DuraSpeed stopped Skriv, it is not actually on the allow-list.
        setMarkedAllowed(prefs, false)
        val flags = if (DateUtils.isToday(stoppedAt)) {
            DateUtils.FORMAT_SHOW_TIME
        } else {
            DateUtils.FORMAT_SHOW_TIME or DateUtils.FORMAT_SHOW_WEEKDAY
        }
        return DateUtils.formatDateTime(context, stoppedAt, flags)
    }

    /**
     * Opens DuraSpeed's App info screen, whose "Open" button reaches DuraSpeed's allow-list
     * even when system Settings has no menu entry for DuraSpeed.
     */
    fun openDuraSpeedAppInfo(context: Context) {
        val intent = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS).apply {
            data = Uri.parse("package:$DURASPEED_PACKAGE")
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        runCatching { context.startActivity(intent) }.onFailure {
            runCatching {
                context.startActivity(
                    Intent(Settings.ACTION_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                )
            }
        }
    }
}
