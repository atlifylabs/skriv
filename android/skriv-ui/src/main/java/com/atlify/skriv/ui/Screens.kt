package com.atlify.skriv.ui

import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items as gridItems
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.mudita.mmd.components.divider.HorizontalDividerMMD
import com.mudita.mmd.components.text.TextMMD
import com.mudita.mmd.components.text_field.TextFieldDefaultsMMD
import com.mudita.mmd.components.text_field.TextFieldMMD
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

/**
 * Conversation list matching Hvisk and Mudita Messages:
 * 72dp rows, solid black 10dp unread dot, 1dp solid divider closing pinned threads,
 * archived row at the end, and long-press haptic actions.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun ConversationListScreen(
    threads: List<UiThread>,
    drafts: Map<Long, String> = emptyMap(),
    draftAttachments: Map<Long, List<UiDraftAttachment>> = emptyMap(),
    archivedCount: Int = 0,
    desktopConnectedCount: Int = 0,
    isDefaultSmsApp: Boolean = true,
    onRequestDefaultSms: () -> Unit = {},
    onDismissDefaultBanner: () -> Unit = {},
    onOpenThread: (UiThread) -> Unit,
    onNewMessage: () -> Unit = {},
    onOpenSearch: () -> Unit = {},
    onOpenSettings: () -> Unit = {},
    onOpenArchived: () -> Unit = {},
    /** Non-null when rendering the Archived conversations screen. */
    onBack: (() -> Unit)? = null,
    listState: LazyListState = rememberLazyListState(),
    onLongPressThread: (UiThread) -> Unit = {},
) {
    val haptics = LocalHapticFeedback.current
    SkrivScreen(
        title = if (onBack != null) "Archived" else "Skriv",
        onBack = onBack,
        actions = {
            if (onBack == null) {
                BarAction(SkrivIcons.Search, "Search", onOpenSearch)
                BarAction(SkrivIcons.Settings, "Settings", onOpenSettings)
                BarPrimary(SkrivIcons.ChatPlus, "New message", onNewMessage)
            }
        },
    ) {
        Column(Modifier.weight(1f).fillMaxWidth()) {
            if (threads.isEmpty() && archivedCount == 0) {
                TextMMD(
                    text = if (onBack != null) "No archived conversations" else "No conversations yet. Tap + to write to someone.",
                    modifier = Modifier.padding(16.dp),
                    style = MaterialTheme.typography.bodyLarge,
                )
            }
            LazyColumn(Modifier.fillMaxSize(), state = listState) {
                items(threads.size, key = { threads[it].id }) { i ->
                    val thread = threads[i]
                    val unread = thread.unreadCount > 0
                    Column(
                        Modifier
                            .fillMaxWidth()
                            .height(72.dp)
                            .combinedClickable(
                                onClick = { onOpenThread(thread) },
                                onLongClick = {
                                    haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                                    onLongPressThread(thread)
                                },
                            )
                            .padding(horizontal = 16.dp),
                        verticalArrangement = Arrangement.Center,
                    ) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            TextMMD(
                                thread.title,
                                Modifier.weight(1f),
                                style = MaterialTheme.typography.titleMedium,
                                fontWeight = FontWeight.Bold,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            Spacer(Modifier.width(8.dp))
                            TextMMD(
                                thread.timeLabel,
                                style = MaterialTheme.typography.bodySmall,
                                maxLines = 1,
                            )
                        }
                        val draftText = drafts[thread.id]?.trim().orEmpty()
                        val draftAtts = draftAttachments[thread.id].orEmpty()
                        val draftSummary = when {
                            draftText.isNotEmpty() -> draftText.replace('\n', ' ')
                            draftAtts.size == 1 -> if (draftAtts[0].mimeType.startsWith("image/")) "Photo" else draftAtts[0].filename
                            draftAtts.size > 1 -> "${draftAtts.size} attachments"
                            else -> null
                        }
                        if (draftSummary != null || thread.snippet.isNotBlank() || thread.muted || unread) {
                            Row(
                                Modifier.fillMaxWidth().padding(top = 2.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                when {
                                    draftSummary != null -> TextMMD(
                                        text = buildAnnotatedString {
                                            withStyle(SpanStyle(fontWeight = FontWeight.Bold)) {
                                                append("Draft: ")
                                            }
                                            withStyle(SpanStyle(fontStyle = FontStyle.Italic)) {
                                                append(draftSummary)
                                            }
                                        },
                                        modifier = Modifier.weight(1f),
                                        style = MaterialTheme.typography.bodyMedium,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    thread.snippet.isNotBlank() -> TextMMD(
                                        thread.snippet,
                                        modifier = Modifier.weight(1f),
                                        style = MaterialTheme.typography.bodyMedium,
                                        fontWeight = if (unread) FontWeight.Bold else FontWeight.Normal,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    else -> Spacer(Modifier.weight(1f))
                                }
                                if (thread.muted || unread) {
                                    val palette = LocalSkrivPalette.current
                                    Spacer(Modifier.width(8.dp))
                                    if (thread.muted) {
                                        Icon(
                                            SkrivIcons.Mute,
                                            "Muted",
                                            Modifier.padding(end = if (unread) 6.dp else 0.dp).size(16.dp),
                                            tint = palette.ink,
                                        )
                                    }
                                    if (unread) {
                                        Box(
                                            Modifier
                                                .size(10.dp)
                                                .background(palette.ink, CircleShape),
                                        )
                                    }
                                }
                            }
                        }
                    }
                    // Pinned conversations come first; a 1dp solid rule closes them off from the rest.
                    if (thread.pinned && threads.getOrNull(i + 1)?.pinned == false) {
                        HorizontalDividerMMD(Modifier.padding(horizontal = 16.dp), thickness = 1.dp)
                    } else {
                        DottedDivider()
                    }
                }
                if (onBack == null && archivedCount > 0) {
                    item(key = "archived") {
                        NavRow("Archived", "$archivedCount", onOpenArchived)
                    }
                }
            }
        }
        if (onBack == null && !isDefaultSmsApp) {
            HorizontalDividerMMD()
            Row(
                Modifier
                    .fillMaxWidth()
                    .clickable(onClick = onRequestDefaultSms)
                    .padding(start = 16.dp, end = 4.dp, top = 4.dp, bottom = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                TextMMD(
                    "Set Skriv as default SMS app",
                    Modifier.weight(1f),
                    style = MaterialTheme.typography.bodyMedium,
                    fontWeight = FontWeight.Bold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                BarAction(SkrivIcons.Close, "Dismiss", onDismissDefaultBanner)
            }
        }
    }
}

/** Internal timeline item used for bottom-anchored reverseLayout chat rendering. */
private sealed interface TimelineRow {
    val key: String

    data class DateLine(override val key: String, val label: String) : TimelineRow

    data class Bubble(
        override val key: String,
        val msg: UiMessage,
        val groupedWithPrev: Boolean,
        val groupedWithNext: Boolean,
        val showFooter: Boolean,
    ) : TimelineRow
}

private const val BURST_WINDOW_MS = 3 * 60_000L

private fun buildTimelineRows(messages: List<UiMessage>, isGroup: Boolean): List<TimelineRow> {
    fun sameBurst(a: UiMessage, b: UiMessage): Boolean {
        if (a.incoming != b.incoming) return false
        if (a.incoming) {
            if (isGroup && a.sender != b.sender) return false
            if (!isGroup && a.sender != b.sender) return false
        }
        if (a.dateLabel != b.dateLabel) return false
        val gap = b.timestampMs - a.timestampMs
        return gap in 0L..BURST_WINDOW_MS
    }

    val out = ArrayList<TimelineRow>(messages.size + 8)
    var prevDay = ""
    for (i in messages.indices) {
        val m = messages[i]
        if (m.dateLabel.isNotBlank() && m.dateLabel != prevDay) {
            prevDay = m.dateLabel
            out.add(TimelineRow.DateLine("day_${m.dateLabel}_$i", m.dateLabel))
        }
        val groupedPrev = i > 0 && sameBurst(messages[i - 1], m)
        val groupedNext = i + 1 < messages.size && sameBurst(m, messages[i + 1])
        val failed = !m.incoming && m.status == UiMessageStatus.Failed
        val showFooter = !groupedNext || failed
        out.add(
            TimelineRow.Bubble(
                key = m.id,
                msg = m,
                groupedWithPrev = groupedPrev,
                groupedWithNext = groupedNext,
                showFooter = showFooter,
            ),
        )
    }
    return out
}

/**
 * Conversation screen matching Hvisk and Mudita Messages:
 * - Bottom-anchored `reverseLayout = true` LazyColumn (zero top flash, photos grow upward, keyboard stays pinned)
 * - 3-minute burst grouping with exact 12dp / 4dp / 0dp tail corners and 2dp outgoing / 1dp incoming white-filled borders
 * - Borderless Mudita composer with photo icon on the left, drawn opening cursor, and outlined SquareButton Send on right
 * - Long-press haptic feedback for Copy / Delete / Retry
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun ChatScreen(
    thread: UiThread,
    messages: List<UiMessage>,
    draft: String = "",
    onDraftChange: (String) -> Unit = {},
    stagedAttachments: List<UiDraftAttachment> = emptyList(),
    loadDraftAttachmentBytes: suspend (String) -> ByteArray? = { null },
    onRemoveStagedAttachment: (String) -> Unit = {},
    onOpenDraftPhoto: (UiDraftAttachment) -> Unit = {},
    loadAttachmentBytes: suspend (String) -> ByteArray?,
    onBack: () -> Unit,
    onOpenDetails: () -> Unit,
    onCall: ((String) -> Unit)? = null,
    onPickPhoto: () -> Unit,
    onSend: (String) -> Unit,
    onOpenPhoto: (UiAttachment) -> Unit,
    onMessage: (UiMessage) -> Unit = {},
    onRetryMessage: (UiMessage) -> Unit = {},
    listState: LazyListState? = null,
) {
    val resolvedListState = listState ?: remember(thread.id) {
        LazyListState(firstVisibleItemIndex = 0, firstVisibleItemScrollOffset = 0)
    }
    val keyboard = LocalSoftwareKeyboardController.current
    val focus = LocalFocusManager.current
    val dismissKeyboard = {
        keyboard?.hide()
        focus.clearFocus()
    }
    val tapToDismiss = Modifier.pointerInput(Unit) {
        detectTapGestures { dismissKeyboard() }
    }

    val timeline = remember(messages, thread.isGroup) { buildTimelineRows(messages, thread.isGroup) }
    val newestId = messages.lastOrNull()?.id
    var seenNewestId by remember(thread.id) { mutableStateOf(newestId) }
    LaunchedEffect(thread.id, newestId) {
        if (newestId != null && newestId != seenNewestId) {
            seenNewestId = newestId
            resolvedListState.scrollToItem(0)
        }
    }

    val chatLabel = when {
        thread.isGroup -> "MMS · ${thread.recipients.size}"
        thread.recipients.firstOrNull() != null && thread.recipients.first() != thread.title ->
            thread.recipients.first()
        else -> "SMS"
    }

    val callableNumber = remember(thread.isGroup, thread.recipients) {
        if (thread.isGroup) {
            null
        } else {
            thread.recipients.firstOrNull()?.takeIf { num ->
                num.any { it.isDigit() }
            }
        }
    }

    SkrivScreen(
        title = thread.title,
        onBack = onBack,
        label = chatLabel,
        onTitle = onOpenDetails,
        actions = {
            if (callableNumber != null && onCall != null) {
                BarAction(SkrivIcons.Phone, "Call") { onCall(callableNumber) }
            }
            BarAction(SkrivIcons.More, "Details", onOpenDetails)
        },
    ) {
        Box(Modifier.weight(1f).fillMaxWidth()) {
            if (timeline.isEmpty()) {
                Spacer(Modifier.fillMaxSize().then(tapToDismiss))
            } else {
                LazyColumn(
                    modifier = Modifier.fillMaxSize().then(tapToDismiss),
                    state = resolvedListState,
                    reverseLayout = true,
                    contentPadding = PaddingValues(12.dp, 12.dp),
                    verticalArrangement = Arrangement.Bottom,
                ) {
                    items(timeline.size, key = { revIdx -> timeline[timeline.lastIndex - revIdx].key }) { revIdx ->
                        val index = timeline.lastIndex - revIdx
                        when (val row = timeline[index]) {
                            is TimelineRow.DateLine -> {
                                val topGap = if (index == 0) 0.dp else 16.dp
                                Box(
                                    Modifier.fillMaxWidth().padding(top = topGap),
                                    contentAlignment = Alignment.Center,
                                ) {
                                    TextMMD(
                                        row.label,
                                        style = MaterialTheme.typography.bodySmall,
                                        fontWeight = FontWeight.Bold,
                                    )
                                }
                            }
                            is TimelineRow.Bubble -> {
                                val topGap = when {
                                    index == 0 -> 0.dp
                                    row.groupedWithPrev -> 4.dp
                                    else -> 16.dp
                                }
                                MessageBubble(
                                    row = row,
                                    showSender = thread.isGroup && row.msg.incoming,
                                    topGap = topGap,
                                    loadAttachmentBytes = loadAttachmentBytes,
                                    onOpenPhoto = onOpenPhoto,
                                    onRetry = { onRetryMessage(row.msg) },
                                    onLongPress = { onMessage(row.msg) },
                                    onDismissKeyboard = dismissKeyboard,
                                )
                            }
                        }
                    }
                }
            }
        }

        HorizontalDividerMMD()
        if (stagedAttachments.isNotEmpty()) {
            val palette = LocalSkrivPalette.current
            LazyRow(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(palette.canvas)
                    .padding(horizontal = 12.dp, vertical = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                items(stagedAttachments, key = { it.id }) { att ->
                    StagedDraftPreviewTile(
                        attachment = att,
                        loadBytes = loadDraftAttachmentBytes,
                        onOpen = { onOpenDraftPhoto(att) },
                        onRemove = { onRemoveStagedAttachment(att.id) },
                    )
                }
            }
        }
        MessageComposer(
            conversationKey = thread.id,
            externalDraft = draft,
            onDraftChange = onDraftChange,
            hasAttachment = stagedAttachments.isNotEmpty(),
            onAttach = onPickPhoto,
            onSend = onSend,
        )
        HorizontalDividerMMD()
    }
}

private val bubblePhotoCache = LruCache<String, ImageBitmap>(64)

@Composable
private fun StagedDraftPreviewTile(
    attachment: UiDraftAttachment,
    loadBytes: suspend (String) -> ByteArray?,
    onOpen: () -> Unit,
    onRemove: () -> Unit,
) {
    val isImage = attachment.mimeType.startsWith("image/")
    val cacheKey = "draft:${attachment.id}"
    val cachedThumb = if (isImage) bubblePhotoCache.get(cacheKey) else null
    val thumb by produceState<ImageBitmap?>(cachedThumb, attachment.id) {
        if (!isImage) {
            value = null
            return@produceState
        }
        if (value != null) return@produceState
        val decoded = withContext(Dispatchers.IO) {
            val bytes = loadBytes(attachment.id) ?: return@withContext null
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
            var sample = 1
            while (maxOf(bounds.outWidth, bounds.outHeight) / (sample * 2) >= 180) sample *= 2
            BitmapFactory.decodeByteArray(
                bytes,
                0,
                bytes.size,
                BitmapFactory.Options().apply { inSampleSize = sample },
            )?.asImageBitmap()
        }
        if (decoded != null) bubblePhotoCache.put(cacheKey, decoded)
        value = decoded
    }

    val palette = LocalSkrivPalette.current
    if (isImage) {
        val shape = RoundedCornerShape(8.dp)
        Box(
            Modifier
                .size(72.dp)
                .clip(shape)
                .border(1.dp, palette.ink, shape)
                .background(palette.canvas)
                .clickable(onClick = onOpen),
        ) {
            if (thumb != null) {
                Image(
                    bitmap = thumb!!,
                    contentDescription = "Preview photo",
                    modifier = Modifier.fillMaxSize(),
                    contentScale = ContentScale.Crop,
                )
            } else {
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    TextMMD("…", style = MaterialTheme.typography.bodyMedium)
                }
            }
            Box(
                Modifier
                    .align(Alignment.TopEnd)
                    .padding(3.dp)
                    .size(22.dp)
                    .clip(CircleShape)
                    .background(palette.ink)
                    .border(1.dp, palette.canvas, CircleShape)
                    .clickable(onClick = onRemove),
                contentAlignment = Alignment.Center,
            ) {
                Icon(SkrivIcons.Close, "Remove", Modifier.size(13.dp), tint = palette.canvas)
            }
        }
    } else {
        Row(
            Modifier
                .height(44.dp)
                .border(1.dp, palette.ink, RoundedCornerShape(8.dp))
                .padding(start = 10.dp, end = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TextMMD(
                attachment.filename,
                Modifier.widthIn(max = 140.dp),
                style = MaterialTheme.typography.bodySmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            BarAction(SkrivIcons.Close, "Remove", onRemove)
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun MessageBubble(
    row: TimelineRow.Bubble,
    showSender: Boolean,
    topGap: Dp,
    loadAttachmentBytes: suspend (String) -> ByteArray?,
    onOpenPhoto: (UiAttachment) -> Unit,
    onRetry: () -> Unit,
    onLongPress: () -> Unit,
    onDismissKeyboard: () -> Unit,
) {
    val msg = row.msg
    val outgoing = !msg.incoming
    val haptics = LocalHapticFeedback.current
    val openActions = {
        haptics.performHapticFeedback(HapticFeedbackType.LongPress)
        onLongPress()
    }

    // Use 12dp corners, 4dp between consecutive messages and a square tail on the last outgoing bubble.
    val shape = if (outgoing) {
        RoundedCornerShape(
            topStart = 12.dp,
            topEnd = if (row.groupedWithPrev) 4.dp else 12.dp,
            bottomEnd = when {
                row.groupedWithNext -> 4.dp
                row.groupedWithPrev -> 12.dp
                else -> 0.dp
            },
            bottomStart = 12.dp,
        )
    } else {
        RoundedCornerShape(
            topStart = if (row.groupedWithPrev) 4.dp else 12.dp,
            topEnd = 12.dp,
            bottomEnd = 12.dp,
            bottomStart = if (row.groupedWithNext) 4.dp else 12.dp,
        )
    }

    val bodyStyle = MaterialTheme.typography.bodyLarge.copy(lineHeight = 25.sp, letterSpacing = 0.2.sp)

    Column(
        Modifier
            .fillMaxWidth()
            .padding(
                top = topGap,
                start = if (outgoing) 30.dp else 0.dp,
                end = if (outgoing) 0.dp else 30.dp,
            ),
        horizontalAlignment = if (outgoing) Alignment.End else Alignment.Start,
    ) {
        if (showSender && !row.groupedWithPrev) {
            TextMMD(
                msg.senderName ?: msg.sender,
                Modifier.padding(start = 4.dp, bottom = 4.dp),
                style = MaterialTheme.typography.bodySmall,
                fontWeight = FontWeight.Bold,
            )
        }
        // Direction is carried by border weight (2dp vs 1dp) and corner, never by fill.
        val palette = LocalSkrivPalette.current
        Column(
            Modifier
                .border(if (outgoing) 2.dp else 1.dp, palette.ink, shape)
                .combinedClickable(onClick = onDismissKeyboard, onLongClick = openActions)
                .padding(10.dp, 8.dp),
        ) {
            for (att in msg.attachments) {
                if (att.mimeType.startsWith("image/")) {
                    BubblePhoto(
                        attachment = att,
                        loadAttachmentBytes = loadAttachmentBytes,
                        onClick = { onOpenPhoto(att) },
                        onLongClick = openActions,
                    )
                } else {
                    Row(
                        Modifier
                            .heightIn(min = 48.dp)
                            .combinedClickable(onClick = { onOpenPhoto(att) }, onLongClick = openActions),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Icon(SkrivIcons.File, null, Modifier.size(26.dp), tint = palette.ink)
                        TextMMD(
                            att.filename ?: att.mimeType,
                            Modifier.padding(start = 8.dp),
                            style = MaterialTheme.typography.bodyLarge,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
            if (msg.body.isNotEmpty()) {
                TextMMD(msg.body, style = bodyStyle)
            }
        }
        if (msg.reactions.isNotEmpty()) {
            val reactionText = msg.reactions.joinToString("  ") { r ->
                if (r.count > 1) "${r.emoji} ${r.count}" else r.emoji
            }
            Spacer(Modifier.height(4.dp))
            Box(
                Modifier
                    .border(1.dp, palette.ink, RoundedCornerShape(12.dp))
                    .combinedClickable(onClick = openActions, onLongClick = openActions)
                    .padding(8.dp, 2.dp),
            ) {
                TextMMD(reactionText, style = MaterialTheme.typography.bodyMedium)
            }
        }
        if (row.showFooter) {
            val failed = outgoing && msg.status == UiMessageStatus.Failed
            val mark = when {
                !outgoing -> ""
                msg.status == UiMessageStatus.Sending -> " …"
                msg.status == UiMessageStatus.Delivered -> " ✓✓"
                msg.status == UiMessageStatus.Sent -> " ✓"
                else -> ""
            }
            val footer = if (failed) "Not sent. Tap to retry" else "${msg.timeLabel}$mark"
            Spacer(Modifier.height(4.dp))
            if (failed) {
                Box(
                    Modifier
                        .height(48.dp)
                        .clickable(onClick = onRetry)
                        .padding(horizontal = 4.dp),
                    contentAlignment = Alignment.CenterStart,
                ) {
                    TextMMD(footer, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Bold)
                }
            } else {
                TextMMD(footer, Modifier.padding(horizontal = 4.dp), style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun BubblePhoto(
    attachment: UiAttachment,
    loadAttachmentBytes: suspend (String) -> ByteArray?,
    onClick: () -> Unit,
    onLongClick: () -> Unit,
) {
    val cached = bubblePhotoCache.get(attachment.partId)
    val bmp by produceState<ImageBitmap?>(cached, attachment.partId) {
        if (value != null) return@produceState
        val decoded = withContext(Dispatchers.IO) {
            val bytes = loadAttachmentBytes(attachment.partId) ?: return@withContext null
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
            var sample = 1
            while (maxOf(bounds.outWidth, bounds.outHeight) / (sample * 2) >= 480) sample *= 2
            BitmapFactory.decodeByteArray(
                bytes,
                0,
                bytes.size,
                BitmapFactory.Options().apply { inSampleSize = sample },
            )?.asImageBitmap()
        }
        if (decoded != null) bubblePhotoCache.put(attachment.partId, decoded)
        value = decoded
    }
    if (bmp == null) {
        Box(
            Modifier
                .size(200.dp, 120.dp)
                .combinedClickable(onClick = onClick, onLongClick = onLongClick),
        )
    } else {
        Image(
            bitmap = bmp!!,
            contentDescription = attachment.filename ?: "Photo",
            modifier = Modifier
                .padding(bottom = 4.dp)
                .widthIn(max = 260.dp)
                .heightIn(max = 320.dp)
                .combinedClickable(onClick = onClick, onLongClick = onLongClick),
            contentScale = ContentScale.Fit,
        )
    }
}

@Composable
private fun MessageComposer(
    conversationKey: Any,
    externalDraft: String,
    onDraftChange: (String) -> Unit,
    hasAttachment: Boolean,
    onAttach: () -> Unit,
    onSend: (String) -> Unit,
) {
    var draft by remember(conversationKey) { mutableStateOf(externalDraft) }
    var focused by remember { mutableStateOf(false) }
    var justOpened by remember(conversationKey) { mutableStateOf(true) }

    // Apply incoming Loro CRDT draft updates from Desktop seamlessly without echoing
    LaunchedEffect(externalDraft) {
        if (externalDraft != draft) {
            draft = externalDraft
        }
    }

    val send = {
        if (draft.isNotBlank() || hasAttachment) {
            val payload = draft.trim()
            draft = ""
            justOpened = false
            onSend(payload)
        }
    }

    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = 60.dp)
            .padding(start = 4.dp, end = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        BarAction(SkrivIcons.Attach, "Photo", onAttach)
        Box(
            Modifier
                .weight(1f)
                .offset(x = (-10).dp),
            contentAlignment = Alignment.CenterStart,
        ) {
            TextFieldMMD(
                value = draft,
                onValueChange = {
                    draft = it
                    onDraftChange(it)
                },
                modifier = Modifier
                    .fillMaxWidth()
                    .onFocusChanged { focused = it.isFocused },
                textStyle = MaterialTheme.typography.bodyLarge,
                keyboardOptions = KeyboardOptions(
                    capitalization = KeyboardCapitalization.Sentences,
                    imeAction = ImeAction.Default,
                ),
                maxLines = 4,
                // Top and bottom rules frame the composer.
                colors = run {
                    val palette = LocalSkrivPalette.current
                    TextFieldDefaultsMMD.colors(
                        focusedTextColor = palette.ink,
                        unfocusedTextColor = palette.ink,
                        focusedPlaceholderColor = palette.muted,
                        unfocusedPlaceholderColor = palette.muted,
                        cursorColor = palette.ink,
                        focusedContainerColor = palette.canvas,
                        unfocusedContainerColor = palette.canvas,
                        focusedIndicatorColor = palette.canvas,
                        unfocusedIndicatorColor = palette.canvas,
                    )
                },
            )
            if (justOpened && !focused && draft.isEmpty()) DrawnCursor()
        }
        SquareButton(SkrivIcons.Send, "Send", send)
    }
}

/** Show the cursor on opening without bringing up the keyboard. */
@Composable
private fun DrawnCursor() {
    val palette = LocalSkrivPalette.current
    var on by remember { mutableStateOf(true) }
    LaunchedEffect(Unit) {
        while (true) {
            delay(500)
            on = !on
        }
    }
    if (on) {
        Box(
            Modifier
                .padding(start = 16.dp)
                .width(2.dp)
                .height(22.dp)
                .background(palette.ink),
        )
    }
}

@Composable
fun NewMessageScreen(
    contacts: List<UiContact>,
    onBack: () -> Unit,
    onStartConversation: (List<String>) -> Unit,
) {
    var query by remember { mutableStateOf("") }
    var selected by remember { mutableStateOf<List<String>>(emptyList()) }

    val matching = remember(contacts, query) {
        if (query.isBlank()) contacts.take(60)
        else {
            val q = query.trim().lowercase()
            contacts.filter {
                it.name.lowercase().contains(q) ||
                    it.phoneDisplay.lowercase().contains(q) ||
                    it.phoneNormalized.contains(q)
            }.take(60)
        }
    }

    SearchBarScreen(
        query = query,
        onQueryChange = { query = it },
        placeholder = "Name or number",
        onBack = onBack,
        actions = {
            if (selected.isNotEmpty() || query.any { it.isDigit() }) {
                TextMMD(
                    text = "Next",
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.Bold,
                    modifier = Modifier
                        .clickable {
                            val list = if (selected.isNotEmpty()) selected else listOf(query.trim())
                            onStartConversation(list)
                        }
                        .padding(horizontal = 12.dp, vertical = 12.dp),
                )
            }
        },
    ) {
        if (selected.isNotEmpty()) {
            TextMMD(
                text = "To (${selected.size}): ${selected.joinToString(", ")}",
                style = MaterialTheme.typography.bodySmall,
                fontWeight = FontWeight.Bold,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            )
            HorizontalDividerMMD(thickness = 1.dp)
        }
        LazyColumn(Modifier.fillMaxSize()) {
            if (query.trim().length >= 3 && query.any { it.isDigit() }) {
                item(key = "add-raw") {
                    ListRow("Add ${query.trim()}", onClick = {
                        val num = query.trim()
                        if (num !in selected) selected = selected + num
                        query = ""
                    })
                }
            }
            items(matching, key = { it.phoneNormalized }) { c ->
                val isAdded = c.phoneNormalized in selected
                ListRow(
                    title = c.name,
                    detail = c.phoneDisplay,
                    bold = true,
                    onClick = {
                        if (selected.isEmpty() && !isAdded) {
                            onStartConversation(listOf(c.phoneNormalized))
                        } else {
                            selected = if (isAdded) selected - c.phoneNormalized else selected + c.phoneNormalized
                        }
                    },
                ) {
                    if (isAdded) {
                        Icon(SkrivIcons.Check, "Selected", Modifier.size(26.dp), tint = LocalSkrivPalette.current.ink)
                    } else {
                        BarAction(SkrivIcons.Plus, "Add to group") {
                            if (c.phoneNormalized !in selected) selected = selected + c.phoneNormalized
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun ThreadDetailsScreen(
    thread: UiThread,
    onBack: () -> Unit,
    onCall: ((String) -> Unit)? = null,
    onTogglePin: (Boolean) -> Unit,
    onToggleMute: (Boolean) -> Unit,
    onToggleArchive: (Boolean) -> Unit,
    onDeleteThread: () -> Unit,
) {
    var confirming by remember { mutableStateOf(false) }
    val singleNumber = if (!thread.isGroup) {
        thread.recipients.firstOrNull()?.takeIf { n -> n.any { it.isDigit() } }
    } else {
        null
    }

    SkrivScreen(
        title = thread.title,
        onBack = onBack,
        label = if (thread.isGroup) "${thread.recipients.size} participants" else thread.recipients.firstOrNull(),
        actions = {
            if (singleNumber != null && onCall != null) {
                BarAction(SkrivIcons.Phone, "Call") { onCall(singleNumber) }
            }
        },
    ) {
        LazyColumn(Modifier.fillMaxSize()) {
            item(key = "controls") {
                if (singleNumber != null && onCall != null) {
                    ListRow("Call", singleNumber, icon = SkrivIcons.Phone, onClick = { onCall(singleNumber) })
                }
                SwitchRow(
                    title = "Mute",
                    checked = thread.muted,
                    icon = if (thread.muted) SkrivIcons.Mute else SkrivIcons.Bell,
                    onChange = onToggleMute,
                )
                SwitchRow(
                    title = "Pin",
                    checked = thread.pinned,
                    icon = SkrivIcons.Pin,
                    onChange = onTogglePin,
                )
                SwitchRow(
                    title = "Archive",
                    checked = thread.archived,
                    icon = SkrivIcons.Archive,
                    onChange = onToggleArchive,
                )
                ListRow(
                    title = if (confirming) "Tap again to delete" else "Delete conversation",
                    icon = SkrivIcons.Trash,
                    onClick = {
                        if (confirming) onDeleteThread() else confirming = true
                    },
                )
            }
            if (thread.isGroup) {
                items(thread.recipients, key = { "r_$it" }) { r ->
                    val callable = r.any { it.isDigit() }
                    ListRow(
                        title = r,
                        bold = false,
                        icon = SkrivIcons.Person,
                        onClick = if (callable && onCall != null) {
                            { onCall(r) }
                        } else {
                            null
                        },
                    ) {
                        if (callable && onCall != null) {
                            Icon(SkrivIcons.Phone, "Call", Modifier.size(22.dp), tint = LocalSkrivPalette.current.ink)
                        }
                    }
                }
            }
        }
    }
}

/** Filter conversations and messages together as the user types. */
@Composable
fun SearchScreen(
    threads: List<UiThread> = emptyList(),
    onBack: () -> Unit,
    onSearch: (String) -> List<UiSearchHit>,
    onOpenThread: (Long) -> Unit,
) {
    var query by remember { mutableStateOf("") }
    val q = query.trim()

    val matchingThreads = remember(threads, q) {
        if (q.isEmpty()) threads
        else threads.filter {
            it.title.contains(q, ignoreCase = true) ||
                it.snippet.contains(q, ignoreCase = true) ||
                it.recipients.any { r -> r.contains(q, ignoreCase = true) }
        }
    }
    val messageHits = remember(q) {
        if (q.isNotEmpty()) onSearch(q) else emptyList()
    }

    SearchBarScreen(
        query = query,
        onQueryChange = { query = it },
        placeholder = "Search messages",
        onBack = onBack,
    ) {
        LazyColumn(Modifier.fillMaxSize()) {
            if (q.isEmpty()) {
                items(threads.size, key = { "t_${threads[it].id}" }) { i ->
                    val t = threads[i]
                    ListRow(t.title, t.snippet.ifBlank { null }, onClick = { onOpenThread(t.id) }) {
                        TextMMD(t.timeLabel, style = MaterialTheme.typography.bodySmall)
                    }
                }
            } else {
                items(matchingThreads.size, key = { "t_${matchingThreads[it].id}" }) { i ->
                    val t = matchingThreads[i]
                    ListRow(t.title, t.snippet.ifBlank { null }, onClick = { onOpenThread(t.id) }) {
                        TextMMD(t.timeLabel, style = MaterialTheme.typography.bodySmall)
                    }
                }
                val filteredHits = messageHits.filter { hit ->
                    matchingThreads.none { it.id == hit.threadId && it.snippet == hit.body }
                }
                items(filteredHits.size, key = { "m_${filteredHits[it].msgId}" }) { i ->
                    val hit = filteredHits[i]
                    ListRow(hit.threadTitle, hit.body, onClick = { onOpenThread(hit.threadId) }) {
                        TextMMD(hit.timeLabel, style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
        }
    }
}

@Composable
fun SettingsScreen(
    settings: UiSettings,
    onBack: () -> Unit,
    onRequestDefaultSms: () -> Unit,
    onOpenDesktopSync: () -> Unit,
    onHome: () -> Unit = {},
    homeStatus: String = "Off",
    onOpenDuraSpeed: () -> Unit = {},
    onToggleNotifications: (Boolean) -> Unit,
    onCycleAppearance: () -> Unit = {},
    onSelectSim: (Int) -> Unit,
) {
    SkrivScreen(title = "Settings", onBack = onBack) {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
            NavRow(
                title = "Default SMS app",
                detail = if (settings.isDefaultSmsApp) "Active" else "Off",
                onClick = onRequestDefaultSms,
            )
            if (settings.duraSpeedPresent) {
                NavRow(
                    title = "Background delivery",
                    detail = if (settings.duraSpeedAllowed) "Allowed" else "Action needed",
                    onClick = onOpenDuraSpeed,
                )
            }
            NavRow(
                title = "Desktop Sync",
                detail = when {
                    !settings.desktopSyncEnabled -> "Off"
                    settings.desktopConnectedCount > 0 -> "${settings.desktopConnectedCount} connected"
                    else -> "Listening"
                },
                onClick = onOpenDesktopSync,
            )
            NavRow("Heim", detail = homeStatus, onClick = onHome)
            SwitchRow("Notifications", settings.notificationsEnabled, onToggleNotifications)
            ListRow(
                title = "Appearance",
                detail = settings.appearanceLabel,
                onClick = onCycleAppearance,
            )

            if (settings.sims.size > 1) {
                for (sim in settings.sims) {
                    ChoiceRow(
                        title = "SIM: ${sim.label}",
                        selected = settings.selectedSimId == sim.subscriptionId,
                        onClick = { onSelectSim(sim.subscriptionId) },
                    )
                }
            }
            ListRow("Skriv", settings.versionLabel, bold = false)
        }
    }
}

@Composable
fun DuraSpeedScreen(
    allowed: Boolean,
    stoppedAtLabel: String?,
    returnedFromDuraSpeed: Boolean,
    onBack: () -> Unit,
    onOpenDuraSpeed: () -> Unit,
    onMarkAllowed: () -> Unit,
) {
    SkrivScreen(title = "Background delivery", onBack = onBack) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(20.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            if (!stoppedAtLabel.isNullOrBlank()) {
                TextMMD(
                    text = "DuraSpeed stopped Skriv at $stoppedAtLabel.",
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.Bold,
                )
            } else if (returnedFromDuraSpeed && !allowed) {
                TextMMD(
                    text = "Did you switch Skriv ON in DuraSpeed?",
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.Bold,
                )
            } else if (allowed) {
                TextMMD(
                    text = "Skriv is marked as allowed in DuraSpeed.",
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.Bold,
                )
            }

            TextMMD(
                text = "DuraSpeed can stop background apps a few minutes after the screen turns off, which can cause incoming texts to be missed unless Skriv is switched ON in DuraSpeed.",
                style = MaterialTheme.typography.bodyMedium,
            )

            TextMMD(
                text = "1. Tap Open DuraSpeed below\n2. Tap Open on the App info screen\n3. Switch Skriv ON",
                style = MaterialTheme.typography.bodyMedium,
                fontWeight = FontWeight.Bold,
            )

            PrimaryButton(
                text = "Open DuraSpeed",
                modifier = Modifier.fillMaxWidth(),
                onClick = onOpenDuraSpeed,
            )

            if (!allowed) {
                SecondaryButton(
                    text = "I've allowed Skriv",
                    modifier = Modifier.fillMaxWidth(),
                    onClick = onMarkAllowed,
                )
            }
        }
    }
}

@Composable
fun DesktopSyncScreen(
    state: UiSyncState,
    onBack: () -> Unit,
    onToggleSync: (Boolean) -> Unit,
    onToggleDirectOnly: (Boolean) -> Unit = {},
    onScanDesktopQr: () -> Unit = {},
    onBeginPairing: () -> Unit,
    onCancelPairing: () -> Unit,
    onCopyTicket: (String) -> Unit = {},
    onRevokePeer: (String) -> Unit,
) {
    SkrivScreen(title = "Desktop Sync", onBack = onBack) {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
            SwitchRow("Desktop sync", state.enabled, onToggleSync)

            if (state.enabled) {
                SwitchRow("Local / direct only", state.directOnly, onToggleDirectOnly)
                Column(
                    modifier = Modifier.fillMaxWidth().padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    TextMMD(
                        text = if (state.running) {
                            if (state.connectedCount > 0) {
                                val path = if (state.directPeers > 0) "Direct P2P" else "Relayed"
                                "Connected · $path"
                            } else if (state.directOnly) {
                                "Listening · Local only"
                            } else {
                                "Listening"
                            }
                        } else {
                            "Starting…"
                        },
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.Bold,
                    )
                    if (!state.statusNotice.isNullOrBlank()) {
                        TextMMD(
                            text = state.statusNotice,
                            style = MaterialTheme.typography.bodyMedium,
                            fontWeight = FontWeight.Bold,
                        )
                    }

                    if (state.pairingTicket != null) {
                        Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                            QrCodeView(state.pairingTicket, size = 210.dp)
                        }
                        TextMMD(
                            text = "Expires in ${state.pairingSecondsLeft}s",
                            style = MaterialTheme.typography.bodyMedium,
                            fontWeight = FontWeight.Bold,
                        )
                        Box(
                            modifier = Modifier
                                .fillMaxWidth()
                                .border(1.5.dp, LocalSkrivPalette.current.ink, RoundedCornerShape(6.dp))
                                .padding(10.dp),
                        ) {
                            SelectionContainer {
                                TextMMD(
                                    text = state.pairingTicket,
                                    style = MaterialTheme.typography.labelSmall,
                                )
                            }
                        }
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            PrimaryButton("Copy ticket", Modifier.weight(1f)) {
                                onCopyTicket(state.pairingTicket)
                            }
                            SecondaryButton("Cancel", Modifier.weight(1f), onClick = onCancelPairing)
                        }
                    } else {
                        PrimaryButton("Scan desktop QR", Modifier.fillMaxWidth(), onClick = onScanDesktopQr)
                        SecondaryButton("Show phone ticket", Modifier.fillMaxWidth(), onClick = onBeginPairing)
                    }
                }

                HorizontalDividerMMD()
                if (state.peers.isEmpty()) {
                    ListRow("Paired desktops", "None", bold = false)
                } else {
                    for (peer in state.peers) {
                        ListRow(
                            title = peer.name,
                            detail = "${peer.endpointId.take(12)}… · ${peer.lastSeenLabel}",
                        ) {
                            SecondaryButton("Revoke") { onRevokePeer(peer.endpointId) }
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun ScanDesktopQrScreen(
    onBack: () -> Unit,
    onScanned: (String) -> Unit,
    onUnavailable: () -> Unit,
) {
    SkrivScreen(title = "Scan desktop QR", onBack = onBack) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(horizontal = 16.dp, vertical = 8.dp),
        ) {
            TextMMD(
                text = "Point at the QR code in Skriv on your computer",
                style = MaterialTheme.typography.bodyMedium,
                modifier = Modifier.padding(bottom = 8.dp),
            )
            QrScanner(
                starting = "Starting camera…",
                onRead = { text ->
                    if (text.trim().startsWith("skriv-pair:")) {
                        onScanned(text.trim())
                        true
                    } else {
                        false
                    }
                },
                onUnavailable = onUnavailable,
                modifier = Modifier.weight(1f),
            )
        }
    }
}

/**
 * Gesture-scrollable E Ink photo picker reading device MediaStore photos newest-first.
 * Supports smooth touch scrolling and single or multi-photo selection without accidental taps.
 */
@Composable
fun PhotoPickerScreen(
    photos: List<UiGalleryPhoto>,
    loading: Boolean,
    loadThumbnail: suspend (UiGalleryPhoto) -> ImageBitmap?,
    onBack: () -> Unit,
    onOpenSystemFiles: () -> Unit,
    onConfirm: (List<UiGalleryPhoto>) -> Unit,
) {
    var selected by remember { mutableStateOf<List<Long>>(emptyList()) }

    SkrivScreen(
        title = "Photos",
        onBack = onBack,
        actions = {
            BarAction(SkrivIcons.File, "Browse files", onOpenSystemFiles)
        },
    ) {
        if (loading) {
            Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
                TextMMD("Loading photos…", style = MaterialTheme.typography.bodyLarge)
            }
        } else if (photos.isEmpty()) {
            Box(
                Modifier.weight(1f).fillMaxWidth().padding(24.dp),
                contentAlignment = Alignment.Center,
            ) {
                TextMMD("No photos found", style = MaterialTheme.typography.bodyLarge)
            }
        } else {
            LazyVerticalGrid(
                columns = GridCells.Fixed(3),
                modifier = Modifier.weight(1f).fillMaxWidth(),
                contentPadding = PaddingValues(4.dp),
                horizontalArrangement = Arrangement.spacedBy(4.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                gridItems(photos, key = { it.id }) { photo ->
                    val selIdx = selected.indexOf(photo.id)
                    val isSelected = selIdx >= 0
                    val thumb by produceState<ImageBitmap?>(null, photo.id) {
                        value = withContext(Dispatchers.IO) { loadThumbnail(photo) }
                    }
                    val palette = LocalSkrivPalette.current
                    Box(
                        Modifier
                            .aspectRatio(1f)
                            .border(if (isSelected) 3.dp else 1.dp, palette.ink)
                            .background(palette.canvas)
                            .clickable {
                                selected = if (isSelected) {
                                    selected - photo.id
                                } else {
                                    selected + photo.id
                                }
                            },
                    ) {
                        if (thumb != null) {
                            Image(
                                bitmap = thumb!!,
                                contentDescription = photo.displayName,
                                modifier = Modifier.fillMaxSize(),
                                contentScale = ContentScale.Crop,
                            )
                        }
                        if (isSelected) {
                            Box(
                                Modifier
                                    .align(Alignment.TopEnd)
                                    .padding(4.dp)
                                    .size(24.dp)
                                    .clip(CircleShape)
                                    .background(palette.ink)
                                    .border(1.5.dp, palette.canvas, CircleShape),
                                contentAlignment = Alignment.Center,
                            ) {
                                TextMMD(
                                    "${selIdx + 1}",
                                    style = MaterialTheme.typography.labelSmall,
                                    fontWeight = FontWeight.Bold,
                                    color = palette.canvas,
                                )
                            }
                        }
                    }
                }
            }
        }

        if (selected.isNotEmpty()) {
            val palette = LocalSkrivPalette.current
            HorizontalDividerMMD()
            Box(
                Modifier
                    .fillMaxWidth()
                    .background(palette.canvas)
                    .padding(12.dp),
            ) {
                PrimaryButton(
                    text = if (selected.size == 1) "Attach photo" else "Attach ${selected.size} photos",
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    val byId = photos.associateBy { it.id }
                    onConfirm(selected.mapNotNull { byId[it] })
                }
            }
        }
    }
}

@Composable
fun PhotoViewerScreen(
    attachment: UiAttachment,
    loadAttachmentBytes: suspend (String) -> ByteArray?,
    onBack: () -> Unit,
    saved: Boolean = false,
    onSave: (() -> Unit)? = null,
) {
    val bmp by produceState<ImageBitmap?>(null, attachment.partId) {
        value = withContext(Dispatchers.IO) {
            val bytes = loadAttachmentBytes(attachment.partId) ?: return@withContext null
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
        }
    }
    val palette = LocalSkrivPalette.current
    SkrivScreen(
        title = attachment.filename ?: "Photo",
        onBack = onBack,
        actions = {
            if (onSave != null) {
                BarAction(
                    icon = if (saved) SkrivIcons.Check else SkrivIcons.Download,
                    label = "Save photo",
                    onClick = onSave,
                )
            }
        },
    ) {
        Box(
            modifier = Modifier
                .fillMaxSize()
                .background(palette.canvas),
            contentAlignment = Alignment.Center,
        ) {
            if (bmp != null) {
                Image(
                    bitmap = bmp!!,
                    contentDescription = attachment.filename ?: "Photo",
                    modifier = Modifier.fillMaxSize(),
                    contentScale = ContentScale.Fit,
                )
            } else {
                TextMMD("Loading photo…", style = MaterialTheme.typography.bodyLarge)
            }
        }
    }
}

/**
 * Full-screen message action sheet opened on long-press of any bubble (text or media).
 * Full screen instead of an overlay popup so e-ink never ghosts.
 */
@Composable
fun MessageActionsScreen(
    message: UiMessage,
    onBack: () -> Unit,
    onReact: ((String) -> Unit)? = null,
    onCopy: () -> Unit,
    onRetry: (() -> Unit)? = null,
    onSavePhoto: ((UiAttachment) -> Unit)? = null,
    photoSaved: Boolean = false,
    onDelete: () -> Unit,
) {
    var confirmingDelete by remember { mutableStateOf(false) }
    val statusText = when {
        message.incoming -> null
        message.status == UiMessageStatus.Delivered -> "Delivered"
        message.status == UiMessageStatus.Sent -> "Sent"
        message.status == UiMessageStatus.Sending -> "Sending"
        message.status == UiMessageStatus.Failed -> "Not sent"
        else -> null
    }
    val label = listOfNotNull(
        "${message.dateLabel} ${message.timeLabel}".trim().takeIf { it.isNotEmpty() },
        statusText,
    ).joinToString(" · ")
    val firstPhoto = message.attachments.firstOrNull { it.mimeType.startsWith("image/") }
    val preview = when {
        message.body.isNotBlank() -> message.body
        firstPhoto != null -> firstPhoto.filename ?: "Photo"
        message.attachments.isNotEmpty() -> message.attachments.first().filename ?: "Attachment"
        else -> ""
    }

    SkrivScreen(title = "Message", onBack = onBack, label = label.takeIf { it.isNotEmpty() }) {
        if (preview.isNotEmpty()) {
            TextMMD(
                preview,
                Modifier.padding(16.dp),
                style = MaterialTheme.typography.bodyLarge,
                maxLines = 4,
                overflow = TextOverflow.Ellipsis,
            )
            HorizontalDividerMMD(thickness = 1.dp)
        }
        Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState())) {
            if (onReact != null) {
                val myEmojis = message.reactions.filter { it.byMe }.map { it.emoji }.toSet()
                Row(
                    Modifier
                        .fillMaxWidth()
                        .height(72.dp)
                        .padding(horizontal = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    listOf("❤️", "👍", "👎", "😂", "‼️", "❓").forEach { emoji ->
                        val active = emoji in myEmojis
                        Box(
                            Modifier
                                .weight(1f)
                                .height(52.dp)
                                .padding(horizontal = 2.dp)
                                .then(
                                    if (active) Modifier.border(2.dp, LocalSkrivPalette.current.ink, RoundedCornerShape(10.dp))
                                    else Modifier,
                                )
                                .clickable { onReact(emoji) },
                            contentAlignment = Alignment.Center,
                        ) {
                            TextMMD(emoji, style = MaterialTheme.typography.headlineMedium)
                        }
                    }
                }
                DottedDivider()
            }
            if (message.reactions.isNotEmpty()) {
                Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp)) {
                    TextMMD(
                        "REACTIONS",
                        style = MaterialTheme.typography.labelMedium,
                        fontWeight = FontWeight.Bold,
                    )
                    Spacer(Modifier.height(6.dp))
                    for (r in message.reactions) {
                        val who = if (r.senders.isNotEmpty()) {
                            r.senders.joinToString(", ")
                        } else if (r.byMe) {
                            "You"
                        } else {
                            "${r.count}"
                        }
                        Row(
                            Modifier.fillMaxWidth().padding(vertical = 4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            TextMMD(r.emoji, style = MaterialTheme.typography.titleMedium)
                            Spacer(Modifier.width(12.dp))
                            TextMMD(
                                who,
                                style = MaterialTheme.typography.bodyLarge,
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                }
                DottedDivider()
            }
            if (firstPhoto != null && onSavePhoto != null) {
                ListRow(
                    title = if (photoSaved) "Saved to Pictures" else "Save photo",
                    onClick = { onSavePhoto(firstPhoto) },
                ) {
                    Icon(
                        if (photoSaved) SkrivIcons.Check else SkrivIcons.Download,
                        null,
                        Modifier.size(24.dp),
                        tint = LocalSkrivPalette.current.ink,
                    )
                }
            }
            if (message.body.isNotBlank()) {
                ListRow("Copy", onClick = onCopy)
            }
            if (onRetry != null && !message.incoming && message.status == UiMessageStatus.Failed) {
                ListRow("Retry", onClick = onRetry)
            }
            ListRow(
                title = if (confirmingDelete) "Tap again to delete" else "Delete",
                onClick = {
                    if (confirmingDelete) onDelete() else confirmingDelete = true
                },
            )
        }
    }
}

/**
 * Full-screen conversation action menu opened on long-press of a thread in the list.
 */
@Composable
fun ChatActionsScreen(
    thread: UiThread,
    onBack: () -> Unit,
    onToggleRead: () -> Unit,
    onTogglePin: () -> Unit,
    onToggleMute: () -> Unit,
    onToggleArchive: () -> Unit,
    onDelete: () -> Unit,
) {
    var deleting by remember { mutableStateOf(false) }
    val unread = thread.unreadCount > 0
    SkrivScreen(title = thread.title, onBack = onBack) {
        if (!thread.archived) {
            ListRow(
                title = if (unread) "Mark read" else "Mark unread",
                icon = if (unread) SkrivIcons.Check else SkrivIcons.Mail,
                onClick = onToggleRead,
            )
            ListRow(
                title = if (thread.pinned) "Unpin chat" else "Pin chat",
                icon = SkrivIcons.Pin,
                onClick = onTogglePin,
            )
            ListRow(
                title = if (thread.muted) "Unmute" else "Mute",
                icon = if (thread.muted) SkrivIcons.Bell else SkrivIcons.Mute,
                onClick = onToggleMute,
            )
        }
        ListRow(
            title = if (thread.archived) "Unarchive" else "Archive",
            icon = SkrivIcons.Archive,
            onClick = onToggleArchive,
        )
        ListRow(
            title = if (deleting) "Tap again to delete" else "Delete",
            icon = SkrivIcons.Trash,
            onClick = { if (deleting) onDelete() else deleting = true },
        )
    }
}
