package org.miligram.app

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.miligram_core.AuthState
import uniffi.miligram_core.ChatDetails
import uniffi.miligram_core.ChatKind
import uniffi.miligram_core.ChatSortMode
import uniffi.miligram_core.ChatSummary
import uniffi.miligram_core.ClientConfig
import uniffi.miligram_core.CoreEvent
import uniffi.miligram_core.CoreEventListener
import uniffi.miligram_core.CoreSnapshot
import uniffi.miligram_core.MediaKind
import uniffi.miligram_core.MessageDeliveryState
import uniffi.miligram_core.MessageItem
import uniffi.miligram_core.MiligramClient
import uniffi.miligram_core.MiligramException
import uniffi.miligram_core.UserPreferences
import java.io.File
import java.util.Locale
import kotlin.math.abs

enum class NotificationMode(val shortLabel: String) {
    UNIFIED_PUSH("UP"),
    FOREGROUND_SYNC("FGS"),
    NONE("Off"),
}

data class PushEndpointInfo(
    val url: String,
    val p256dh: String,
    val auth: String,
)

data class StoredCredentials(
    val apiId: Int,
    val apiHash: String,
    val useTestDc: Boolean,
)

/** Pure helpers kept decoupled from Android Context for direct JVM unit testing. */
object MiligramLogic {
    fun nextSortMode(current: ChatSortMode): ChatSortMode = when (current) {
        ChatSortMode.DEFAULT -> ChatSortMode.UNREAD_FIRST
        ChatSortMode.UNREAD_FIRST -> ChatSortMode.ALPHABETICAL
        ChatSortMode.ALPHABETICAL -> ChatSortMode.PINNED_THEN_UNREAD
        ChatSortMode.PINNED_THEN_UNREAD -> ChatSortMode.DEFAULT
    }

    fun sortModeLabel(mode: ChatSortMode): String = when (mode) {
        ChatSortMode.DEFAULT -> "Sort: Default"
        ChatSortMode.UNREAD_FIRST -> "Sort: Unread"
        ChatSortMode.ALPHABETICAL -> "Sort: A-Z"
        ChatSortMode.PINNED_THEN_UNREAD -> "Sort: Pin+Unread"
    }

    fun resolveInitialCredentials(
        savedApiId: Int,
        savedApiHash: String,
        savedUseTestDc: Boolean?,
        buildApiId: Int,
        buildApiHash: String,
        buildUseTestDc: Boolean,
    ): StoredCredentials = if (buildApiId > 0 && buildApiHash.isNotBlank()) {
        // Build-time credentials (repo `.env`) always win over anything saved on the device.
        StoredCredentials(buildApiId, buildApiHash, buildUseTestDc)
    } else {
        StoredCredentials(
            apiId = savedApiId,
            apiHash = savedApiHash,
            useTestDc = savedUseTestDc ?: buildUseTestDc,
        )
    }

    fun formatError(error: Throwable): String = when (error) {
        is MiligramException.MissingCredentials -> "Missing Telegram API credentials: ${error.reason}"
        is MiligramException.TdlibUnavailable -> "TDLib unavailable: ${error.detail}"
        is MiligramException.TdlibException -> "TDLib error (${error.code}): ${error.errorMessage}"
        is MiligramException.InvalidState -> "Invalid state: expected ${error.expected}, got ${error.actual}"
        is MiligramException.NotStarted -> "Client is not started."
        is MiligramException.Shutdown -> "Client has shut down."
        is MiligramException.Serialization -> "Serialization error: ${error.detail}"
        is MiligramException.Io -> "I/O error: ${error.detail}"
        else -> error.message ?: error.javaClass.simpleName
    }

    private val avatarColors = intArrayOf(
        0xFFC94A54.toInt(),
        0xFFB85D19.toInt(),
        0xFF6D4EC9.toInt(),
        0xFF2E7D4F.toInt(),
        0xFF197A82.toInt(),
        0xFF2563B8.toInt(),
        0xFFB53D7B.toInt(),
        0xFF7B5E57.toInt(),
    )

