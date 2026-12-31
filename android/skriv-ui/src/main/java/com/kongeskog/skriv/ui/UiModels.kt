package com.kongeskog.skriv.ui

data class UiAttachment(
    val partId: String,
    val mimeType: String,
    val filename: String?,
    val sizeBytes: Long,
)

data class UiDraftAttachment(
    val id: String,
    val mimeType: String,
    val filename: String,
    val sizeBytes: Long,
)

data class UiThread(
    val id: Long,
    val recipients: List<String>,
    val title: String,
    val snippet: String,
    val timeLabel: String,
    val lastMsgMs: Long,
    val unreadCount: Int,
    val isGroup: Boolean,
    val pinned: Boolean = false,
    val muted: Boolean = false,
    val archived: Boolean = false,
)

enum class UiMessageStatus { Sending, Sent, Delivered, Failed, Received }

data class UiReaction(
    val emoji: String,
    val count: Int,
    val byMe: Boolean = false,
    val senders: List<String> = emptyList(),
)

data class UiMessage(
    val id: String,
    val threadId: Long,
    val sender: String,
    val senderName: String?,
    val body: String,
    val timeLabel: String,
    val dateLabel: String,
    val timestampMs: Long,
    val incoming: Boolean,
    val isMms: Boolean,
    val status: UiMessageStatus,
    val attachments: List<UiAttachment> = emptyList(),
    val reactions: List<UiReaction> = emptyList(),
)

data class UiContact(
    val name: String,
    val phoneDisplay: String,
    val phoneNormalized: String,
)

data class UiSearchHit(
    val msgId: String,
    val threadId: Long,
    val threadTitle: String,
    val body: String,
    val timeLabel: String,
)

data class UiPairedPeer(
    val endpointId: String,
    val name: String,
    val lastSeenLabel: String,
)

data class UiSyncState(
    val enabled: Boolean,
    val running: Boolean,
    val endpointId: String,
    val connectedCount: Int,
    val directPeers: Int = 0,
    val directOnly: Boolean = false,
    val pairingTicket: String? = null,
    val pairingSecondsLeft: Int = 0,
    val statusNotice: String? = null,
    val peers: List<UiPairedPeer> = emptyList(),
)

data class UiSimSlot(
    val subscriptionId: Int,
    val label: String,
)

data class UiGalleryPhoto(
    val id: Long,
    val uriString: String,
    val displayName: String,
    val mimeType: String,
)

data class UiSettings(
    val isDefaultSmsApp: Boolean,
    val desktopSyncEnabled: Boolean,
    val desktopConnectedCount: Int,
    val notificationsEnabled: Boolean,
    val appearanceLabel: String = "System",
    val duraSpeedPresent: Boolean = false,
    val duraSpeedAllowed: Boolean = false,
    val sims: List<UiSimSlot> = emptyList(),
    val selectedSimId: Int = -1,
    val versionLabel: String = "0.1.0",
)
