package com.atlify.skriv

import android.Manifest
import android.app.role.RoleManager
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentUris
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.MediaStore
import android.provider.Settings
import android.util.LruCache
import android.util.Size
import android.widget.Toast
import java.io.File
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.toArgb
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import androidx.core.view.WindowInsetsControllerCompat
import com.atlify.skriv.ffi.FfiInlineAttachment
import com.atlify.skriv.ffi.FfiReactionInput
import com.atlify.skriv.ffi.FfiThreadFlags
import com.atlify.skriv.ffi.foldSmsReactions
import com.atlify.skriv.ffi.formatSmsReaction
import com.atlify.skriv.ui.ChatActionsScreen
import com.atlify.skriv.ui.ChatScreen
import com.atlify.skriv.ui.ConversationListScreen
import com.atlify.skriv.ui.DesktopSyncScreen
import com.atlify.skriv.ui.MessageActionsScreen
import com.atlify.skriv.ui.NewMessageScreen
import com.atlify.skriv.ui.DuraSpeedScreen
import com.atlify.skriv.ui.PhotoPickerScreen
import com.atlify.skriv.ui.PhotoViewerScreen
import com.atlify.skriv.ui.ScanDesktopQrScreen
import com.atlify.skriv.ui.SearchScreen
import com.atlify.skriv.ui.SettingsScreen
import com.atlify.skriv.ui.SkrivAppearance
import com.atlify.skriv.ui.SkrivTheme
import com.atlify.skriv.ui.ThreadDetailsScreen
import com.atlify.skriv.ui.UiAttachment
import com.atlify.skriv.ui.UiContact
import com.atlify.skriv.ui.UiDraftAttachment
import com.atlify.skriv.ui.UiGalleryPhoto
import com.atlify.skriv.ui.UiMessage
import com.atlify.skriv.ui.UiMessageStatus
import com.atlify.skriv.ui.UiReaction
import com.atlify.skriv.ui.UiSettings
import com.atlify.skriv.ui.UiThread
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private sealed interface Route {
    data object List : Route
    data object Archived : Route
    data class Chat(val threadId: Long) : Route
    data class ChatActions(val threadId: Long) : Route
    data class MessageActions(val threadId: Long, val msg: UiMessage) : Route
    data object NewMessage : Route
    data class Details(val threadId: Long) : Route
    data object Search : Route
    data object Settings : Route
    data class DuraSpeed(val stoppedAtLabel: String? = null) : Route
    data object Heim : Route
    data object DesktopSync : Route
    data object ScanQr : Route
    data class Photo(val attachment: UiAttachment) : Route
    data class DraftPhoto(val attachment: UiDraftAttachment) : Route
    data class PhotoPicker(val threadId: Long) : Route
}

class MainActivity : ComponentActivity() {
    private var photoPickerThreadId: Long? = null
    private var defaultSmsTick by mutableIntStateOf(0)
    private var openScannerRequested by mutableStateOf(false)
    private var openPhotoPickerThreadId by mutableStateOf<Long?>(null)
    private var pendingNotifThreadId by mutableStateOf<Long?>(null)
    private var pendingDuraSpeedStoppedAt by mutableStateOf<String?>(null)
    private var returnedFromDuraSpeed by mutableStateOf(false)
    private var openedDuraSpeedExternal = false
    private var activityResumed by mutableStateOf(false)
    private var intentDarkOverride by mutableStateOf<Boolean?>(null)
    private val galleryThumbCache = LruCache<Long, ImageBitmap>(120)

    private fun readDarkOverride(intent: Intent?): Boolean? {
        if (intent == null) return null
        if (intent.hasExtra("dark")) return intent.getBooleanExtra("dark", false)
        return when (intent.getStringExtra("theme")?.lowercase()) {
            "dark" -> true
            "light" -> false
            else -> null
        }
    }

    private val defaultSmsLauncher = registerForActivityResult(
        ActivityResultContracts.StartActivityForResult(),
    ) {
        defaultSmsTick += 1
        SkrivSyncService.uiRefreshTick.value += 1
    }