    fun initials(name: String): String {
        val parts = name.trim().split(Regex("\\s+")).filter { it.isNotEmpty() }
        if (parts.isEmpty()) return "?"
        val first = parts[0].first().uppercaseChar()
        return if (parts.size >= 2) "$first${parts[1].first().uppercaseChar()}" else "$first"
    }

    fun avatarColor(seed: Long): Int = avatarColors[(abs(seed) % avatarColors.size).toInt()]

    fun chatKindLabel(kind: ChatKind): String = when (kind) {
        is ChatKind.Private -> "Private chat"
        is ChatKind.BasicGroup -> "Group"
        is ChatKind.Supergroup -> "Supergroup"
        is ChatKind.Channel -> "Channel"
        is ChatKind.Secret -> "Secret chat"
    }

    fun chatSubtitle(chat: ChatSummary): String =
        chat.typingStatus?.takeIf { it.isNotBlank() }
            ?: chat.statusSubtitle.takeIf { it.isNotBlank() }
            ?: chatKindLabel(chat.kind)

    fun chatPreviewText(chat: ChatSummary): String = when {
        !chat.typingStatus.isNullOrBlank() -> chat.typingStatus!!
        !chat.draftText.isNullOrBlank() -> "Draft: ${chat.draftText}"
        chat.lastMessagePreview.isNotBlank() -> chat.lastMessagePreview
        else -> "No messages yet"
    }

    fun messageMetaText(msg: MessageItem, timeText: String): String {
        val edited = if (msg.isEdited) " (edited)" else ""
        if (!msg.isOutgoing) return "$timeText$edited"
        val tick = when (val st = msg.deliveryState) {
            is MessageDeliveryState.Sending -> " ⏳"
            is MessageDeliveryState.Sent -> if (msg.isRead) " ✓✓" else " ✓"
            is MessageDeliveryState.Failed -> " ! ${st.reason}"
        }
        return "$timeText$edited$tick"
    }

    fun shouldSendTyping(lastSentMs: Long, nowMs: Long, intervalMs: Long = 4_000L): Boolean =
        nowMs - lastSentMs >= intervalMs

    fun isImageMime(mimeType: String?): Boolean =
        mimeType?.startsWith("image/", ignoreCase = true) == true

    fun mediaDisplayLabel(
        msg: MessageItem,
        isDownloaded: Boolean,
        isDownloading: Boolean,
        sizeLabel: String = "",
    ): String {
        val sizePart = if (sizeLabel.isNotBlank()) " $sizeLabel" else ""
        if (msg.mediaKind == MediaKind.VIDEO ||
            msg.mediaKind == MediaKind.ANIMATION ||
            msg.mediaKind == MediaKind.VIDEO_NOTE
        ) {
            return when {
                isDownloaded -> "▶ Play$sizePart"
                isDownloading -> "⏳ Downloading...$sizePart"
                else -> "▶ Download$sizePart"
            }
        }
        val icon = when (msg.mediaKind) {
            MediaKind.PHOTO -> "📷"
            MediaKind.DOCUMENT -> "📄"
            MediaKind.AUDIO -> "🎵"
            MediaKind.VOICE -> "🎤"
            MediaKind.STICKER -> "✨"
            MediaKind.NONE -> ""
            MediaKind.VIDEO, MediaKind.VIDEO_NOTE, MediaKind.ANIMATION -> "🎬"
        }
        val name = msg.mediaFileName?.takeIf { it.isNotBlank() }
            ?: msg.mediaKind.name.lowercase(Locale.ROOT).replace('_', ' ')
        val state = when {
            isDownloaded -> "Open"
            isDownloading -> "Downloading..."
            else -> "Download"
        }
        val parts = buildList {
            add("$icon $name")
            if (sizeLabel.isNotBlank()) add(sizeLabel)
            add(state)
        }
        return parts.joinToString(" · ")
    }

