package com.atlify.skriv

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.atlify.heim.HomeAccessActivity
import com.mudita.mmd.components.text.TextMMD
import java.io.File

internal data class HeimState(
    val device: String = "",
    val enabled: Boolean = false,
    val status: String = "Off",
    val more: Boolean = false,
    val busy: Boolean = false,
)

@Composable
internal fun HeimScreen(running: Boolean, preview: Boolean = false, onBack: () -> Unit) {
    val context = androidx.compose.ui.platform.LocalContext.current
    val state = if (preview) HeimState() else SkrivSyncService.homeState.collectAsState().value
    var linked by remember { mutableStateOf(File(context.filesDir, "skriv-sync/heim/membership.json").isFile) }
    var notice by remember { mutableStateOf("") }
    fun action(name: String, uri: android.net.Uri? = null) {
        notice = ""
        if (running && !preview) SkrivSyncService.home(name, uri)
    }
    val access = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) {
        if (it.resultCode == android.app.Activity.RESULT_OK) {
            linked = true
            action("load")
        }
    }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) action("import", uri)
    }
    LaunchedEffect(running) { if (running) action("load") }
    com.atlify.skriv.ui.SkrivScreen(title = "Heim", onBack = onBack) {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
            TextMMD("Paired devices sync directly. Heim holds encrypted drafts so you can catch up later. Messages and attachments still need a direct connection.", modifier = Modifier.padding(16.dp), style = MaterialTheme.typography.bodyLarge)
            when {
                preview -> TextMMD("Setup is unavailable in demo mode", modifier = Modifier.padding(16.dp))
                state.busy -> TextMMD(state.status, modifier = Modifier.padding(16.dp))
                else -> {
                    if (notice.isNotEmpty() || state.status != "Off") {
                        TextMMD(notice.ifEmpty { state.status }, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
                    }
                    if (state.device.isEmpty() && !linked) {
                        if (HomeAccessActivity.hasPeer(context)) {
                            com.atlify.skriv.ui.NavRow(title = "Connect to Heim", detail = "Approve Skriv on this phone", onClick = {
                                access.launch(android.content.Intent(context, HomeAccess::class.java).setAction("link"))
                            })
                        } else TextMMD("Install a matching version of Heim to connect. Direct sync works on its own.", modifier = Modifier.padding(16.dp))
                        if (running) com.atlify.skriv.ui.NavRow(title = "Import setup file", detail = "For an earlier Heim node", onClick = {
                            runCatching { picker.launch(arrayOf("*/*")) }.onFailure { notice = "No document picker available" }
                        })
                    } else if (running) {
                        com.atlify.skriv.ui.NavRow(title = if (state.enabled) "Pause sync" else "Enable sync", detail = "For paired conversations",
                            onClick = { action(if (state.enabled) "pause" else "enable") })
                        if (state.enabled) com.atlify.skriv.ui.NavRow(title = "Sync now", onClick = { action("sync") })
                        if (state.device.isNotEmpty()) Column(Modifier.padding(16.dp)) {
                            TextMMD("This installation")
                            SelectionContainer { TextMMD(state.device, style = MaterialTheme.typography.bodyMedium) }
                        }
                    }
                    if (!running) {
                        if (linked) TextMMD("Connected to Heim · Desktop Sync is off", modifier = Modifier.padding(16.dp))
                        TextMMD("Pair with your desktop once. Start Desktop Sync on this phone to sync drafts, even while your computer is offline.", modifier = Modifier.padding(16.dp))
                    }
                }
            }
        }
    }
}
