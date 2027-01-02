package com.atlify.skriv

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.core.view.WindowInsetsControllerCompat
import com.atlify.skriv.ui.ChatScreen
import com.atlify.skriv.ui.ConversationListScreen
import com.atlify.skriv.ui.DesktopSyncScreen
import com.atlify.skriv.ui.NewMessageScreen
import com.atlify.skriv.ui.SearchScreen
import com.atlify.skriv.ui.SettingsScreen
import com.atlify.skriv.ui.SkrivAppearance
import com.atlify.skriv.ui.SkrivTheme
import com.atlify.skriv.ui.ThreadDetailsScreen
import com.atlify.skriv.ui.UiAttachment
import com.atlify.skriv.ui.UiContact
import com.atlify.skriv.ui.UiMessage
import com.atlify.skriv.ui.UiMessageStatus
import com.atlify.skriv.ui.UiPairedPeer
import com.atlify.skriv.ui.UiReaction
import com.atlify.skriv.ui.UiSearchHit
import com.atlify.skriv.ui.UiSettings
import com.atlify.skriv.ui.UiSyncState
import com.atlify.skriv.ui.UiThread

/**
 * Interactive sample-data UI showcase (`--es screen list|chat|group|new|details|search|settings|sync|heim`,
 * `--ez dark true` or `--es theme dark|light|system`)
 * for verifying E Ink layout and navigation without touching real SMS/MMS.
 */
class DemoActivity : ComponentActivity() {
    private var activeScreen by mutableStateOf("list")
    private var demoDraft by mutableStateOf("")
    private var demoSent by mutableStateOf("")
    private var demoAppearance by mutableStateOf(SkrivAppearance.SYSTEM)
    private var demoDarkOverride by mutableStateOf<Boolean?>(null)