    /** Map a UTF-8 byte offset (from Rust/TDLib spans) to a Kotlin UTF-16 char index safely. */
    fun utf8ByteOffsetToCharIndex(str: String, byteOffset: Int): Int {
        if (byteOffset <= 0 || str.isEmpty()) return 0
        var bytes = 0
        var i = 0
        val len = str.length
        while (i < len && bytes < byteOffset) {
            val c = str[i]
            val cp = if (Character.isHighSurrogate(c) && i + 1 < len && Character.isLowSurrogate(str[i + 1])) {
                Character.toCodePoint(c, str[i + 1])
            } else {
                c.code
            }
            val charLen = if (cp > 0xFFFF) 2 else 1
            val utf8Len = when {
                cp <= 0x7F -> 1
                cp <= 0x7FF -> 2
                cp <= 0xFFFF -> 3
                else -> 4
            }
            if (bytes + utf8Len > byteOffset) break
            bytes += utf8Len
            i += charLen
        }
        return i
    }

    fun normalizeLinkUrl(raw: String): String {
        val trimmed = raw.trim()
        if (trimmed.isEmpty()) return ""
        val lower = trimmed.lowercase(Locale.ROOT)
        return if (lower.startsWith("http://") ||
            lower.startsWith("https://") ||
            lower.startsWith("mailto:") ||
            lower.startsWith("tg://")
        ) {
            trimmed
        } else {
            "https://$trimmed"
        }
    }

    /** Oldest server-side (positive) message id; local pending messages have id <= 0. */
    fun oldestServerMessageId(messages: List<MessageItem>): Long? =
        messages.filter { it.id > 0 }.minOfOrNull { it.id }

    fun formatMediaCounts(details: ChatDetails): String = buildList {
        if (details.photoCount > 0u) add("${details.photoCount} photos")
        if (details.videoCount > 0u) add("${details.videoCount} videos")
        if (details.fileCount > 0u) add("${details.fileCount} files")
        if (details.audioCount > 0u) add("${details.audioCount} audio")
        if (details.linkCount > 0u) add("${details.linkCount} links")
        if (details.pollCount > 0u) add("${details.pollCount} polls")
    }.joinToString(" · ")

    /**
     * INVARIANT: Never change these paths without migrating existing sessions — changing
     * TDLib's `database_directory` logs users out across app updates.
     */
    fun tdlibDirs(baseDir: File, useTestDc: Boolean): Pair<File, File> {
        val dcDir = File(baseDir, if (useTestDc) "test_dc" else "prod_dc")
        return File(dcDir, "tdlib-db") to File(dcDir, "tdlib-files")
    }

    /** One-time move of a legacy non-empty TDLib dir into its DC-scoped target without losing data. */
    fun migrateLegacyDir(legacy: File, target: File) {
        if (!legacy.isDirectory || legacy.list().isNullOrEmpty()) return
        target.parentFile?.mkdirs()
        if (target.exists()) target.deleteRecursively()
        if (!legacy.renameTo(target)) {
            if (legacy.copyRecursively(target, overwrite = true)) {
                legacy.deleteRecursively()
            }
        }
    }
}

/**
 * Process-scoped session bridging UniFFI [MiligramClient], UnifiedPush, Foreground Sync,
 * and [MainActivity] on the Main thread.
 */
object MiligramSession {
    private const val PREFS_NAME = "miligram_prefs"
    private const val KEY_API_ID = "api_id"
    private const val KEY_API_HASH = "api_hash"
    private const val KEY_USE_TEST_DC = "use_test_dc"
    private const val KEY_AMOLED_BLACK = "amoled_black"
    private const val KEY_ANIMATIONS = "animations_enabled"
    private const val KEY_SORT_MODE = "chat_sort_mode"
    private const val KEY_DELETE_FOR_ALL = "delete_for_all"
    private const val KEY_FORWARD_WITHOUT_SENDER = "forward_without_sender"
    private const val KEY_EXACT_TIMESTAMPS = "exact_timestamps"