    private val permLauncher = registerForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) {
        defaultSmsTick += 1
        SkrivSyncService.uiRefreshTick.value += 1
        SkrivSyncService.notifyTelephonyChanged()
    }

    private val cameraPermLauncher = registerForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { granted ->
        if (granted) {
            openScannerRequested = true
        } else {
            Toast.makeText(this, "Camera permission required to scan desktop QR", Toast.LENGTH_SHORT).show()
        }
    }

    private val fallbackPhotoPicker = registerForActivityResult(
        ActivityResultContracts.GetContent(),
    ) { uri ->
        handlePickedPhotoUri(uri)
    }

    private fun handlePickedPhotoUri(uri: Uri?) {
        val tid = photoPickerThreadId
        photoPickerThreadId = null
        if (uri == null || tid == null) return
        Thread {
            val att = readPickedPhoto(uri) ?: return@Thread
            SkrivSyncService.addDraftAttachment(
                threadId = tid,
                mimeType = att.mimeType,
                filename = att.filename ?: "photo.jpg",
                data = att.data,
            )
        }.start()
    }

    private val photoPermLauncher = registerForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { granted ->
        val tid = photoPickerThreadId
        if (granted && tid != null) {
            openPhotoPickerThreadId = tid
        } else {
            runCatching { fallbackPhotoPicker.launch("image/*") }
        }
    }

    private fun photoReadPermission(): String =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            Manifest.permission.READ_MEDIA_IMAGES
        } else {
            Manifest.permission.READ_EXTERNAL_STORAGE
        }

    private fun launchPhotoPicker(threadId: Long) {
        photoPickerThreadId = threadId
        val permission = photoReadPermission()
        if (ContextCompat.checkSelfPermission(this, permission) == PackageManager.PERMISSION_GRANTED) {
            openPhotoPickerThreadId = threadId
        } else {
            photoPermLauncher.launch(permission)
        }
    }

    private fun loadDevicePhotos(limit: Int = 500): List<UiGalleryPhoto> {
        val out = ArrayList<UiGalleryPhoto>()
        val projection = arrayOf(
            MediaStore.Images.Media._ID,
            MediaStore.Images.Media.DISPLAY_NAME,
            MediaStore.Images.Media.MIME_TYPE,
        )
        runCatching {
            contentResolver.query(
                MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
                projection,
                null,
                null,
                "${MediaStore.Images.Media.DATE_ADDED} DESC",
            )?.use { c ->
                val idCol = c.getColumnIndexOrThrow(MediaStore.Images.Media._ID)
                val nameCol = c.getColumnIndex(MediaStore.Images.Media.DISPLAY_NAME)
                val mimeCol = c.getColumnIndex(MediaStore.Images.Media.MIME_TYPE)
                while (c.moveToNext() && out.size < limit) {
                    val id = c.getLong(idCol)
                    val uri = ContentUris.withAppendedId(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, id)
                    val name = if (nameCol >= 0) c.getString(nameCol).orEmpty().ifBlank { "photo.jpg" } else "photo.jpg"
                    val mime = if (mimeCol >= 0) c.getString(mimeCol).orEmpty().ifBlank { "image/jpeg" } else "image/jpeg"
                    out.add(UiGalleryPhoto(id, uri.toString(), name, mime))
                }
            }
        }
        return out
    }

    private fun loadPhotoThumbnail(photo: UiGalleryPhoto): ImageBitmap? {
        galleryThumbCache.get(photo.id)?.let { return it }
        val uri = Uri.parse(photo.uriString)
        val bmp = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            runCatching { contentResolver.loadThumbnail(uri, Size(240, 240), null) }.getOrNull()
        } else {
            null
        } ?: runCatching {
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            contentResolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, bounds) }
            var sample = 1
            while (maxOf(bounds.outWidth, bounds.outHeight) / (sample * 2) >= 240) sample *= 2
            contentResolver.openInputStream(uri)?.use {
                BitmapFactory.decodeStream(it, null, BitmapFactory.Options().apply { inSampleSize = sample })
            }
        }.getOrNull()
        val img = bmp?.asImageBitmap()
        if (img != null) {
            galleryThumbCache.put(photo.id, img)
        }
        return img
    }

    private fun readPickedPhoto(uri: Uri): FfiInlineAttachment? {
        val bytes = when (uri.scheme) {
            "file", null -> uri.path?.let { runCatching { File(it).readBytes() }.getOrNull() }
            else -> runCatching { contentResolver.openInputStream(uri)?.use { it.readBytes() } }.getOrNull()
        } ?: return null
        val name = uri.lastPathSegment?.substringAfterLast('/')?.ifBlank { "photo.jpg" } ?: "photo.jpg"
        val mime = contentResolver.getType(uri) ?: when (name.substringAfterLast('.', "").lowercase()) {
            "png" -> "image/png"
            "gif" -> "image/gif"
            "webp" -> "image/webp"
            else -> "image/jpeg"
        }
        return FfiInlineAttachment(mime, name, bytes)
    }

    override fun onResume() {
        super.onResume()
        activityResumed = true
        defaultSmsTick += 1
        if (openedDuraSpeedExternal) {
            openedDuraSpeedExternal = false
            returnedFromDuraSpeed = true
        }
        val repo = SkrivApp.instance.repo
        val prefs = SkrivApp.instance.prefs
        if (repo.isDefaultSmsApp()) {
            DuraSpeedHelper.detectNewForceStopLabel(this, prefs)?.let { whenLabel ->
                pendingDuraSpeedStoppedAt = whenLabel
            }
        }
    }

    override fun onPause() {
        activityResumed = false
        SkrivApp.activeForegroundThreadId = null
        super.onPause()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        readDarkOverride(intent)?.let { intentDarkOverride = it }
        extractInitialThread(intent)?.let { tid ->
            pendingNotifThreadId = tid
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        intentDarkOverride = readDarkOverride(intent)
        requestMissingPermissions()
        if (SkrivApp.instance.prefs.getBoolean(SkrivApp.KEY_SYNC_ENABLED, false)) {
            runCatching { startForegroundService(Intent(this, SkrivSyncService::class.java)) }
        }

        val initialThreadId = extractInitialThread(intent)

        setContent {
            val prefs = SkrivApp.instance.prefs
            var appearance by remember {
                mutableStateOf(SkrivAppearance.fromKey(prefs.getString(SkrivApp.KEY_APPEARANCE, null)))
            }
            val isDark = intentDarkOverride ?: appearance.resolveDark(isSystemInDarkTheme())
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
            SkrivTheme(appearance = appearance, darkOverride = intentDarkOverride) {
                    val repo = SkrivApp.instance.repo
                    val syncState by SkrivSyncService.syncStateFlow.collectAsState()
                    val refreshTick by SkrivSyncService.uiRefreshTick.collectAsState()
                    val drafts by SkrivSyncService.draftsFlow.collectAsState()
                    val draftAttachments by SkrivSyncService.draftAttachmentsFlow.collectAsState()

                    var backStack by remember {
                        mutableStateOf<List<Route>>(
                            if (initialThreadId != null) {
                                listOf(Route.List, Route.Chat(initialThreadId))
                            } else {
                                listOf(Route.List)
                            },
                        )
                    }
                    var threads by remember { mutableStateOf<List<UiThread>>(emptyList()) }
                    var contacts by remember { mutableStateOf<List<UiContact>>(emptyList()) }
                    var activeMessages by remember { mutableStateOf<List<UiMessage>>(emptyList()) }
                    var activeMessagesThreadId by remember { mutableStateOf<Long?>(null) }
                    var isDefaultSmsApp by remember { mutableStateOf(repo.isDefaultSmsApp()) }
                    var defaultBannerDismissed by remember { mutableStateOf(false) }
                    var notificationsEnabled by remember { mutableStateOf(prefs.getBoolean(SkrivApp.KEY_NOTIFICATIONS, true)) }
                    var duraSpeedAllowed by remember { mutableStateOf(DuraSpeedHelper.isMarkedAllowed(prefs)) }
                    val duraSpeedPresent = remember { DuraSpeedHelper.isPresent(this@MainActivity) }
                    var selectedSimId by remember { mutableStateOf(prefs.getInt(SkrivApp.KEY_SIM_ID, -1)) }
                    val inboxListState = rememberLazyListState()
                    val chatListStates = remember { mutableMapOf<Long, LazyListState>() }

                    val current = backStack.last()
                    fun push(r: Route) { backStack = backStack + r }
                    fun pop() { if (backStack.size > 1) backStack = backStack.dropLast(1) }

                    BackHandler(enabled = backStack.size > 1) { pop() }

                    LaunchedEffect(openScannerRequested) {
                        if (openScannerRequested) {
                            openScannerRequested = false
                            if (backStack.lastOrNull() != Route.ScanQr) push(Route.ScanQr)
                        }
                    }

                    LaunchedEffect(openPhotoPickerThreadId) {
                        val tid = openPhotoPickerThreadId
                        if (tid != null) {
                            openPhotoPickerThreadId = null
                            if (backStack.lastOrNull() != Route.PhotoPicker(tid)) {
                                push(Route.PhotoPicker(tid))
                            }
                        }
                    }

                    LaunchedEffect(pendingNotifThreadId) {
                        val tid = pendingNotifThreadId
                        if (tid != null) {
                            pendingNotifThreadId = null
                            backStack = listOf(Route.List, Route.Chat(tid))
                        }
                    }

                    LaunchedEffect(pendingDuraSpeedStoppedAt) {
                        val stoppedLabel = pendingDuraSpeedStoppedAt
                        if (stoppedLabel != null) {
                            pendingDuraSpeedStoppedAt = null
                            duraSpeedAllowed = false
                            if (backStack.lastOrNull() !is Route.DuraSpeed) {
                                push(Route.DuraSpeed(stoppedLabel))
                            }
                        }
                    }

                    LaunchedEffect(refreshTick, defaultSmsTick) {
                        isDefaultSmsApp = repo.isDefaultSmsApp()
                        threads = withContext(Dispatchers.IO) { repo.loadThreads() }
                        contacts = withContext(Dispatchers.IO) { repo.loadContacts() }
                    }

                    val activeThreadId = backStack.lastOrNull { it is Route.Chat }
                        ?.let { (it as Route.Chat).threadId }
                        ?: (current as? Route.Details)?.threadId

                    LaunchedEffect(activeThreadId, activityResumed) {
                        SkrivApp.activeForegroundThreadId = if (activityResumed) activeThreadId else null
                    }

                    val threadMessageCache = remember { LruCache<Long, List<UiMessage>>(24) }
                    val optimisticBlobs = remember { java.util.concurrent.ConcurrentHashMap<String, ByteArray>() }

                    LaunchedEffect(activeThreadId, refreshTick) {
                        if (activeThreadId != null) {
                            SkrivSyncService.loadDraftIntoFlow(activeThreadId)
                            val threadInfo = threads.find { it.id == activeThreadId }
                            val threadUnread = threadInfo?.unreadCount ?: 1
                            if (threadUnread > 0) {
                                launch(Dispatchers.IO) {
                                    repo.markThreadRead(activeThreadId)
                                    SkrivSyncService.notifyThreadRead(activeThreadId, System.currentTimeMillis())
                                }
                            }
                            fun fold(rawMsgs: List<UiMessage>): List<UiMessage> {
                                val byId = rawMsgs.associateBy { it.id }
                                val folded = runCatching {
                                    foldSmsReactions(
                                        rawMsgs.map {
                                            FfiReactionInput(
                                                id = it.id,
                                                sender = it.senderName?.takeIf { n -> n.isNotBlank() } ?: it.sender,
                                                incoming = it.incoming,
                                                body = it.body,
                                                hasAttachments = it.attachments.isNotEmpty(),
                                            )
                                        },
                                    )
                                }.getOrNull()
                                return if (folded != null) {
                                    folded.mapNotNull { fm ->
                                        byId[fm.id]?.copy(
                                            reactions = fm.reactions.map { r ->
                                                UiReaction(r.emoji, r.count, r.reactedByMe, r.senders)
                                            },
                                        )
                                    }
                                } else {
                                    rawMsgs
                                }
                            }

                            val isGroupHint = threadInfo?.isGroup
                            val singleRecipient = if (isGroupHint == false) threadInfo.recipients.firstOrNull() else null

                            // Stage 1: instant first paint with newest 60 messages
                            val initialRaw = withContext(Dispatchers.IO) {
                                repo.loadMessages(
                                    threadId = activeThreadId,
                                    limit = 60,
                                    isGroupHint = isGroupHint,
                                    singleRecipientHint = singleRecipient,
                                )
                            }
                            val initialFolded = withContext(Dispatchers.Default) { fold(initialRaw) }
                            threadMessageCache.put(activeThreadId, initialFolded)
                            activeMessages = initialFolded
                            activeMessagesThreadId = activeThreadId

                            // Stage 2: expand deeper history asynchronously without blocking UI
                            if (initialRaw.size >= 55) {
                                val fullRaw = withContext(Dispatchers.IO) {
                                    repo.loadMessages(
                                        threadId = activeThreadId,
                                        limit = 250,
                                        isGroupHint = isGroupHint,
                                        singleRecipientHint = singleRecipient,
                                    )
                                }
                                if (fullRaw.size > initialRaw.size) {
                                    val fullFolded = withContext(Dispatchers.Default) { fold(fullRaw) }
                                    threadMessageCache.put(activeThreadId, fullFolded)
                                    activeMessages = fullFolded
                                    activeMessagesThreadId = activeThreadId
                                }
                            }
                        }
                    }

                    LaunchedEffect(threads.size, syncState.running) {
                        if (threads.isNotEmpty() && syncState.running) {
                            SkrivSyncService.loadAllDrafts(threads.map { it.id })
                        }
                    }

                    val activeThreads = remember(threads) { threads.filter { !it.archived } }
                    val archivedThreads = remember(threads) { threads.filter { it.archived } }

                    when (val route = current) {
                        is Route.List -> ConversationListScreen(
                            threads = activeThreads,
                            drafts = drafts,
                            draftAttachments = draftAttachments,
                            archivedCount = archivedThreads.size,
                            desktopConnectedCount = syncState.connectedCount,
                            isDefaultSmsApp = isDefaultSmsApp || defaultBannerDismissed,
                            onRequestDefaultSms = { requestDefaultSmsRole() },
                            onDismissDefaultBanner = { defaultBannerDismissed = true },
                            onOpenThread = { push(Route.Chat(it.id)) },
                            onNewMessage = { push(Route.NewMessage) },
                            onOpenSearch = { push(Route.Search) },
                            onOpenSettings = { push(Route.Settings) },
                            onOpenArchived = { push(Route.Archived) },
                            listState = inboxListState,
                            onLongPressThread = { push(Route.ChatActions(it.id)) },
                        )
                        is Route.Archived -> ConversationListScreen(
                            threads = archivedThreads,
                            drafts = drafts,
                            draftAttachments = draftAttachments,
                            onOpenThread = { push(Route.Chat(it.id)) },
                            onBack = { pop() },
                            onLongPressThread = { push(Route.ChatActions(it.id)) },
                        )
                        is Route.ChatActions -> {
                            val thread = threads.find { it.id == route.threadId }
                            if (thread != null) {
                                ChatActionsScreen(
                                    thread = thread,
                                    onBack = { pop() },
                                    onToggleRead = {
                                        val isUnread = thread.unreadCount > 0
                                        val nextUnread = if (isUnread) 0 else 1
                                        // Optimistically update list on Frame 0 so unread circle snaps in immediately
                                        threads = threads.map {
                                            if (it.id == thread.id) it.copy(unreadCount = nextUnread) else it
                                        }
                                        Thread {
                                            if (isUnread) {
                                                repo.markThreadRead(thread.id)
                                                SkrivSyncService.notifyThreadRead(thread.id, System.currentTimeMillis())
                                            } else {
                                                repo.markThreadUnread(thread.id)
                                            }
                                            SkrivSyncService.notifyTelephonyChanged()
                                        }.start()
                                        pop()
                                    },
                                    onTogglePin = {
                                        updateFlags(thread.id, pinned = !thread.pinned)
                                        pop()
                                    },
                                    onToggleMute = {
                                        updateFlags(thread.id, muted = !thread.muted)
                                        pop()
                                    },
                                    onToggleArchive = {
                                        updateFlags(thread.id, archived = !thread.archived)
                                        pop()
                                    },
                                    onDelete = {
                                        Thread {
                                            repo.deleteThread(thread.id)
                                            SkrivSyncService.notifyThreadDeleted(thread.id)
                                            SkrivSyncService.notifyTelephonyChanged()
                                        }.start()
                                        pop()
                                    },
                                )
                            } else {
                                pop()
                            }
                        }
                        is Route.MessageActions -> {
                            var photoSaved by remember(route.msg.id) { mutableStateOf(false) }
                            val thread = threads.find { it.id == route.threadId }
                            MessageActionsScreen(
                                message = route.msg,
                                onBack = { pop() },
                                onReact = if (thread != null) {
                                    { emoji ->
                                        val already = route.msg.reactions.any { it.byMe && it.emoji == emoji }
                                        if (!already) {
                                            val reactionText = formatSmsReaction(
                                                emoji = emoji,
                                                targetBody = route.msg.body,
                                                isMedia = route.msg.attachments.isNotEmpty(),
                                                remove = false,
                                            )
                                            Thread {
                                                runCatching {
                                                    if (thread.recipients.size > 1) {
                                                        repo.sendMms(thread.recipients, reactionText, emptyList(), selectedSimId)
                                                    } else {
                                                        repo.sendSms(thread.recipients, reactionText, selectedSimId)
                                                    }
                                                    SkrivSyncService.notifyTelephonyChanged()
                                                }
                                            }.start()
                                        }
                                        pop()
                                    }
                                } else {
                                    null
                                },
                                onCopy = {
                                    val cm = getSystemService(ClipboardManager::class.java)
                                    cm?.setPrimaryClip(ClipData.newPlainText("Message", route.msg.body))
                                    Toast.makeText(this, "Copied", Toast.LENGTH_SHORT).show()
                                    pop()
                                },
                                onRetry = if (thread != null) {
                                    {
                                        retryFailedMessage(thread, route.msg, selectedSimId)
                                        pop()
                                    }
                                } else {
                                    null
                                },
                                onSavePhoto = { att ->
                                    Thread {
                                        val ok = repo.savePhotoToPictures(att.partId, att.mimeType, att.filename)
                                        runOnUiThread {
                                            if (ok) {
                                                photoSaved = true
                                                Toast.makeText(this, "Saved to Pictures/Skriv", Toast.LENGTH_SHORT).show()
                                            }
                                        }
                                    }.start()
                                },
                                photoSaved = photoSaved,
                                onDelete = {
                                    Thread {
                                        repo.deleteMessage(route.msg.id)
                                        SkrivSyncService.notifyMessageDeleted(route.msg.id, route.threadId)
                                        SkrivSyncService.notifyTelephonyChanged()
                                    }.start()
                                    pop()
                                },
                            )
                        }
                        is Route.Chat -> {
                            val thread = threads.find { it.id == route.threadId }
                                ?: UiThread(
                                    id = route.threadId,
                                    recipients = emptyList(),
                                    title = "Conversation",
                                    snippet = "",
                                    timeLabel = "",
                                    lastMsgMs = 0L,
                                    unreadCount = 0,
                                    isGroup = false,
                                )
                            val shownMessages = if (activeMessagesThreadId == route.threadId) {
                                activeMessages
                            } else {
                                threadMessageCache.get(route.threadId).orEmpty()
                            }
                            val staged = draftAttachments[thread.id].orEmpty()
                            ChatScreen(
                                thread = thread,
                                messages = shownMessages,
                                draft = drafts[thread.id].orEmpty(),
                                onDraftChange = { newText ->
                                    SkrivSyncService.updateLocalDraft(thread.id, newText)
                                },
                                stagedAttachments = staged,
                                loadDraftAttachmentBytes = { attId ->
                                    SkrivSyncService.readDraftAttachment(attId)?.data
                                },
                                onRemoveStagedAttachment = { attId ->
                                    SkrivSyncService.removeDraftAttachment(thread.id, attId)
                                },
                                onOpenDraftPhoto = { att -> push(Route.DraftPhoto(att)) },
                                loadAttachmentBytes = { partId ->
                                    if (partId.startsWith("opt:")) {
                                        optimisticBlobs[partId]
                                    } else {
                                        repo.readMmsPartBytes(partId)
                                    }
                                },
                                onBack = { pop() },
                                onOpenDetails = { push(Route.Details(thread.id)) },
                                onCall = { phone -> dialNumber(phone) },
                                onPickPhoto = { launchPhotoPicker(thread.id) },
                                onSend = { text ->
                                    val stagedSnapshot = staged.toList()
                                    val nowMs = System.currentTimeMillis()
                                    // Snapshot staged attachment bytes before clearing draft so optimistic
                                    // bubble renders photos on Frame 0 and background MMS send keeps the bytes.
                                    val resolvedAtts = stagedSnapshot.mapNotNull { st ->
                                        SkrivSyncService.readDraftAttachment(st.id)?.let { st to it }
                                    }
                                    val optimisticUiAtts = resolvedAtts.mapIndexed { idx, (st, blob) ->
                                        val optId = "opt:$nowMs:$idx"
                                        optimisticBlobs[optId] = blob.data
                                        UiAttachment(optId, st.mimeType, st.filename, st.sizeBytes)
                                    }
                                    val pendingMsg = UiMessage(
                                        id = "pending:$nowMs",
                                        threadId = thread.id,
                                        sender = "",
                                        senderName = null,
                                        body = text,
                                        timeLabel = PhoneUtils.formatClock(nowMs),
                                        dateLabel = PhoneUtils.formatDateHeader(nowMs),
                                        timestampMs = nowMs,
                                        incoming = false,
                                        isMms = optimisticUiAtts.isNotEmpty() || thread.recipients.size > 1,
                                        status = UiMessageStatus.Sending,
                                        attachments = optimisticUiAtts,
                                    )
                                    val updatedList = shownMessages + pendingMsg
                                    activeMessages = updatedList
                                    activeMessagesThreadId = thread.id
                                    threadMessageCache.put(thread.id, updatedList)
                                    val previewSnippet = when {
                                        text.isNotBlank() -> text
                                        optimisticUiAtts.any { it.mimeType.startsWith("image/") } -> "Photo"
                                        optimisticUiAtts.isNotEmpty() -> "Attachment"
                                        else -> thread.snippet
                                    }
                                    threads = threads.map {
                                        if (it.id == thread.id) {
                                            it.copy(
                                                snippet = previewSnippet,
                                                timeLabel = PhoneUtils.formatShortTime(nowMs),
                                                lastMsgMs = nowMs,
                                                unreadCount = 0,
                                            )
                                        } else {
                                            it
                                        }
                                    }
                                    SkrivSyncService.clearLocalDraft(thread.id)

                                    val sendAtts = resolvedAtts.map { it.second }
                                    Thread {
                                        runCatching {
                                            if (sendAtts.isNotEmpty() || thread.recipients.size > 1) {
                                                repo.sendMms(thread.recipients, text, sendAtts, selectedSimId)
                                            } else {
                                                repo.sendSms(thread.recipients, text, selectedSimId)
                                            }
                                            SkrivSyncService.notifyTelephonyChanged()
                                        }
                                        optimisticUiAtts.forEach { optimisticBlobs.remove(it.partId) }
                                    }.start()
                                },
                                onOpenPhoto = { att ->
                                    if (att.mimeType.startsWith("image/")) {
                                        push(Route.Photo(att))
                                    } else {
                                        openNonImageAttachment(att)
                                    }
                                },
                                onMessage = { msg -> push(Route.MessageActions(thread.id, msg)) },
                                onRetryMessage = { msg ->
                                    retryFailedMessage(thread, msg, selectedSimId)
                                },
                                listState = chatListStates.getOrPut(thread.id) {
                                    LazyListState(firstVisibleItemIndex = 0, firstVisibleItemScrollOffset = 0)
                                },
                            )
                        }
                        is Route.NewMessage -> NewMessageScreen(
                            contacts = contacts,
                            onBack = { pop() },
                            onStartConversation = { recipients ->
                                val tid = repo.getOrCreateThreadId(recipients)
                                backStack = listOf(Route.List, Route.Chat(tid))
                            },
                        )
                        is Route.Details -> {
                            val thread = threads.find { it.id == route.threadId }
                            if (thread != null) {
                                ThreadDetailsScreen(
                                    thread = thread,
                                    onBack = { pop() },
                                    onCall = { phone -> dialNumber(phone) },
                                    onTogglePin = { v -> updateFlags(thread.id, pinned = v) },
                                    onToggleMute = { v -> updateFlags(thread.id, muted = v) },
                                    onToggleArchive = { v -> updateFlags(thread.id, archived = v) },
                                    onDeleteThread = {
                                        Thread {
                                            repo.deleteThread(thread.id)
                                            SkrivSyncService.notifyThreadDeleted(thread.id)
                                            SkrivSyncService.notifyTelephonyChanged()
                                        }.start()
                                        backStack = listOf(Route.List)
                                    },
                                )
                            } else {
                                pop()
                            }
                        }
                        is Route.Search -> SearchScreen(
                            threads = activeThreads,
                            onBack = { pop() },
                            onSearch = { q -> repo.searchLocal(q) },
                            onOpenThread = { tid -> backStack = listOf(Route.List, Route.Chat(tid)) },
                        )
                        is Route.Settings -> SettingsScreen(
                            settings = UiSettings(
                                isDefaultSmsApp = isDefaultSmsApp,
                                desktopSyncEnabled = prefs.getBoolean(SkrivApp.KEY_SYNC_ENABLED, false),
                                desktopConnectedCount = syncState.connectedCount,
                                notificationsEnabled = notificationsEnabled,
                                appearanceLabel = appearance.label,
                                duraSpeedPresent = duraSpeedPresent,
                                duraSpeedAllowed = duraSpeedAllowed,
                                sims = repo.listSimSlots(),
                                selectedSimId = selectedSimId,
                                versionLabel = BuildConfig.VERSION_NAME,
                            ),
                            onBack = { pop() },
                            onRequestDefaultSms = { requestDefaultSmsRole() },
                            onOpenDesktopSync = { push(Route.DesktopSync) },
                            onHome = { push(Route.Heim) },
                            homeStatus = if (syncState.running) SkrivSyncService.homeState.collectAsState().value.status else "Off",
                            onOpenDuraSpeed = {
                                returnedFromDuraSpeed = false
                                push(Route.DuraSpeed())
                            },
                            onToggleNotifications = { v ->
                                notificationsEnabled = v
                                prefs.edit().putBoolean(SkrivApp.KEY_NOTIFICATIONS, v).apply()
                            },
                            onCycleAppearance = {
                                val next = appearance.next()
                                appearance = next
                                intentDarkOverride = null
                                prefs.edit().putString(SkrivApp.KEY_APPEARANCE, next.key).apply()
                            },
                            onSelectSim = { id ->
                                selectedSimId = id
                                prefs.edit().putInt(SkrivApp.KEY_SIM_ID, id).apply()
                            },
                        )
                        is Route.DuraSpeed -> DuraSpeedScreen(
                            allowed = duraSpeedAllowed,
                            stoppedAtLabel = route.stoppedAtLabel,
                            returnedFromDuraSpeed = returnedFromDuraSpeed,
                            onBack = {
                                returnedFromDuraSpeed = false
                                pop()
                            },
                            onOpenDuraSpeed = {
                                openedDuraSpeedExternal = true
                                DuraSpeedHelper.openDuraSpeedAppInfo(this@MainActivity)
                            },
                            onMarkAllowed = {
                                DuraSpeedHelper.setMarkedAllowed(prefs, true)
                                duraSpeedAllowed = true
                                returnedFromDuraSpeed = false
                                pop()
                            },
                        )
                        is Route.Heim -> HeimScreen(syncState.running) { pop() }
                        is Route.DesktopSync -> DesktopSyncScreen(
                            state = syncState.copy(
                                enabled = prefs.getBoolean(SkrivApp.KEY_SYNC_ENABLED, false),
                                directOnly = prefs.getBoolean(SkrivApp.KEY_DIRECT_ONLY, false),
                            ),
                            onBack = { pop() },
                            onToggleSync = { enabled ->
                                prefs.edit().putBoolean(SkrivApp.KEY_SYNC_ENABLED, enabled).apply()
                                if (enabled) {
                                    startForegroundService(Intent(this, SkrivSyncService::class.java))
                                } else {
                                    stopService(Intent(this, SkrivSyncService::class.java))
                                }
                                SkrivSyncService.syncStateFlow.value =
                                    SkrivSyncService.syncStateFlow.value.copy(enabled = enabled)
                            },
                            onToggleDirectOnly = { directOnly ->
                                prefs.edit().putBoolean(SkrivApp.KEY_DIRECT_ONLY, directOnly).apply()
                                SkrivSyncService.syncStateFlow.value =
                                    SkrivSyncService.syncStateFlow.value.copy(directOnly = directOnly)
                                SkrivSyncService.activeService?.setDirectOnly(directOnly)
                            },
                            onScanDesktopQr = {
                                if (ContextCompat.checkSelfPermission(this, Manifest.permission.CAMERA)
                                    == PackageManager.PERMISSION_GRANTED
                                ) {
                                    push(Route.ScanQr)
                                } else {
                                    cameraPermLauncher.launch(Manifest.permission.CAMERA)
                                }
                            },
                            onBeginPairing = { SkrivSyncService.activeService?.beginPairing(180L) },
                            onCancelPairing = { SkrivSyncService.activeService?.cancelPairing() },
                            onCopyTicket = { ticket ->
                                val cm = getSystemService(ClipboardManager::class.java)
                                cm?.setPrimaryClip(ClipData.newPlainText("Skriv pairing ticket", ticket))
                                Toast.makeText(this, "Ticket copied", Toast.LENGTH_SHORT).show()
                            },
                            onRevokePeer = { id -> SkrivSyncService.activeService?.revokePeer(id) },
                        )
                        is Route.ScanQr -> ScanDesktopQrScreen(
                            onBack = { pop() },
                            onScanned = { ticket ->
                                pop()
                                SkrivSyncService.activeService?.pairWithDesktop(ticket)
                            },
                            onUnavailable = {
                                Toast.makeText(this, "Camera unavailable", Toast.LENGTH_SHORT).show()
                                pop()
                            },
                        )
                        is Route.Photo -> {
                            var saved by remember(route.attachment.partId) { mutableStateOf(false) }
                            PhotoViewerScreen(
                                attachment = route.attachment,
                                loadAttachmentBytes = { partId -> repo.readMmsPartBytes(partId) },
                                onBack = { pop() },
                                saved = saved,
                                onSave = {
                                    Thread {
                                        val ok = repo.savePhotoToPictures(
                                            route.attachment.partId,
                                            route.attachment.mimeType,
                                            route.attachment.filename,
                                        )
                                        runOnUiThread {
                                            if (ok) {
                                                saved = true
                                                Toast.makeText(this, "Saved to Pictures/Skriv", Toast.LENGTH_SHORT).show()
                                            }
                                        }
                                    }.start()
                                },
                            )
                        }
                        is Route.DraftPhoto -> {
                            PhotoViewerScreen(
                                attachment = UiAttachment(
                                    partId = route.attachment.id,
                                    mimeType = route.attachment.mimeType,
                                    filename = route.attachment.filename,
                                    sizeBytes = route.attachment.sizeBytes,
                                ),
                                loadAttachmentBytes = { attId ->
                                    SkrivSyncService.readDraftAttachment(attId)?.data
                                },
                                onBack = { pop() },
                                onSave = null,
                            )
                        }
                        is Route.PhotoPicker -> {
                            var galleryPhotos by remember(route.threadId) {
                                mutableStateOf<List<UiGalleryPhoto>>(emptyList())
                            }
                            var galleryLoading by remember(route.threadId) { mutableStateOf(true) }
                            LaunchedEffect(route.threadId) {
                                galleryPhotos = withContext(Dispatchers.IO) { loadDevicePhotos() }
                                galleryLoading = false
                            }
                            PhotoPickerScreen(
                                photos = galleryPhotos,
                                loading = galleryLoading,
                                loadThumbnail = { photo -> loadPhotoThumbnail(photo) },
                                onBack = { pop() },
                                onOpenSystemFiles = {
                                    photoPickerThreadId = route.threadId
                                    pop()
                                    runCatching { fallbackPhotoPicker.launch("image/*") }
                                },
                                onConfirm = { picked ->
                                    val tid = route.threadId
                                    pop()
                                    Thread {
                                        for (p in picked) {
                                            val att = readPickedPhoto(Uri.parse(p.uriString)) ?: continue
                                            SkrivSyncService.addDraftAttachment(
                                                threadId = tid,
                                                mimeType = att.mimeType,
                                                filename = p.displayName.ifBlank { att.filename ?: "photo.jpg" },
                                                data = att.data,
                                            )
                                        }
                                    }.start()
                                },
                            )
                        }
                    }
            }
        }
    }

    private fun retryFailedMessage(thread: UiThread, msg: UiMessage, selectedSimId: Int) {
        val repo = SkrivApp.instance.repo
        Thread {
            runCatching {
                val atts = msg.attachments.mapNotNull { att ->
                    val bytes = repo.readMmsPartBytes(att.partId) ?: return@mapNotNull null
                    FfiInlineAttachment(
                        mimeType = att.mimeType,
                        filename = att.filename,
                        data = bytes,
                    )
                }
                repo.deleteMessage(msg.id)
                SkrivSyncService.notifyMessageDeleted(msg.id, thread.id)
                if (atts.isNotEmpty() || msg.isMms || thread.recipients.size > 1) {
                    repo.sendMms(thread.recipients, msg.body, atts, selectedSimId)
                } else {
                    repo.sendSms(thread.recipients, msg.body, selectedSimId)
                }
                SkrivSyncService.notifyTelephonyChanged()
            }
        }.start()
    }

    private fun updateFlags(
        threadId: Long,
        pinned: Boolean? = null,
        muted: Boolean? = null,
        archived: Boolean? = null,
    ) {
        val repo = SkrivApp.instance.repo
        val cur = repo.getLocalFlags(threadId)
        val updated = FfiThreadFlags(
            pinned = pinned ?: cur.pinned,
            muted = muted ?: cur.muted,
            archived = archived ?: cur.archived,
            updatedAtMs = System.currentTimeMillis(),
        )
        repo.saveLocalFlags(threadId, updated)
        SkrivSyncService.notifyThreadFlags(threadId, updated)
        SkrivSyncService.uiRefreshTick.value += 1
    }

    private fun requestMissingPermissions() {
        val perms = mutableListOf(
            Manifest.permission.READ_SMS,
            Manifest.permission.SEND_SMS,
            Manifest.permission.RECEIVE_SMS,
            Manifest.permission.RECEIVE_MMS,
            Manifest.permission.READ_CONTACTS,
            Manifest.permission.READ_PHONE_STATE,
        )
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            perms.add(Manifest.permission.POST_NOTIFICATIONS)
        }
        permLauncher.launch(perms.toTypedArray())
    }

    private fun requestDefaultSmsRole() {
        val rm = getSystemService(RoleManager::class.java)
        if (rm != null && rm.isRoleAvailable(RoleManager.ROLE_SMS) && !rm.isRoleHeld(RoleManager.ROLE_SMS)) {
            defaultSmsLauncher.launch(rm.createRequestRoleIntent(RoleManager.ROLE_SMS))
        } else {
            runCatching { startActivity(Intent(Settings.ACTION_MANAGE_DEFAULT_APPS_SETTINGS)) }
        }
        defaultSmsTick += 1
    }

    private fun dialNumber(phone: String) {
        val cleaned = phone.trim()
        if (cleaned.isEmpty()) return
        val intent = Intent(Intent.ACTION_DIAL, Uri.parse("tel:${Uri.encode(cleaned)}"))
        runCatching { startActivity(intent) }.onFailure {
            Toast.makeText(this, "Could not open phone dialer", Toast.LENGTH_SHORT).show()
        }
    }

    private fun openNonImageAttachment(att: UiAttachment) {
        val repo = SkrivApp.instance.repo
        Thread {
            val bytes = runCatching { repo.readMmsPartBytes(att.partId) }.getOrNull()
            if (bytes == null || bytes.isEmpty()) {
                runOnUiThread {
                    Toast.makeText(this, "Could not read attachment", Toast.LENGTH_SHORT).show()
                }
                return@Thread
            }
            val dir = File(cacheDir, "shared_attachments").apply { mkdirs() }
            val rawName = att.filename?.takeIf { it.isNotBlank() } ?: "attachment_${att.partId}"
            val safeName = rawName.replace(Regex("[^A-Za-z0-9._-]"), "_")
            val file = File(dir, safeName)
            runCatching { file.writeBytes(bytes) }.onFailure {
                runOnUiThread {
                    Toast.makeText(this, "Could not prepare attachment", Toast.LENGTH_SHORT).show()
                }
                return@Thread
            }
            val uri = FileProvider.getUriForFile(this, "${packageName}.mmsprovider", file)
            val mime = att.mimeType.ifBlank { "*/*" }
            val viewIntent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, mime)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            runOnUiThread {
                val opened = runCatching { startActivity(viewIntent) }.isSuccess
                if (!opened) {
                    val shareIntent = Intent(Intent.ACTION_SEND).apply {
                        type = mime
                        putExtra(Intent.EXTRA_STREAM, uri)
                        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                    }
                    runCatching {
                        startActivity(Intent.createChooser(shareIntent, safeName))
                    }.onFailure {
                        Toast.makeText(
                            this,
                            "No app installed to open $safeName",
                            Toast.LENGTH_SHORT,
                        ).show()
                    }
                }
            }
        }.start()
    }

    private fun extractInitialThread(intent: Intent?): Long? {
        val fromNotif = intent?.getLongExtra("open_thread_id", -1L) ?: -1L
        if (fromNotif > 0L) return fromNotif
        val schemePart = intent?.data?.schemeSpecificPart?.trim()?.takeIf { it.isNotEmpty() } ?: return null
        val recipients = schemePart.split(",", ";").map { it.trim() }.filter { it.isNotEmpty() }
        if (recipients.isEmpty()) return null
        return SkrivApp.instance.repo.getOrCreateThreadId(recipients)
    }
}