    private fun applyThemeIntent(intent: Intent?) {
        if (intent == null) return
        if (intent.hasExtra("dark")) {
            demoDarkOverride = intent.getBooleanExtra("dark", false)
        }
        intent.getStringExtra("theme")?.let { raw ->
            demoAppearance = SkrivAppearance.fromKey(raw)
            demoDarkOverride = when (demoAppearance) {
                SkrivAppearance.DARK -> true
                SkrivAppearance.LIGHT -> false
                SkrivAppearance.SYSTEM -> null
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        activeScreen = intent.getStringExtra("screen") ?: activeScreen
        applyThemeIntent(intent)
        if (intent.hasExtra("draft")) {
            demoDraft = intent.getStringExtra("draft") ?: ""
        }
        if (intent.hasExtra("sent")) {
            demoSent = intent.getStringExtra("sent") ?: ""
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setShowWhenLocked(true)
        setTurnScreenOn(true)
        window.addFlags(android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        activeScreen = intent.getStringExtra("screen") ?: "list"
        applyThemeIntent(intent)
        demoDraft = intent.getStringExtra("draft") ?: ""
        demoSent = intent.getStringExtra("sent") ?: ""

        val sampleContacts = listOf(
            UiContact("Maya Lin", "(555) 111-2222", "+15551112222"),
            UiContact("Sam Chen", "(555) 333-4444", "+15553334444"),
            UiContact("Jordan Patel", "(555) 777-8888", "+15557778888"),
            UiContact("Alex Rivera", "(555) 999-0000", "+15559990000"),
        )
        val sampleThreads = listOf(
            UiThread(1, listOf("+15551112222"), "Maya Lin", "Trailhead is clear, bringing coffee", "14:22", 1_700_000_000_000, 2, false, pinned = true),
            UiThread(2, listOf("+15553334444", "+15557778888"), "Cabin Weekend", "Sam: Grabbed firewood on the way up", "11:05", 1_699_990_000_000, 0, true),
            UiThread(3, listOf("+15559990000"), "Alex Rivera", "Got it, thanks!", "Mon", 1_699_900_000_000, 0, false),
            UiThread(4, listOf("+15554445555"), "Elena Park", "See you Thursday at 6", "Sun", 1_699_800_000_000, 0, false, muted = true),
        )
        val baseChat = listOf(
            UiMessage("sms:1", 1, "+15551112222", "Maya Lin", "Are we still on for 7am tomorrow?", "14:18", "Today", 1_700_000_000_000, true, false, UiMessageStatus.Received),
            UiMessage("sms:2", 1, "", null, "Yes! Packing the thermos and Kompakt now.", "14:20", "Today", 1_700_000_060_000, false, false, UiMessageStatus.Delivered),
            UiMessage(
                "sms:2b", 1, "", null, "Grabbed extra mugs too — see you at the gate.", "14:20", "Today", 1_700_000_090_000, false, false, UiMessageStatus.Delivered,
                reactions = listOf(UiReaction("❤️", 1, false, listOf("Maya Lin"))),
            ),
            UiMessage(
                "sms:3", 1, "+15551112222", "Maya Lin", "Trailhead is clear, bringing coffee", "14:22", "Today", 1_700_000_240_000, true, false, UiMessageStatus.Received,
                reactions = listOf(UiReaction("👍", 1, true, listOf("You"))),
            ),
        )
        val sampleGroup = listOf(
            UiMessage(
                "mms:10", 2, "+15553334444", "Sam Chen", "Grabbed firewood on the way up", "11:02", "Today", 1_699_989_000_000, true, true, UiMessageStatus.Received,
                reactions = listOf(UiReaction("🔥", 2, true, listOf("You", "Jordan Patel"))),
            ),
            UiMessage("mms:11", 2, "+15557778888", "Jordan Patel", "Awesome — see you both around 6!", "11:05", "Today", 1_699_990_000_000, true, true, UiMessageStatus.Received),
            UiMessage("mms:12", 2, "", null, "Leaving now, ETA 45 min.", "11:07", "Today", 1_699_990_120_000, false, true, UiMessageStatus.Delivered),
        )

        setContent {
            val isDark = demoDarkOverride ?: demoAppearance.resolveDark(isSystemInDarkTheme())
            LaunchedEffect(isDark) {
                val barColor = if (isDark) Color.Black.toArgb() else Color.White.toArgb()
                @Suppress("DEPRECATION")
                window.statusBarColor = barColor
                @Suppress("DEPRECATION")
                window.navigationBarColor = barColor
                val ctrl = WindowInsetsControllerCompat(window, window.decorView)
                ctrl.isAppearanceLightStatusBars = !isDark
                ctrl.isAppearanceLightNavigationBars = !isDark
            }
            val sampleChat = if (demoSent.isNotEmpty()) {
                baseChat + UiMessage("sms:4", 1, "", null, demoSent, "14:23", "Today", 1_700_000_300_000, false, false, UiMessageStatus.Delivered)
            } else {
                baseChat
            }
            SkrivTheme(appearance = demoAppearance, darkOverride = demoDarkOverride) {
                when (activeScreen) {
                        "chat" -> ChatScreen(
                            thread = sampleThreads[0],
                            messages = sampleChat,
                            draft = demoDraft,
                            onDraftChange = { demoDraft = it },
                            loadAttachmentBytes = { null },
                            onBack = { activeScreen = "list" },
                            onOpenDetails = { activeScreen = "details" },
                            onPickPhoto = {},
                            onSend = { text ->
                                if (text.isNotBlank()) {
                                    demoSent = text.trim()
                                    demoDraft = ""
                                }
                            },
                            onOpenPhoto = {},
                            onMessage = {},
                        )
                        "group" -> ChatScreen(
                            thread = sampleThreads[1],
                            messages = sampleGroup,
                            loadAttachmentBytes = { null },
                            onBack = { activeScreen = "list" },
                            onOpenDetails = { activeScreen = "details" },
                            onPickPhoto = {},
                            onSend = {},
                            onOpenPhoto = {},
                            onMessage = {},
                        )
                        "new" -> NewMessageScreen(
                            contacts = sampleContacts,
                            onBack = { activeScreen = "list" },
                            onStartConversation = { activeScreen = "chat" },
                        )
                        "details" -> ThreadDetailsScreen(
                            thread = sampleThreads[1],
                            onBack = { activeScreen = "group" },
                            onTogglePin = {},
                            onToggleMute = {},
                            onToggleArchive = {},
                            onDeleteThread = { activeScreen = "list" },
                        )
                        "search" -> SearchScreen(
                            threads = sampleThreads,
                            onBack = { activeScreen = "list" },
                            onSearch = { q ->
                                sampleChat
                                    .filter { it.body.contains(q, ignoreCase = true) }
                                    .map { UiSearchHit(it.id, it.threadId, "Maya Lin", it.body, it.timeLabel) }
                            },
                            onOpenThread = { activeScreen = "chat" },
                        )
                        "heim" -> HeimScreen(running = true, preview = true) { activeScreen = "settings" }
                        "sync" -> DesktopSyncScreen(
                            state = UiSyncState(
                                enabled = true,
                                running = true,
                                endpointId = "ae58ff8833241ac82d6ff7611046ed67",
                                connectedCount = 1,
                                directPeers = 1,
                                directOnly = false,
                                pairingTicket = "skriv-pair:demo7ticket8for9layout0check1only",
                                pairingSecondsLeft = 142,
                                peers = listOf(UiPairedPeer("be71cc9011223344", "Workstation", "14:22")),
                            ),
                            onBack = { activeScreen = "settings" },
                            onToggleSync = {},
                            onBeginPairing = {},
                            onCancelPairing = {},
                            onRevokePeer = {},
                        )
                        "settings" -> SettingsScreen(
                            settings = UiSettings(
                                isDefaultSmsApp = true,
                                desktopSyncEnabled = true,
                                desktopConnectedCount = 1,
                                notificationsEnabled = true,
                                appearanceLabel = demoAppearance.label,
                                versionLabel = BuildConfig.VERSION_NAME,
                                duraSpeedPresent = true,
                                duraSpeedAllowed = true,
                            ),
                            onBack = { activeScreen = "list" },
                            onRequestDefaultSms = {},
                            onOpenDesktopSync = { activeScreen = "sync" },
                            onHome = { activeScreen = "heim" },
                            onToggleNotifications = {},
                            onCycleAppearance = {
                                demoAppearance = demoAppearance.next()
                                demoDarkOverride = null
                            },
                            onSelectSim = {},
                        )
                        else -> ConversationListScreen(
                            threads = sampleThreads,
                            archivedCount = 1,
                            desktopConnectedCount = 1,
                            isDefaultSmsApp = true,
                            onRequestDefaultSms = {},
                            onOpenThread = { t -> activeScreen = if (t.isGroup) "group" else "chat" },
                            onNewMessage = { activeScreen = "new" },
                            onOpenSearch = { activeScreen = "search" },
                            onOpenSettings = { activeScreen = "settings" },
                        )
                    }
                }
        }
    }
}