    const val CHANNEL_MESSAGES = "miligram_messages"
    const val CHANNEL_SYNC = "miligram_sync"

    private val mainHandler = Handler(Looper.getMainLooper())
    val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    @Volatile
    var client: MiligramClient? = null
        private set

    @Volatile
    var notificationMode: NotificationMode = NotificationMode.NONE
        private set

    @Volatile
    var notificationDetail: String = ""
        private set

    @Volatile
    private var pendingPushEndpoint: PushEndpointInfo? = null

    @Volatile
    private var lastAuthState: AuthState = AuthState.Uninitialized

    @Volatile
    private var uiListener: CoreEventListener? = null

    @Volatile
    private var statusListener: (() -> Unit)? = null

    @Volatile
    private var appContext: Context? = null

    private val connectMutex = Mutex()

    private val coreListener = object : CoreEventListener {
        override fun onEvent(event: CoreEvent) {
            when (event) {
                is CoreEvent.AuthStateChanged -> {
                    lastAuthState = event.state
                    if (event.state is AuthState.Ready) {
                        flushPendingWebPush()
                        scope.launch {
                            runCatching { client?.getMe() }
                            runCatching { client?.loadChats(50u) }
                        }
                    }
                }
                is CoreEvent.NotificationReceived -> {
                    val ctx = appContext
                    if (ctx != null && uiListener == null) {
                        postMessageNotification(ctx, event.chatId, event.title, event.body)
                    }
                }
                is CoreEvent.NotificationCleared -> {
                    appContext?.let { cancelMessageNotification(it, event.chatId) }
                }
                else -> Unit
            }
            mainHandler.post { uiListener?.onEvent(event) }
        }
    }

    fun init(context: Context) {
        if (appContext == null) {
            appContext = context.applicationContext
            if (notificationDetail.isEmpty()) notificationDetail = context.getString(R.string.notif_initializing)
            ensureNotificationChannels(context.applicationContext)
        }
    }

    private fun str(id: Int, vararg args: Any): String = appContext?.getString(id, *args).orEmpty()

    fun attachUi(listener: CoreEventListener?, onStatusChanged: (() -> Unit)?) {
        uiListener = listener
        statusListener = onStatusChanged
    }

    fun loadCredentials(context: Context): StoredCredentials {
        val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        val hasUseTestDc = prefs.contains(KEY_USE_TEST_DC)
        return MiligramLogic.resolveInitialCredentials(
            savedApiId = prefs.getInt(KEY_API_ID, 0),
            savedApiHash = prefs.getString(KEY_API_HASH, "").orEmpty(),
            savedUseTestDc = if (hasUseTestDc) prefs.getBoolean(KEY_USE_TEST_DC, BuildConfig.USE_TEST_DC) else null,
            buildApiId = BuildConfig.MILIGRAM_API_ID,
            buildApiHash = BuildConfig.MILIGRAM_API_HASH,
            buildUseTestDc = BuildConfig.USE_TEST_DC,
        )
    }

