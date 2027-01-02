package com.atlify.skriv

import com.atlify.heim.HomeAccessActivity
import com.atlify.skriv.ffi.phoneHome
import java.io.File

class HomeAccess : HomeAccessActivity() {
    override fun dark(systemDark: Boolean): Boolean =
        com.atlify.skriv.ui.SkrivAppearance.fromKey(
            SkrivApp.instance.prefs.getString(SkrivApp.KEY_APPEARANCE, null)
        ).resolveDark(systemDark)

    override fun phone(action: String, input: String): String =
        phoneHome(File(filesDir, "skriv-sync").absolutePath, action, input)
}