    fun saveCredentials(context: Context, apiId: Int, apiHash: String, useTestDc: Boolean) {
        context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE).edit()
            .putInt(KEY_API_ID, apiId)
            .putString(KEY_API_HASH, apiHash.trim())
            .putBoolean(KEY_USE_TEST_DC, useTestDc)
            .apply()
    }

    fun isAnimationsEnabled(context: Context): Boolean =
        context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            .getBoolean(KEY_ANIMATIONS, false)

    fun setAnimationsEnabled(context: Context, enabled: Boolean) {
        context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE).edit()
            .putBoolean(KEY_ANIMATIONS, enabled)
            .apply()
    }

    fun loadPreferences(context: Context): UserPreferences {
        val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        val sortOrdinal = prefs.getInt(KEY_SORT_MODE, ChatSortMode.DEFAULT.ordinal)
        val sortMode = ChatSortMode.entries.getOrElse(sortOrdinal) { ChatSortMode.DEFAULT }
        return UserPreferences(
            defaultDeleteForEveryone = prefs.getBoolean(KEY_DELETE_FOR_ALL, true),
            forwardWithoutSender = prefs.getBoolean(KEY_FORWARD_WITHOUT_SENDER, true),
            showExactTimestamps = prefs.getBoolean(KEY_EXACT_TIMESTAMPS, true),
            chatSortMode = sortMode,
            amoledBlackTheme = prefs.getBoolean(KEY_AMOLED_BLACK, false),
        )
    }

    fun savePreferences(context: Context, userPrefs: UserPreferences) {
        context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE).edit()
            .putBoolean(KEY_AMOLED_BLACK, userPrefs.amoledBlackTheme)
            .putInt(KEY_SORT_MODE, userPrefs.chatSortMode.ordinal)
            .putBoolean(KEY_DELETE_FOR_ALL, userPrefs.defaultDeleteForEveryone)
            .putBoolean(KEY_FORWARD_WITHOUT_SENDER, userPrefs.forwardWithoutSender)
            .putBoolean(KEY_EXACT_TIMESTAMPS, userPrefs.showExactTimestamps)
            .apply()
        client?.updatePreferences(userPrefs)
    }

    fun updateNotificationMode(mode: NotificationMode, detail: String) {
        notificationMode = mode
        notificationDetail = detail
        mainHandler.post { statusListener?.invoke() }
    }

    /**
     * Cold-start entry for Activity, push and sync service: reuse the live client or reconnect with
     * stored credentials (TDLib resumes the logged-in session from its DB dir). Null if no credentials.
     */
    suspend fun ensureConnected(context: Context): MiligramClient? = connectMutex.withLock {
        client?.let { return@withLock it }
        val creds = loadCredentials(context)
        if (creds.apiId <= 0 || creds.apiHash.isBlank()) return@withLock null
        connectLocked(context, creds.apiId, creds.apiHash, creds.useTestDc).getOrNull()
        client
    }

    /** Create & start the UniFFI [MiligramClient] off the main thread. */
    suspend fun connect(
        context: Context,
        apiId: Int,
        apiHash: String,
        useTestDc: Boolean,
    ): Result<CoreSnapshot> = connectMutex.withLock { connectLocked(context, apiId, apiHash, useTestDc) }

    private suspend fun connectLocked(
        context: Context,
        apiId: Int,
        apiHash: String,
        useTestDc: Boolean,
    ): Result<CoreSnapshot> = runCatching {
        init(context)
        val appCtx = context.applicationContext

        client?.let { old ->
            runCatching { old.shutdown() }
            runCatching { old.close() }
            client = null
        }

        val (dbDir, filesDir) = MiligramLogic.tdlibDirs(appCtx.filesDir, useTestDc)
        // One-time migration from the pre-DC-split flat layout (filesDir/tdlib-db) into prod_dc.
        if (!useTestDc) {
            MiligramLogic.migrateLegacyDir(File(appCtx.filesDir, "tdlib-db"), dbDir)
            MiligramLogic.migrateLegacyDir(File(appCtx.filesDir, "tdlib-files"), filesDir)
        }
        dbDir.mkdirs()
        filesDir.mkdirs()

        val config = ClientConfig(
            apiId = apiId,
            apiHash = apiHash.trim(),
            databaseDirectory = dbDir.absolutePath,
            filesDirectory = filesDir.absolutePath,
            databaseEncryptionKey = "",
            useTestDc = useTestDc,
            systemLanguageCode = Locale.getDefault().language.ifBlank { "en" },
            deviceModel = "${Build.MANUFACTURER} ${Build.MODEL}".trim(),
            systemVersion = "Android ${Build.VERSION.RELEASE}",
            applicationVersion = BuildConfig.VERSION_NAME,
            tdjsonLibraryPath = null,
        )

        val newClient = MiligramClient(config)
        newClient.registerEventListener(coreListener)
        newClient.updatePreferences(loadPreferences(appCtx))
        newClient.start()

        client = newClient
        saveCredentials(appCtx, apiId, apiHash, useTestDc)
        val snap = newClient.snapshot()
        lastAuthState = snap.authState
        if (snap.authState is AuthState.Ready) {
            flushPendingWebPush()
        }
        snap
    }

    fun onUnifiedPushEndpoint(endpoint: PushEndpointInfo) {
        pendingPushEndpoint = endpoint
        updateNotificationMode(NotificationMode.UNIFIED_PUSH, str(R.string.notif_up_ready))
        flushPendingWebPush()
    }

    private fun flushPendingWebPush() {
        val activeClient = client ?: return
        val endpoint = pendingPushEndpoint ?: return
        if (lastAuthState !is AuthState.Ready) return
        if (endpoint.p256dh.isBlank() || endpoint.auth.isBlank()) {
            // shortcut: TDLib deviceTokenWebPush requires WebPush encryption keys (p256dh + auth); skip registration if distributor omitted them
            updateNotificationMode(NotificationMode.UNIFIED_PUSH, str(R.string.notif_up_missing_keys))
            return
        }
        scope.launch {
            runCatching {
                activeClient.registerWebPush(endpoint.url, endpoint.p256dh, endpoint.auth)
            }.onSuccess { receiverId ->
                updateNotificationMode(NotificationMode.UNIFIED_PUSH, "UnifiedPush #$receiverId")
            }.onFailure { err ->
                updateNotificationMode(
                    NotificationMode.UNIFIED_PUSH,
                    str(R.string.notif_up_reg_error, MiligramLogic.formatError(err)),
                )
            }
        }
    }

    /** Best-effort chat refresh triggered by network recovery, Doze exit, or incoming push wake. */
    fun requestSyncRefresh() {
        val activeClient = client ?: return
        if (lastAuthState !is AuthState.Ready) return
        scope.launch {
            runCatching { activeClient.loadChats(30u) }
        }
    }

    fun ensureNotificationChannels(context: Context) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val nm = context.getSystemService(NotificationManager::class.java) ?: return
        val msgChannel = NotificationChannel(
            CHANNEL_MESSAGES,
            context.getString(R.string.messages_channel_name),
            NotificationManager.IMPORTANCE_HIGH,
        )
        val syncChannel = NotificationChannel(
            CHANNEL_SYNC,
            context.getString(R.string.sync_channel_name),
            NotificationManager.IMPORTANCE_LOW,
        ).apply { setShowBadge(false) }
        nm.createNotificationChannel(msgChannel)
        nm.createNotificationChannel(syncChannel)
    }

    fun postMessageNotification(context: Context, chatId: Long, title: String, body: String) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            return
        }
        ensureNotificationChannels(context)
        val openIntent = Intent(context, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val pi = PendingIntent.getActivity(
            context,
            0,
            openIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val notif = NotificationCompat.Builder(context, CHANNEL_MESSAGES)
            .setSmallIcon(R.drawable.ic_launcher_foreground)
            .setContentTitle(title.ifBlank { context.getString(R.string.app_name) })
            .setContentText(body.ifBlank { context.getString(R.string.new_message) })
            .setAutoCancel(true)
            .setContentIntent(pi)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .build()
        NotificationManagerCompat.from(context).notify(chatId.hashCode(), notif)
    }

    fun cancelMessageNotification(context: Context, chatId: Long) {
        NotificationManagerCompat.from(context).cancel(chatId.hashCode())
    }

    fun currentSnapshot(): CoreSnapshot? = client?.snapshot()
    fun cachedMessages(chatId: Long): List<MessageItem> = client?.messagesForChat(chatId).orEmpty()
    fun cachedTopicMessages(chatId: Long, topicId: Int): List<MessageItem> =
        client?.messagesForTopic(chatId, topicId).orEmpty()
    fun cachedChats(): List<ChatSummary> = client?.snapshot()?.chats.orEmpty()
}
