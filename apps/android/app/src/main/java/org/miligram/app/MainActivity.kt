package org.miligram.app

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.ColorStateList
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.Drawable
import android.graphics.drawable.InsetDrawable
import android.graphics.drawable.RippleDrawable
import android.media.AudioAttributes
import android.media.MediaPlayer
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.OpenableColumns
import android.text.Editable
import android.text.InputType
import android.text.TextUtils
import android.text.TextWatcher
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.animation.PathInterpolator
import android.webkit.MimeTypeMap
import android.widget.ArrayAdapter
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ListView
import android.widget.PopupMenu
import android.widget.ScrollView
import android.widget.Switch
import android.widget.TextView
import android.widget.Toast
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.recyclerview.widget.DefaultItemAnimator
import androidx.recyclerview.widget.LinearLayoutManager
import androidx.recyclerview.widget.RecyclerView
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.miligram.app.push.MiligramPushService
import uniffi.miligram_core.AuthState
import uniffi.miligram_core.ChatDetails
import uniffi.miligram_core.ChatFolderSummary
import uniffi.miligram_core.ChatKind
import uniffi.miligram_core.ChatSummary
import uniffi.miligram_core.CoreEvent
import uniffi.miligram_core.CoreSnapshot
import uniffi.miligram_core.CoreEventListener
import uniffi.miligram_core.ForumTopicSummary
import uniffi.miligram_core.GroupMemberItem
import uniffi.miligram_core.MediaKind
import uniffi.miligram_core.MessageItem
import uniffi.miligram_core.MessageReactionItem
import uniffi.miligram_core.MiligramException
import uniffi.miligram_core.UserPreferences
import uniffi.miligram_core.UserProfile
import java.io.File
import java.util.Locale

/**
 * Pure programmatic Android Views activity (no Compose, no WebView, no XML layouts).
 * Optimized for instant cold start and 60Hz flat-RecyclerView scrolling on Galaxy S9+ (API 33).
 */
class MainActivity : Activity(), CoreEventListener {

    private lateinit var palette: ThemePalette
    private lateinit var userPrefs: UserPreferences

    private lateinit var rootContainer: FrameLayout
    private lateinit var loginView: ScrollView
    private lateinit var chatListView: LinearLayout
    private lateinit var topicsView: LinearLayout
    private lateinit var messageView: LinearLayout

    // Programmatic slide-out drawer
    private lateinit var drawerOverlay: FrameLayout
    private lateinit var drawerScrim: View
    private lateinit var drawerPanel: LinearLayout
    private lateinit var drawerHeader: LinearLayout
    private lateinit var drawerAvatarInitials: TextView
    private lateinit var drawerAvatarImg: ImageView
    private lateinit var drawerNameLabel: TextView
    private lateinit var drawerSubLabel: TextView
    private val drawerMenuItems = mutableListOf<TextView>()

    // Login controls
    private lateinit var loginTitle: TextView
    private lateinit var loginNotice: TextView
    private lateinit var loginErrorBanner: TextView
    private lateinit var authStatusLabel: TextView
    private lateinit var apiIdInput: EditText
    private lateinit var apiHashInput: EditText
    private lateinit var useTestDcSwitch: Switch
    private lateinit var advancedToggle: TextView
    private lateinit var connectButton: Button
    private lateinit var stepContainer: LinearLayout
    private lateinit var stepHintLabel: TextView
    private lateinit var stepInput: EditText
    private lateinit var stepSubmitButton: Button

    // Chat list controls
    private lateinit var chatTopBar: LinearLayout
    private lateinit var drawerButton: Button
    private lateinit var chatTitleLabel: TextView
    private lateinit var notifBadge: TextView
    private lateinit var globalSearchToggle: Button
    private lateinit var globalSearchBar: LinearLayout
    private lateinit var globalSearchInput: EditText
    private lateinit var globalSearchClose: Button
    private lateinit var folderScroll: HorizontalScrollView
    private lateinit var folderTabsRow: LinearLayout
    private lateinit var chatErrorBanner: TextView
    private lateinit var chatRecycler: RecyclerView
    private lateinit var chatAdapter: ChatListAdapter

    // Forum topics controls
    private lateinit var topicsTopBar: LinearLayout
    private lateinit var topicsBackButton: Button
    private lateinit var topicsTitleLabel: TextView
    private lateinit var topicsSubtitleLabel: TextView
    private lateinit var topicsInfoButton: Button
    private lateinit var topicsErrorBanner: TextView
    private lateinit var topicsRecycler: RecyclerView
    private lateinit var topicAdapter: ForumTopicListAdapter

    // Message view controls
    private lateinit var msgTopBar: LinearLayout
    private lateinit var backButton: Button
    private lateinit var msgChatTitle: TextView
    private lateinit var msgChatSubtitle: TextView
    private lateinit var msgSearchToggle: Button
    private lateinit var msgOverflowButton: Button
    private lateinit var msgSearchBar: LinearLayout
    private lateinit var msgSearchInput: EditText
    private lateinit var msgSearchRun: Button
    private lateinit var msgSearchClose: Button
    private lateinit var msgErrorBanner: TextView
    private lateinit var pinnedBar: LinearLayout
    private lateinit var pinnedTitle: TextView
    private lateinit var pinnedPreview: TextView
    private lateinit var pinnedListButton: Button
    private lateinit var msgRecycler: RecyclerView
    private lateinit var msgAdapter: MessageListAdapter
    private lateinit var composerContextBar: LinearLayout
    private lateinit var composerContextLabel: TextView
    private lateinit var composerContextCancel: Button
    private lateinit var composerBar: LinearLayout
    private lateinit var attachButton: Button
    private lateinit var composerInput: EditText
    private lateinit var sendButton: Button

    private val mainHandler = Handler(Looper.getMainLooper())
    private var currentAuthState: AuthState = AuthState.Uninitialized
    private var currentMe: UserProfile? = null
    private var chatFolders: List<ChatFolderSummary> = emptyList()
    private var activeFolder: FolderTab = FolderTab.All
    private var isGlobalSearchActive = false
    private var globalSearchRunnable: Runnable? = null

    private var activeForumChat: ChatSummary? = null
    private var activeTopicId: Int? = null
    private var activeTopic: ForumTopicSummary? = null
    private var activeChatId: Long? = null
    private var activeChat: ChatSummary? = null
    private var isMsgSearchActive = false
    private var replyingTo: MessageItem? = null
    private var editingMessage: MessageItem? = null
    private var suppressTypingWatcher = false
    private var lastTypingSentMs = 0L
    private var loadingOlder = false
    private var historyExhausted = false
    /** Pinned messages of the active chat, newest first; [pinnedIndex] is the one the bar shows. */
    private var pinnedMessages: List<MessageItem> = emptyList()
    private var pinnedIndex = 0

    private val resolvedFilePaths = HashMap<Int, String>()
    private val downloadingFileIds = HashSet<Int>()
    private val autoRequestedFiles = HashSet<Int>()

    private var drawerOpen = false
    /** User pref (default off): screen slides, drawer slide, list item animations, smooth scroll. */
    private var animationsOn = false
    private var notificationsConfigured = false

    /** Bumped on every chat-list submit so stale off-main folder fetches are dropped. */
    private var chatListGeneration = 0
    private var loadingMoreChats = false
    private var chatsExhausted = false
    private val hideErrorsRunnable = Runnable { clearErrors() }

    /** Saved chat/topic/composer state awaiting a hydrated chat cache (process death / recreation). */
    private var pendingRestore: Bundle? = null

    private sealed class FolderTab {
        object All : FolderTab()
        object Archive : FolderTab()
        data class Folder(val id: Int, val title: String) : FolderTab()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Edge-to-edge on every API level; the root insets listener below is the single source of truth.
        WindowCompat.setDecorFitsSystemWindows(window, false)
        MiligramSession.init(this)
        pendingRestore = savedInstanceState?.takeIf { it.containsKey(STATE_CHAT_ID) || it.containsKey(STATE_FORUM_CHAT_ID) }
        userPrefs = MiligramSession.loadPreferences(this)
        animationsOn = MiligramSession.isAnimationsEnabled(this)
        palette = ThemePalette.resolve(this, userPrefs.amoledBlackTheme)

        rootContainer = FrameLayout(this).apply {
            layoutParams = ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }

        // Apply system bar + IME insets so nothing overlaps bars or keyboard.
        ViewCompat.setOnApplyWindowInsetsListener(rootContainer) { v, insets ->
            val bars = insets.getInsets(
                WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.ime(),
            )
            v.setPadding(bars.left, bars.top, bars.right, bars.bottom)
            insets
        }

        loginView = buildLoginView()
        chatListView = buildChatListView()
        topicsView = buildTopicsView()
        messageView = buildMessageView()
        drawerOverlay = buildDrawerOverlay()

        rootContainer.addView(loginView)
        rootContainer.addView(chatListView)
        rootContainer.addView(topicsView)
        rootContainer.addView(messageView)
        rootContainer.addView(drawerOverlay)
        setContentView(rootContainer)

        applyTheme()
        // Snapshot is fetched off-main; show the likely screen until it lands.
        showScreen(if (MiligramSession.client != null) Screen.CHATS else Screen.LOGIN)
        hydrateFromSession()
        requestNotificationPermissionIfNeeded()

        MiligramSession.scope.launch {
            // ponytail: upload_* copies are kept for TDLib's async upload; swept after 24h on app start.
            val cutoff = System.currentTimeMillis() - 24 * 60 * 60 * 1000L
            cacheDir.listFiles { f -> f.name.startsWith("upload_") && f.lastModified() < cutoff }
                ?.forEach { it.delete() }
            if (MiligramSession.ensureConnected(applicationContext) != null) {
                withContext(Dispatchers.Main) { hydrateFromSession() }
            }
        }
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        // Manifest configChanges keeps the programmatic UI across rotation/resize/dark-mode; re-theme for uiMode.
        palette = ThemePalette.resolve(this, userPrefs.amoledBlackTheme)
        applyTheme()
        drawerOverlay.getChildAt(1)?.let { panel ->
            panel.layoutParams.width = dp((newConfig.screenWidthDp * 0.80f).toInt()).coerceAtMost(dp(300))
            panel.requestLayout()
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        activeChatId?.let { outState.putLong(STATE_CHAT_ID, it) }
        activeTopicId?.let { outState.putInt(STATE_TOPIC_ID, it) }
        activeForumChat?.let { outState.putLong(STATE_FORUM_CHAT_ID, it.id) }
        if (activeChatId != null) outState.putString(STATE_COMPOSER, composerInput.text.toString())
    }

    /** Reopen the chat/topic saved in [onSaveInstanceState] once it is in the chat cache. */
    private fun restorePendingState(chats: List<ChatSummary>) {
        val state = pendingRestore ?: return
        if (currentAuthState !is AuthState.Ready) return
        val chatId = if (state.containsKey(STATE_FORUM_CHAT_ID)) state.getLong(STATE_FORUM_CHAT_ID) else state.getLong(STATE_CHAT_ID)
        val chat = chats.firstOrNull { it.id == chatId } ?: return
        val composer = state.getString(STATE_COMPOSER)
        openChat(chat) // clears pendingRestore; forum chats land on the topic list
        if (!chat.isForum) {
            composer?.let { setComposerText(it) }
            return
        }
        if (!state.containsKey(STATE_TOPIC_ID)) return
        val topicId = state.getInt(STATE_TOPIC_ID)
        val client = MiligramSession.client ?: return
        MiligramSession.scope.launch {
            val topic = runCatching { client.getForumTopics(chat.id, 50u) }.getOrNull()
                ?.firstOrNull { it.forumTopicId == topicId }
            withContext(Dispatchers.Main) {
                if (topic != null && activeForumChat?.id == chat.id && activeChatId == null) {
                    openForumTopic(chat, topic)
                    composer?.let { setComposerText(it) }
                }
            }
        }
    }

    private fun setComposerText(text: String) {
        suppressTypingWatcher = true
        composerInput.setText(text)
        composerInput.setSelection(text.length)
        suppressTypingWatcher = false
    }

    override fun onStart() {
        super.onStart()
        MiligramSession.attachUi(this) { updateNotificationBadge() }
        hydrateFromSession()
    }

    override fun onStop() {
        saveActiveDraft()
        stopVoice()
        MiligramSession.attachUi(null, null)
        super.onStop()
    }

    @Suppress("DEPRECATION")
    override fun onBackPressed() {
        when {
            drawerOpen -> closeDrawer()
            activeChatId != null && isMsgSearchActive -> setMessageSearchVisible(false)
            activeChatId != null -> navigateBackFromMessages()
            activeForumChat != null -> {
                activeForumChat = null
                showScreen(Screen.CHATS)
            }
            isGlobalSearchActive -> setGlobalSearchVisible(false)
            else -> super.onBackPressed()
        }
    }

    private fun navigateBackFromMessages() {
        val chatId = activeChatId
        val forumChat = activeForumChat
        val inTopic = activeTopicId != null && forumChat != null
        if (chatId != null) closeActiveChat(chatId, keepForum = inTopic)
        if (inTopic) {
            showScreen(Screen.TOPICS)
            refreshForumTopics(forumChat!!.id)
        } else {
            showScreen(Screen.CHATS)
        }
    }

    @Suppress("DEPRECATION")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == REQ_PICK_ATTACHMENT && resultCode == RESULT_OK) {
            val uri = data?.data ?: return
            handlePickedAttachment(uri)
        }
    }

    private fun closeActiveChat(chatId: Long, keepForum: Boolean = false) {
        saveActiveDraft()
        setMessageSearchVisible(false)
        clearComposerContext(clearText = false)
        activeChatId = null
        activeChat = null
        activeTopicId = null
        activeTopic = null
        if (!keepForum) activeForumChat = null
        setPinnedMessages(emptyList())
        val client = MiligramSession.client ?: return
        MiligramSession.scope.launch { runCatching { client.closeChat(chatId) } }
    }

    private fun saveActiveDraft() {
        val chatId = activeChatId ?: return
        if (editingMessage != null || activeTopicId != null) return
        val client = MiligramSession.client ?: return
        val draft = composerInput.text.toString().trim()
        MiligramSession.scope.launch { runCatching { client.setDraft(chatId, draft) } }
    }

    private enum class Screen { LOGIN, CHATS, TOPICS, MESSAGES }

    private var currentScreen: Screen? = null

    /** Deeper screens slide in from the end over the previous one; going back slides them out. LOGIN is instant. */
    private fun showScreen(screen: Screen) {
        stopVoice() // leaving or switching chats ends playback
        if (screen != Screen.CHATS) closeDrawer()
        val prev = currentScreen
        if (prev == screen) return
        currentScreen = screen
        // Index == Screen.ordinal == z-order (added in this order), so deeper screens draw on top.
        val views = listOf(loginView, chatListView, topicsView, messageView)
        views.forEachIndexed { i, v ->
            v.animate().cancel() // drops pending end actions; end states are set right here instead
            v.translationX = 0f
            v.visibility = if (i == screen.ordinal) View.VISIBLE else View.GONE
        }
        val w = rootContainer.width.toFloat() * if (rootContainer.layoutDirection == View.LAYOUT_DIRECTION_RTL) -1 else 1
        if (!animationsOn || prev == null || prev == Screen.LOGIN || screen == Screen.LOGIN || w == 0f) return
        val incoming = views[screen.ordinal]
        val outgoing = views[prev.ordinal].apply { visibility = View.VISIBLE }
        val deeper = screen.ordinal > prev.ordinal
        val top = if (deeper) incoming else outgoing
        val under = if (deeper) outgoing else incoming
        top.translationX = if (deeper) w else 0f
        under.translationX = if (deeper) 0f else -w * PARALLAX
        val settle = Runnable { outgoing.visibility = View.GONE; outgoing.translationX = 0f }
        // Both carry it: whichever finishes last leaves the outgoing screen GONE at translationX 0.
        top.animate().translationX(if (deeper) 0f else w).setDuration(SCREEN_ANIM_MS).setInterpolator(EASE).withLayer()
            .withEndAction(settle)
        under.animate().translationX(if (deeper) -w * PARALLAX else 0f).setDuration(SCREEN_ANIM_MS).setInterpolator(EASE).withLayer()
            .withEndAction(settle)
    }

    /** Runs [fetch] (JNA marshalling of big lists) on the session IO scope, then [apply] on Main. */
    private fun <T> offMain(fetch: () -> T, apply: (T) -> Unit) {
        MiligramSession.scope.launch {
            val result = fetch()
            withContext(Dispatchers.Main) { if (!isDestroyed) apply(result) }
        }
    }

    /** Submits the cached history once fetched, unless the user moved on or a fresher list landed meanwhile. */
    private fun loadCachedMessages(chatId: Long, topicId: Int?, onSubmitted: () -> Unit = {}) {
        val shown = msgAdapter.items
        offMain({
            if (topicId != null) MiligramSession.cachedTopicMessages(chatId, topicId) else MiligramSession.cachedMessages(chatId)
        }) { list ->
            if (activeChatId != chatId || activeTopicId != topicId || msgAdapter.items !== shown) return@offMain
            msgAdapter.submit(list)
            onSubmitted()
        }
    }

    private fun hydrateFromSession() = offMain({ MiligramSession.currentSnapshot() }) { applySnapshot(it) }

    private fun applySnapshot(snap: CoreSnapshot?) {
        if (snap != null) {
            currentAuthState = snap.authState
            userPrefs = snap.preferences
            currentMe = snap.me
            chatFolders = snap.folders
            updateDrawerHeader()
            rebuildFolderTabs()
            if (!isGlobalSearchActive) refreshActiveFolderFromCache(snap.chats)
            updateAuthUi(snap.authState)
            if (snap.authState is AuthState.Ready) {
                ensureNotificationsConfigured()
                if (currentMe == null) {
                    MiligramSession.scope.launch { runCatching { MiligramSession.client?.getMe() } }
                }
                if (activeChatId != null) {
                    if (!isMsgSearchActive) loadCachedMessages(activeChatId!!, activeTopicId)
                    showScreen(Screen.MESSAGES)
                } else if (activeForumChat != null) {
                    showScreen(Screen.TOPICS)
                } else {
                    showScreen(Screen.CHATS)
                }
            } else {
                showScreen(Screen.LOGIN)
            }
        } else {
            showScreen(Screen.LOGIN)
            updateAuthUi(AuthState.Uninitialized)
        }
        updateNotificationBadge()
        if (snap != null) restorePendingState(snap.chats + snap.archivedChats)
    }

    private fun ensureNotificationsConfigured() {
        if (notificationsConfigured) return
        notificationsConfigured = true
        MiligramPushService.configureNotifications(this)
        updateNotificationBadge()
    }

    private fun requestNotificationPermissionIfNeeded() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            ActivityCompat.requestPermissions(
                this,
                arrayOf(Manifest.permission.POST_NOTIFICATIONS),
                REQ_POST_NOTIFICATIONS,
            )
        }
    }

    override fun onEvent(event: CoreEvent) {
        when (event) {
            is CoreEvent.AuthStateChanged -> {
                currentAuthState = event.state
                updateAuthUi(event.state)
                if (event.state is AuthState.Ready) {
                    clearErrors()
                    ensureNotificationsConfigured()
                    showScreen(
                        when {
                            activeChatId != null -> Screen.MESSAGES
                            activeForumChat != null -> Screen.TOPICS
                            else -> Screen.CHATS
                        },
                    )
                } else {
                    activeChatId = null
                    activeChat = null
                    activeForumChat = null
                    activeTopicId = null
                    activeTopic = null
                    currentMe = null
                    updateDrawerHeader()
                    showScreen(Screen.LOGIN)
                }
            }
            is CoreEvent.ProfileUpdated -> {
                currentMe = event.profile
                updateDrawerHeader()
            }
            is CoreEvent.FoldersUpdated -> {
                chatFolders = event.folders
                rebuildFolderTabs()
            }
            is CoreEvent.ChatListUpdated -> {
                if (!isGlobalSearchActive) {
                    refreshActiveFolderFromCache(event.chats)
                }
                if (pendingRestore != null) restorePendingState(event.chats)
                activeForumChat?.let { fc ->
                    withChat(fc.id, event.chats) { updated ->
                        if (activeForumChat?.id != updated.id) return@withChat
                        activeForumChat = updated
                        topicsTitleLabel.text = updated.title
                        topicsSubtitleLabel.text = MiligramLogic.chatSubtitle(updated)
                    }
                }
                activeChatId?.let { id ->
                    withChat(id, event.chats) { updated ->
                        if (activeChatId != updated.id) return@withChat
                        activeChat = updated
                        updateMessageHeader(updated)
                    }
                }
            }
            is CoreEvent.MessagesUpdated -> {
                if (event.chatId == activeChatId && !isMsgSearchActive) {
                    val tid = activeTopicId
                    submitMessages(if (tid != null) event.messages.filter { it.topicId == tid } else event.messages)
                }
            }
            is CoreEvent.MessageReceived -> {
                if (event.message.chatId == activeChatId && !isMsgSearchActive) {
                    val tid = activeTopicId
                    // The list itself is refreshed by the MessagesUpdated the core emits right after.
                    if (tid == null || event.message.topicId == tid) {
                        MiligramSession.client?.let { c ->
                            MiligramSession.scope.launch {
                                runCatching { c.markMessagesRead(event.message.chatId, listOf(event.message.id)) }
                            }
                        }
                    }
                }
            }
            is CoreEvent.FileUpdated -> {
                // Ignore background chunk progress events when the file is not yet complete locally.
                val path = event.localPath?.takeIf { it.isNotBlank() } ?: return
                downloadingFileIds.remove(event.fileId)
                resolvedFilePaths[event.fileId] = path
                ImageCache.evictPath(path)
                if (event.fileId == pendingVoiceFileId) {
                    pendingVoiceFileId = null
                    toggleVoice(event.fileId, path)
                }
                if (currentMe?.avatarFileId == event.fileId) {
                    updateDrawerHeader()
                }
                if (chatAdapter.hasFileId(event.fileId)) {
                    chatAdapter.notifyDataSetChanged()
                }
                if (activeChatId != null && msgAdapter.hasFileId(event.fileId)) {
                    msgAdapter.notifyDataSetChanged()
                }
            }
            is CoreEvent.TypingUpdated -> {
                if (event.chatId == activeChatId) {
                    val base = activeChat
                    if (event.status != null && event.status.isNotBlank()) {
                        msgChatSubtitle.text = event.status
                        msgChatSubtitle.setTextColor(palette.accent)
                    } else if (base != null) {
                        updateMessageHeader(base.copy(typingStatus = null))
                    }
                }
                if (!isGlobalSearchActive && chatAdapter.hasChatId(event.chatId)) {
                    refreshActiveFolderFromCache()
                }
            }
            is CoreEvent.ConnectionStateChanged -> {
                if (activeChatId == null) {
                    chatTitleLabel.text = if (event.state.equals("Ready", ignoreCase = true)) {
                        getString(R.string.app_name)
                    } else {
                        "${getString(R.string.app_name)} · ${event.state}"
                    }
                }
            }
            is CoreEvent.ErrorOccurred -> showError(event.message)
            is CoreEvent.PushRegistered -> updateNotificationBadge()
        }
    }

    // ---- View Builders (Programmatic, Flat) ----

    private fun buildLoginView(): ScrollView {
        val creds = MiligramSession.loadCredentials(this)
        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(Ui.XL), dp(Ui.XL), dp(Ui.XL), dp(Ui.XL))
        }

        loginTitle = TextView(this).apply {
            text = getString(R.string.app_name)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 26f)
            typeface = Typeface.DEFAULT_BOLD
        }
        col.addView(loginTitle)

        loginNotice = TextView(this).apply {
            text = getString(R.string.unofficial_notice)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            setPadding(0, dp(Ui.XS), 0, dp(Ui.L))
        }
        col.addView(loginNotice)

        loginErrorBanner = TextView(this).apply {
            visibility = View.GONE
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            setPadding(dp(Ui.GUTTER), dp(Ui.S), dp(Ui.GUTTER), dp(Ui.S))
            setOnClickListener { clearErrors() }
        }
        col.addView(loginErrorBanner, marginBottom(dp(Ui.M)))

        authStatusLabel = TextView(this).apply {
            text = getString(R.string.status_format, getString(R.string.auth_disconnected))
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            setPadding(0, 0, 0, dp(Ui.M))
        }
        col.addView(authStatusLabel)

        // Build-time credentials: hide API ID/Hash behind "Advanced"; the Test DC switch is debug-only.
        val hasBuildCreds = BuildConfig.MILIGRAM_API_ID > 0 && BuildConfig.MILIGRAM_API_HASH.isNotBlank()
        advancedToggle = TextView(this).apply {
            text = getString(R.string.advanced)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            minHeight = dp(48)
            gravity = Gravity.CENTER_VERTICAL
            visibility = if (hasBuildCreds) View.VISIBLE else View.GONE
            setOnClickListener {
                apiIdInput.visibility = View.VISIBLE
                apiHashInput.visibility = View.VISIBLE
                if (BuildConfig.DEBUG) useTestDcSwitch.visibility = View.VISIBLE
                visibility = View.GONE
            }
        }
        col.addView(advancedToggle)

        apiIdInput = EditText(this).apply {
            hint = getString(R.string.hint_api_id)
            if (hasBuildCreds) visibility = View.GONE
            inputType = InputType.TYPE_CLASS_NUMBER
            if (creds.apiId > 0) setText(creds.apiId.toString())
        }
        col.addView(apiIdInput, marginBottom(dp(Ui.M)))

        apiHashInput = EditText(this).apply {
            hint = getString(R.string.hint_api_hash)
            if (hasBuildCreds) visibility = View.GONE
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
            if (creds.apiHash.isNotBlank()) setText(creds.apiHash)
        }
        col.addView(apiHashInput, marginBottom(dp(Ui.M)))

        useTestDcSwitch = Switch(this).apply {
            text = getString(R.string.use_test_dc)
            isChecked = creds.useTestDc
            if (hasBuildCreds || !BuildConfig.DEBUG) visibility = View.GONE
            setPadding(0, dp(Ui.S), 0, dp(Ui.M))
        }
        col.addView(useTestDcSwitch)

        connectButton = Button(this).apply {
            text = getString(R.string.connect_tdlib)
            setOnClickListener { onConnectClicked() }
        }
        col.addView(connectButton, marginBottom(dp(Ui.XL)))

        stepContainer = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            visibility = View.GONE
        }
        stepHintLabel = TextView(this).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            setPadding(0, 0, 0, dp(Ui.S))
        }
        stepInput = EditText(this)
        stepSubmitButton = Button(this).apply {
            text = getString(R.string.submit)
            setOnClickListener { onAuthStepSubmitted() }
        }
        stepContainer.addView(stepHintLabel)
        stepContainer.addView(stepInput, marginBottom(dp(Ui.M)))
        stepContainer.addView(stepSubmitButton)
        col.addView(stepContainer)

        return ScrollView(this).apply {
            isFillViewport = true
            addView(
                col,
                ViewGroup.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.WRAP_CONTENT,
                ),
            )
        }
    }

    private fun buildChatListView(): LinearLayout {
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }

        chatTopBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(Ui.GUTTER), dp(Ui.S), dp(Ui.GUTTER), dp(Ui.S))
        }

        drawerButton = compactButton("☰", R.string.cd_menu) { openDrawer() }
        chatTopBar.addView(drawerButton, marginEnd(dp(Ui.S)))

        chatTitleLabel = TextView(this).apply {
            text = getString(R.string.app_name)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
            typeface = Typeface.DEFAULT_BOLD
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        chatTopBar.addView(chatTitleLabel, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))

        notifBadge = TextView(this).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f)
            setPadding(dp(Ui.M), dp(Ui.S), dp(Ui.M), dp(Ui.S))
            setOnClickListener { showNotificationStatusDialog() }
        }
        chatTopBar.addView(notifBadge, marginEnd(dp(Ui.S)))

        globalSearchToggle = compactButton("🔍", R.string.cd_search) { setGlobalSearchVisible(!isGlobalSearchActive) }
        chatTopBar.addView(globalSearchToggle)

        root.addView(chatTopBar)

        globalSearchBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(Ui.GUTTER), dp(Ui.S), dp(Ui.GUTTER), dp(Ui.S))
            visibility = View.GONE
        }
        globalSearchInput = EditText(this).apply {
            hint = getString(R.string.search_chats_hint)
            maxLines = 1
            inputType = InputType.TYPE_CLASS_TEXT
            addTextChangedListener(object : TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) = Unit
                override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) = Unit
                override fun afterTextChanged(s: Editable?) {
                    scheduleGlobalSearch(s?.toString().orEmpty())
                }
            })
        }
        globalSearchClose = compactButton("×", R.string.close) { setGlobalSearchVisible(false) }
        globalSearchBar.addView(globalSearchInput, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        globalSearchBar.addView(globalSearchClose, marginStart(dp(Ui.S)))
        root.addView(globalSearchBar)

        folderTabsRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(Ui.GUTTER), dp(Ui.S), dp(Ui.GUTTER), dp(Ui.S))
        }
        folderScroll = HorizontalScrollView(this).apply {
            isHorizontalScrollBarEnabled = false
            addView(folderTabsRow)
        }
        root.addView(
            folderScroll,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
        )

        chatErrorBanner = TextView(this).apply {
            visibility = View.GONE
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            setPadding(dp(Ui.GUTTER), dp(Ui.S), dp(Ui.GUTTER), dp(Ui.S))
            setOnClickListener { clearErrors() }
        }
        root.addView(chatErrorBanner, bannerParams())

        chatAdapter = ChatListAdapter(
            paletteProvider = { palette },
            exactTimestampProvider = { userPrefs.showExactTimestamps },
            resolvedFilePath = { id -> id?.let { resolvedFilePaths[it] } },
            onRequestDownload = { fid -> requestAutoDownload(fid, priority = 8) },
            onClick = { chat -> openChat(chat) },
            onLongClick = { chat -> showChatActionsDialog(chat) },
        )
        chatRecycler = RecyclerView(this).apply {
            layoutManager = LinearLayoutManager(this@MainActivity)
            adapter = chatAdapter
            setHasFixedSize(true)
            itemAnimator = listAnimator() // chats reorder with a short move, like Telegram
            addOnScrollListener(object : RecyclerView.OnScrollListener() {
                override fun onScrolled(recyclerView: RecyclerView, dx: Int, dy: Int) {
                    val lm = recyclerView.layoutManager as LinearLayoutManager
                    if (dy > 0 && lm.findLastVisibleItemPosition() >= chatAdapter.itemCount - 10) loadMoreChats()
                }
            })
        }
        root.addView(chatRecycler, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))
        rebuildFolderTabs()
        return root
    }

    private fun buildTopicsView(): LinearLayout {
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }

        topicsTopBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(Ui.GUTTER), dp(Ui.S), dp(Ui.GUTTER), dp(Ui.S))
        }

        topicsBackButton = compactButton("←", R.string.cd_back) {
            activeForumChat = null
            showScreen(Screen.CHATS)
        }
        topicsTopBar.addView(topicsBackButton, marginEnd(dp(Ui.S)))

        val titleCol = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = ripple(null)
            setOnClickListener { activeForumChat?.let { showChatInfoDialog(it) } }
        }
        topicsTitleLabel = TextView(this).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
            typeface = Typeface.DEFAULT_BOLD
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        topicsSubtitleLabel = TextView(this).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        titleCol.addView(topicsTitleLabel)
        titleCol.addView(topicsSubtitleLabel)
        topicsTopBar.addView(titleCol, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))

        topicsInfoButton = compactButton("ℹ", R.string.chat_info) { activeForumChat?.let { showChatInfoDialog(it) } }
        topicsTopBar.addView(topicsInfoButton)
        root.addView(topicsTopBar)

        topicsErrorBanner = TextView(this).apply {
            visibility = View.GONE
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            setPadding(dp(Ui.GUTTER), dp(Ui.S), dp(Ui.GUTTER), dp(Ui.S))
            setOnClickListener { clearErrors() }
        }
        root.addView(topicsErrorBanner, bannerParams())

        topicAdapter = ForumTopicListAdapter(
            paletteProvider = { palette },
            exactTimestampProvider = { userPrefs.showExactTimestamps },
            onClick = { topic -> activeForumChat?.let { openForumTopic(it, topic) } },
        )
        topicsRecycler = RecyclerView(this).apply {
            layoutManager = LinearLayoutManager(this@MainActivity)
            adapter = topicAdapter
            setHasFixedSize(true)
            itemAnimator = null
        }
        root.addView(topicsRecycler, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))
        return root
    }

    private fun buildMessageView(): LinearLayout {
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }

        msgTopBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(Ui.GUTTER), dp(Ui.S), dp(Ui.GUTTER), dp(Ui.S))
        }

        backButton = compactButton("←", R.string.cd_back) { navigateBackFromMessages() }
        msgTopBar.addView(backButton, marginEnd(dp(Ui.S)))

        val titleCol = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = ripple(null)
            setOnClickListener { activeChat?.let { showChatInfoDialog(it) } }
        }
        msgChatTitle = TextView(this).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
            typeface = Typeface.DEFAULT_BOLD
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        msgChatSubtitle = TextView(this).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        titleCol.addView(msgChatTitle)
        titleCol.addView(msgChatSubtitle)
        msgTopBar.addView(titleCol, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))

        msgSearchToggle = compactButton("🔍", R.string.cd_search) { setMessageSearchVisible(!isMsgSearchActive) }
        msgTopBar.addView(msgSearchToggle, marginEnd(dp(Ui.S)))

        msgOverflowButton = compactButton("⋮", R.string.cd_more) { showMessageOverflowMenu() }
        msgTopBar.addView(msgOverflowButton)
        root.addView(msgTopBar)

        msgSearchBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(Ui.GUTTER), dp(Ui.S), dp(Ui.GUTTER), dp(Ui.S))
            visibility = View.GONE
        }
        msgSearchInput = EditText(this).apply {
            hint = getString(R.string.search_in_chat_hint)
            maxLines = 1
            inputType = InputType.TYPE_CLASS_TEXT
        }
        msgSearchRun = compactButton(getString(R.string.find)) { runInChatSearch() }
        msgSearchClose = compactButton("×", R.string.close) { setMessageSearchVisible(false) }
        msgSearchBar.addView(msgSearchInput, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        msgSearchBar.addView(msgSearchRun, marginStart(dp(Ui.S)))
        msgSearchBar.addView(msgSearchClose, marginStart(dp(Ui.S)))
        root.addView(msgSearchBar)

        msgErrorBanner = TextView(this).apply {
            visibility = View.GONE
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            setPadding(dp(Ui.GUTTER), dp(Ui.S), dp(Ui.GUTTER), dp(Ui.S))
            setOnClickListener { clearErrors() }
        }
        root.addView(msgErrorBanner, bannerParams())

        pinnedBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(Ui.GUTTER), dp(Ui.S), dp(Ui.GUTTER), dp(Ui.S))
            visibility = View.GONE
            setOnClickListener { jumpToPinned(pinnedIndex) }
        }
        val pinnedCol = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        pinnedTitle = TextView(this).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            typeface = Typeface.DEFAULT_BOLD
            maxLines = 1
        }
        pinnedPreview = TextView(this).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        pinnedCol.addView(pinnedTitle)
        pinnedCol.addView(pinnedPreview)
        pinnedBar.addView(pinnedCol, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        pinnedListButton = compactButton("☰", R.string.cd_pinned_list) { showPinnedListDialog() }
        pinnedBar.addView(pinnedListButton, marginStart(dp(Ui.S)))
        root.addView(pinnedBar, root.indexOfChild(msgTopBar) + 1)

        msgAdapter = MessageListAdapter(
            paletteProvider = { palette },
            exactTimestampProvider = { userPrefs.showExactTimestamps },
            resolvedFilePath = { id -> id?.let { resolvedFilePaths[it] } },
            isDownloading = { id -> id != null && downloadingFileIds.contains(id) },
            onRequestDownload = { fid -> requestAutoDownload(fid, priority = 16) },
            onMediaClick = { msg, path, fileId -> handleMediaClick(msg, path, fileId) },
            onReactionClick = { msg, reaction -> toggleMessageReaction(msg, reaction.emoji, !reaction.isChosen) },
            onLongPress = { item -> showMessageActionsDialog(item) },
        )
        msgAdapter.voiceLabel = ::voiceLabel
        msgRecycler = RecyclerView(this).apply {
            layoutManager = LinearLayoutManager(this@MainActivity).apply { stackFromEnd = true }
            setPadding(0, dp(Ui.S), 0, dp(Ui.S))
            clipToPadding = false
            adapter = msgAdapter
            itemAnimator = listAnimator() // new/sent messages fade in, neighbours slide
            addOnScrollListener(object : RecyclerView.OnScrollListener() {
                override fun onScrolled(recyclerView: RecyclerView, dx: Int, dy: Int) {
                    val lm = recyclerView.layoutManager as LinearLayoutManager
                    if (dy < 0 && lm.findFirstVisibleItemPosition() <= 5) loadOlderMessages()
                }
            })
        }
        root.addView(msgRecycler, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))

        composerContextBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(Ui.GUTTER), dp(Ui.S), dp(Ui.GUTTER), dp(Ui.S))
            visibility = View.GONE
        }
        composerContextLabel = TextView(this).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        composerContextCancel = compactButton("×", R.string.cancel) {
            val wasEditing = editingMessage != null
            clearComposerContext(clearText = wasEditing)
        }
        composerContextBar.addView(composerContextLabel, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        composerContextBar.addView(composerContextCancel, marginStart(dp(Ui.S)))
        root.addView(composerContextBar)

        composerBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(Ui.GUTTER), dp(Ui.S), dp(Ui.GUTTER), dp(Ui.S))
        }
        attachButton = compactButton("📎", R.string.cd_attach) { launchAttachmentPicker() }
        composerBar.addView(attachButton, marginEnd(dp(Ui.S)))

        composerInput = EditText(this).apply {
            hint = getString(R.string.message_hint)
            maxLines = 4
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE
            addTextChangedListener(object : TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) = Unit
                override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) = Unit
                override fun afterTextChanged(s: Editable?) {
                    if (!suppressTypingWatcher && !s.isNullOrBlank()) {
                        maybeSendTyping()
                    }
                }
            })
        }
        composerBar.addView(composerInput, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))

        sendButton = compactButton(getString(R.string.send)) { onSendClicked() }
        composerBar.addView(sendButton, marginStart(dp(Ui.S)))

        root.addView(composerBar)
        return root
    }

    private fun buildDrawerOverlay(): FrameLayout {
        val overlay = FrameLayout(this).apply {
            visibility = View.GONE
            layoutParams = FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
            )
        }

        drawerScrim = View(this).apply {
            setBackgroundColor(0x99000000.toInt())
            setOnClickListener { closeDrawer() }
        }
        overlay.addView(
            drawerScrim,
            FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT),
        )

        val panelWidth = (resources.displayMetrics.widthPixels * 0.80f).toInt().coerceAtMost(dp(300))
        drawerPanel = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            isClickable = true
        }

        drawerHeader = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(Ui.L), dp(Ui.L), dp(Ui.L), dp(Ui.L))
            setOnClickListener {
                closeDrawer()
                showMyProfileDialog()
            }
        }
        val avatarSize = dp(56)
        val avatarBox = FrameLayout(this)
        drawerAvatarInitials = TextView(this).apply {
            gravity = Gravity.CENTER
            setTextColor(Color.WHITE)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 20f)
            typeface = Typeface.DEFAULT_BOLD
        }
        drawerAvatarImg = ImageView(this).apply {
            scaleType = ImageView.ScaleType.CENTER_CROP
            visibility = View.GONE
        }
        avatarBox.addView(drawerAvatarInitials, FrameLayout.LayoutParams(avatarSize, avatarSize))
        avatarBox.addView(drawerAvatarImg, FrameLayout.LayoutParams(avatarSize, avatarSize))
        drawerHeader.addView(
            avatarBox,
            LinearLayout.LayoutParams(avatarSize, avatarSize).apply { bottomMargin = dp(Ui.M) },
        )

        drawerNameLabel = TextView(this).apply {
            text = getString(R.string.account)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 17f)
            typeface = Typeface.DEFAULT_BOLD
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        drawerSubLabel = TextView(this).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            maxLines = 2
            ellipsize = TextUtils.TruncateAt.END
        }
        drawerHeader.addView(drawerNameLabel)
        drawerHeader.addView(drawerSubLabel)
        drawerPanel.addView(drawerHeader)

        fun addDrawerItem(label: String, action: () -> Unit) {
            val tv = TextView(this).apply {
                text = label
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
                gravity = Gravity.CENTER_VERTICAL
                minHeight = dp(48)
                setPadding(dp(Ui.L), dp(Ui.M), dp(Ui.L), dp(Ui.M))
                setOnClickListener {
                    closeDrawer()
                    action()
                }
            }
            drawerMenuItems.add(tv)
            drawerPanel.addView(
                tv,
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
            )
        }

        addDrawerItem(getString(R.string.menu_my_profile)) { showMyProfileDialog() }
        addDrawerItem(getString(R.string.menu_saved_messages)) { openSavedMessagesChat() }
        addDrawerItem(getString(R.string.menu_contacts)) { showContactsDialog() }
        addDrawerItem(getString(R.string.menu_new_group)) { showNewGroupDialog() }
        addDrawerItem(getString(R.string.menu_new_channel)) { showNewChannelDialog() }
        addDrawerItem(getString(R.string.menu_settings)) { showSettingsDialog() }

        val panelScroll = ScrollView(this).apply {
            isFillViewport = true
            addView(
                drawerPanel,
                ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT),
            )
        }
        overlay.addView(
            panelScroll,
            FrameLayout.LayoutParams(panelWidth, ViewGroup.LayoutParams.MATCH_PARENT, Gravity.START),
        )
        return overlay
    }

    // ---- Drawer & Navigation Dialogs ----

    private val drawerSlide get() = drawerOverlay.getChildAt(1)
    private val drawerClosedX get() =
        drawerSlide.layoutParams.width.toFloat() * if (drawerOverlay.layoutDirection == View.LAYOUT_DIRECTION_RTL) 1 else -1

    private fun openDrawer() {
        updateDrawerHeader()
        drawerOpen = true
        if (drawerOverlay.visibility != View.VISIBLE) {
            drawerOverlay.visibility = View.VISIBLE
            drawerScrim.alpha = 0f
            drawerSlide.translationX = drawerClosedX
        }
        // cancel() drops a running/pending close and its GONE end action; animation continues from here.
        drawerSlide.animate().cancel()
        if (animationsOn) {
            drawerScrim.animate().alpha(1f).setDuration(SCREEN_ANIM_MS).setInterpolator(EASE)
            drawerSlide.animate().translationX(0f).setDuration(SCREEN_ANIM_MS).setInterpolator(EASE).withLayer()
        } else {
            drawerScrim.animate().cancel()
            drawerScrim.alpha = 1f
            drawerSlide.translationX = 0f
        }
        if (currentMe == null) {
            MiligramSession.scope.launch { runCatching { MiligramSession.client?.getMe() } }
        }
    }

    private fun closeDrawer() {
        drawerOpen = false
        if (drawerOverlay.visibility != View.VISIBLE) return
        drawerSlide.animate().cancel()
        if (!animationsOn) {
            drawerScrim.animate().cancel()
            drawerOverlay.visibility = View.GONE
            return
        }
        drawerScrim.animate().alpha(0f).setDuration(SCREEN_ANIM_MS).setInterpolator(EASE)
        drawerSlide.animate().translationX(drawerClosedX).setDuration(SCREEN_ANIM_MS).setInterpolator(EASE).withLayer()
            .withEndAction { drawerOverlay.visibility = View.GONE }
    }

    private fun updateDrawerHeader() {
        val me = currentMe
        val displayName = me?.displayName?.takeIf { it.isNotBlank() } ?: getString(R.string.miligram_account)
        drawerNameLabel.text = displayName
        val subParts = buildList {
            me?.username?.takeIf { it.isNotBlank() }?.let { add("@${it.removePrefix("@")}") }
            me?.phoneNumber?.takeIf { it.isNotBlank() }?.let { add(it) }
        }
        drawerSubLabel.text = subParts.joinToString(" · ").ifBlank { getString(R.string.tap_to_view_profile) }

        drawerAvatarInitials.text = MiligramLogic.initials(displayName)
        drawerAvatarInitials.background = circleDrawable(MiligramLogic.avatarColor(me?.id ?: 1L))
        val avatarPath = me?.avatarPath?.takeIf { it.isNotBlank() } ?: me?.avatarFileId?.let { resolvedFilePaths[it] }
        if (avatarPath == null && me?.avatarFileId != null) {
            requestAutoDownload(me.avatarFileId!!, priority = 8)
        }
        ImageCache.loadInto(drawerAvatarImg, avatarPath, dp(56), circular = true) { ok ->
            drawerAvatarImg.visibility = if (ok) View.VISIBLE else View.GONE
        }
    }

    private fun showMyProfileDialog() {
        val me = currentMe
        val body = if (me == null) {
            getString(R.string.profile_not_loaded)
        } else {
            buildString {
                appendLine(getString(R.string.profile_name, me.displayName.ifBlank { "${me.firstName} ${me.lastName}".trim() }))
                if (me.username.isNotBlank()) appendLine(getString(R.string.profile_username, me.username.removePrefix("@")))
                if (me.phoneNumber.isNotBlank()) appendLine(getString(R.string.profile_phone, me.phoneNumber))
                if (me.bio.isNotBlank()) appendLine(getString(R.string.profile_bio, me.bio))
                me.birthday?.takeIf { it.isNotBlank() }?.let { appendLine(getString(R.string.profile_birthday, it)) }
                if (me.statusText.isNotBlank()) appendLine(getString(R.string.status_format, me.statusText))
                append(getString(R.string.profile_user_id, me.id))
            }
        }
        AlertDialog.Builder(this)
            .setTitle(R.string.my_profile)
            .setMessage(body)
            .setPositiveButton(R.string.close, null)
            .show()
    }

    private fun openSavedMessagesChat() {
        val client = MiligramSession.client ?: return
        MiligramSession.scope.launch {
            val res = runCatching { client.openSavedMessages() }
            withContext(Dispatchers.Main) {
                res.onSuccess { chat -> openChat(chat) }
                    .onFailure { err -> showError(MiligramLogic.formatError(err)) }
            }
        }
    }

    private fun showContactsDialog() {
        val client = MiligramSession.client ?: return
        MiligramSession.scope.launch {
            val res = runCatching { client.getContacts() }
            withContext(Dispatchers.Main) {
                res.onFailure { err -> showError(MiligramLogic.formatError(err)) }
                res.onSuccess { contacts ->
                    if (contacts.isEmpty()) {
                        AlertDialog.Builder(this@MainActivity)
                            .setTitle(R.string.contacts)
                            .setMessage(R.string.no_contacts)
                            .setPositiveButton(R.string.close, null)
                            .show()
                        return@onSuccess
                    }
                    val container = LinearLayout(this@MainActivity).apply {
                        orientation = LinearLayout.VERTICAL
                        setPadding(dp(Ui.L), dp(Ui.L), dp(Ui.L), dp(Ui.L))
                    }
                    val filterInput = EditText(this@MainActivity).apply {
                        hint = getString(R.string.filter_contacts)
                        maxLines = 1
                    }
                    val filtered = contacts.toMutableList()
                    fun formatContact(u: UserProfile): String {
                        val handle = u.username.takeIf { it.isNotBlank() }?.let { " (@${it.removePrefix("@")})" }.orEmpty()
                        val sub = u.statusText.takeIf { it.isNotBlank() }?.let { "\n$it" }.orEmpty()
                        return "${u.displayName}$handle$sub"
                    }
                    val adapter = ArrayAdapter(
                        this@MainActivity,
                        android.R.layout.simple_list_item_1,
                        filtered.map(::formatContact).toMutableList(),
                    )
                    val listView = ListView(this@MainActivity).apply { this.adapter = adapter }
                    container.addView(filterInput, marginBottom(dp(Ui.M)))
                    container.addView(listView, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(320)))

                    val dialog = AlertDialog.Builder(this@MainActivity)
                        .setTitle(getString(R.string.contacts_count, contacts.size))
                        .setView(container)
                        .setNegativeButton(R.string.close, null)
                        .create()

                    filterInput.addTextChangedListener(object : TextWatcher {
                        override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) = Unit
                        override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) = Unit
                        override fun afterTextChanged(s: Editable?) {
                            val q = s?.toString().orEmpty().trim().lowercase(Locale.ROOT)
                            filtered.clear()
                            filtered.addAll(
                                if (q.isEmpty()) contacts else contacts.filter {
                                    it.displayName.lowercase(Locale.ROOT).contains(q) ||
                                        it.username.lowercase(Locale.ROOT).contains(q) ||
                                        it.phoneNumber.contains(q)
                                },
                            )
                            adapter.clear()
                            adapter.addAll(filtered.map(::formatContact))
                            adapter.notifyDataSetChanged()
                        }
                    })

                    listView.setOnItemClickListener { _, _, pos, _ ->
                        val picked = filtered.getOrNull(pos) ?: return@setOnItemClickListener
                        dialog.dismiss()
                        MiligramSession.scope.launch {
                            val chatRes = runCatching { client.createPrivateChat(picked.id) }
                            withContext(Dispatchers.Main) {
                                chatRes.onSuccess { chat -> openChat(chat) }
                                    .onFailure { err -> showError(MiligramLogic.formatError(err)) }
                            }
                        }
                    }
                    dialog.show()
                }
            }
        }
    }

    private fun showNewGroupDialog() {
        val client = MiligramSession.client ?: return
        MiligramSession.scope.launch {
            val res = runCatching { client.getContacts() }
            withContext(Dispatchers.Main) {
                val contacts = res.getOrElse { err ->
                    showError(MiligramLogic.formatError(err))
                    return@withContext
                }
                val col = LinearLayout(this@MainActivity).apply {
                    orientation = LinearLayout.VERTICAL
                    setPadding(dp(Ui.L), dp(Ui.L), dp(Ui.L), dp(Ui.L))
                }
                val titleInput = EditText(this@MainActivity).apply {
                    hint = getString(R.string.group_title_hint)
                    maxLines = 1
                }
                col.addView(titleInput, marginBottom(dp(Ui.M)))

                val listView = ListView(this@MainActivity).apply {
                    choiceMode = ListView.CHOICE_MODE_MULTIPLE
                    adapter = ArrayAdapter(
                        this@MainActivity,
                        android.R.layout.simple_list_item_multiple_choice,
                        contacts.map { it.displayName.ifBlank { getString(R.string.user_fallback, it.id) } },
                    )
                }
                col.addView(listView, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(260)))

                AlertDialog.Builder(this@MainActivity)
                    .setTitle(R.string.new_group)
                    .setView(col)
                    .setPositiveButton(R.string.create) { _, _ ->
                        val title = titleInput.text.toString().trim()
                        if (title.isEmpty()) {
                            showError(getString(R.string.group_title_empty))
                            return@setPositiveButton
                        }
                        val checked = listView.checkedItemPositions
                        val userIds = buildList {
                            for (i in contacts.indices) {
                                if (checked.get(i)) add(contacts[i].id)
                            }
                        }
                        MiligramSession.scope.launch {
                            val created = runCatching {
                                val chatId = client.createGroup(title, userIds)
                                val refreshed = runCatching { client.loadChats(50u) }.getOrDefault(emptyList())
                                findChatById(chatId, refreshed)
                            }
                            withContext(Dispatchers.Main) {
                                created.onSuccess { chat ->
                                    if (chat != null) openChat(chat)
                                }.onFailure { err -> showError(MiligramLogic.formatError(err)) }
                            }
                        }
                    }
                    .setNegativeButton(R.string.cancel, null)
                    .show()
            }
        }
    }

    private fun showNewChannelDialog() {
        val client = MiligramSession.client ?: return
        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(Ui.L), dp(Ui.L), dp(Ui.L), dp(Ui.L))
        }
        val titleInput = EditText(this).apply {
            hint = getString(R.string.channel_title_hint)
            maxLines = 1
        }
        val descInput = EditText(this).apply {
            hint = getString(R.string.channel_desc_hint)
            maxLines = 3
        }
        col.addView(titleInput, marginBottom(dp(Ui.M)))
        col.addView(descInput)

        AlertDialog.Builder(this)
            .setTitle(R.string.new_channel)
            .setView(col)
            .setPositiveButton(R.string.create) { _, _ ->
                val title = titleInput.text.toString().trim()
                if (title.isEmpty()) {
                    showError(getString(R.string.channel_title_empty))
                    return@setPositiveButton
                }
                val desc = descInput.text.toString().trim()
                MiligramSession.scope.launch {
                    val res = runCatching { client.createChannel(title, desc) }
                    withContext(Dispatchers.Main) {
                        res.onSuccess { chat -> openChat(chat) }
                            .onFailure { err -> showError(MiligramLogic.formatError(err)) }
                    }
                }
            }
            .setNegativeButton(R.string.cancel, null)
            .show()
    }

    private fun showSettingsDialog() {
        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(Ui.L), dp(Ui.L), dp(Ui.L), dp(Ui.L))
        }

        fun addPrefSwitch(label: String, initial: Boolean, onChange: (Boolean) -> Unit) {
            val sw = Switch(this).apply {
                text = label
                isChecked = initial
                setPadding(0, dp(Ui.S), 0, dp(Ui.S))
                setOnCheckedChangeListener { _, checked -> onChange(checked) }
            }
            col.addView(sw, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        }

        addPrefSwitch(getString(R.string.pref_delete_for_everyone), userPrefs.defaultDeleteForEveryone) { v ->
            updateUserPrefs(userPrefs.copy(defaultDeleteForEveryone = v))
        }
        addPrefSwitch(getString(R.string.pref_forward_without_sender), userPrefs.forwardWithoutSender) { v ->
            updateUserPrefs(userPrefs.copy(forwardWithoutSender = v))
        }
        addPrefSwitch(getString(R.string.pref_exact_timestamps), userPrefs.showExactTimestamps) { v ->
            updateUserPrefs(userPrefs.copy(showExactTimestamps = v))
            chatAdapter.notifyDataSetChanged()
            topicAdapter.notifyDataSetChanged()
            msgAdapter.notifyDataSetChanged()
        }
        addPrefSwitch(getString(R.string.pref_amoled), userPrefs.amoledBlackTheme) { v ->
            updateUserPrefs(userPrefs.copy(amoledBlackTheme = v))
            palette = ThemePalette.resolve(this, v)
            applyTheme()
        }
        addPrefSwitch(getString(R.string.pref_animations), animationsOn) { v ->
            animationsOn = v
            MiligramSession.setAnimationsEnabled(this, v)
            chatRecycler.itemAnimator = listAnimator()
            msgRecycler.itemAnimator = listAnimator()
        }

        val sortRow = Button(this).apply {
            text = MiligramLogic.sortModeLabel(userPrefs.chatSortMode)
            isAllCaps = false
            setOnClickListener {
                val next = MiligramLogic.nextSortMode(userPrefs.chatSortMode)
                updateUserPrefs(userPrefs.copy(chatSortMode = next))
                text = MiligramLogic.sortModeLabel(next)
                refreshActiveFolderFromCache()
            }
        }
        col.addView(sortRow, marginBottom(dp(Ui.M)))

        val notifStatus = TextView(this).apply {
            text = getString(R.string.notifications_status, MiligramSession.notificationMode.shortLabel, MiligramSession.notificationDetail)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            setPadding(0, dp(Ui.XS), 0, dp(Ui.M))
        }
        col.addView(notifStatus)

        val scroll = ScrollView(this).apply { addView(col) }
        AlertDialog.Builder(this)
            .setTitle(R.string.settings)
            .setView(scroll)
            .setPositiveButton(R.string.done, null)
            .setNeutralButton(R.string.recheck_push) { _, _ ->
                notificationsConfigured = false
                ensureNotificationsConfigured()
            }
            .setNegativeButton(R.string.log_out) { _, _ -> confirmLogOut() }
            .show()
    }

    private fun confirmLogOut() {
        val client = MiligramSession.client ?: return
        AlertDialog.Builder(this)
            .setTitle(R.string.log_out_title)
            .setMessage(R.string.log_out_message)
            .setPositiveButton(R.string.log_out) { _, _ ->
                MiligramSession.scope.launch {
                    val res = runCatching { client.logOut() }
                    withContext(Dispatchers.Main) {
                        res.onFailure { err -> showError(MiligramLogic.formatError(err)) }
                    }
                }
            }
            .setNegativeButton(R.string.cancel, null)
            .show()
    }

    private fun showNotificationStatusDialog() {
        AlertDialog.Builder(this)
            .setTitle(getString(R.string.notifications_title, MiligramSession.notificationMode.shortLabel))
            .setMessage(MiligramSession.notificationDetail)
            .setPositiveButton(R.string.recheck) { _, _ ->
                notificationsConfigured = false
                ensureNotificationsConfigured()
            }
            .setNegativeButton(R.string.close, null)
            .show()
    }

    private fun updateUserPrefs(updated: UserPreferences) {
        userPrefs = updated
        MiligramSession.savePreferences(this, updated)
    }

    // ---- Chat List Folders, Search & Actions ----

    private fun rebuildFolderTabs() {
        folderTabsRow.removeAllViews()
        val tabs = buildList<FolderTab> {
            add(FolderTab.All)
            add(FolderTab.Archive)
            chatFolders.forEach { add(FolderTab.Folder(it.id, it.title)) }
        }
        if (activeFolder is FolderTab.Folder) {
            val activeId = (activeFolder as FolderTab.Folder).id
            if (chatFolders.none { it.id == activeId }) activeFolder = FolderTab.All
        }
        for (tab in tabs) {
            val selected = tab == activeFolder
            val label = when (tab) {
                FolderTab.All -> getString(R.string.folder_all)
                FolderTab.Archive -> getString(R.string.folder_archive)
                is FolderTab.Folder -> tab.title.ifBlank { getString(R.string.folder_fallback, tab.id) }
            }
            val pill = TextView(this).apply {
                text = label
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
                typeface = if (selected) Typeface.DEFAULT_BOLD else Typeface.DEFAULT
                setPadding(dp(Ui.M), dp(Ui.S), dp(Ui.M), dp(Ui.S))
                background = ripple(roundedRect(if (selected) palette.accent else palette.surfaceAlt, dp(Ui.R_PILL).toFloat()))
                setTextColor(if (selected) palette.accentText else palette.textPrimary)
                setOnClickListener { selectFolderTab(tab) }
            }
            folderTabsRow.addView(pill, marginEnd(dp(Ui.S)))
        }
    }

    private fun selectFolderTab(tab: FolderTab) {
        activeFolder = tab
        chatsExhausted = false
        if (isGlobalSearchActive) setGlobalSearchVisible(false)
        rebuildFolderTabs()
        refreshActiveFolderFromCache()

        val client = MiligramSession.client ?: return
        MiligramSession.scope.launch {
            val res = runCatching {
                when (tab) {
                    FolderTab.All -> client.loadChats(50u)
                    FolderTab.Archive -> client.loadArchivedChats(50u)
                    is FolderTab.Folder -> client.loadFolderChats(tab.id, 50u)
                }
            }
            withContext(Dispatchers.Main) {
                res.onSuccess { chats ->
                    if (!isGlobalSearchActive && activeFolder == tab) {
                        chatAdapter.submit(chats)
                    }
                }.onFailure { err -> showError(MiligramLogic.formatError(err)) }
            }
        }
    }

    /**
     * [mainList] is the core's sorted main (All) list when the caller already has it (ChatListUpdated,
     * snapshot); otherwise the active tab is fetched off the main thread and stale results are dropped.
     */
    private fun refreshActiveFolderFromCache(mainList: List<ChatSummary>? = null) {
        val gen = ++chatListGeneration
        val tab = activeFolder
        if (tab == FolderTab.All && mainList != null) {
            chatAdapter.submit(mainList)
            return
        }
        val client = MiligramSession.client ?: return
        MiligramSession.scope.launch {
            val chats = runCatching {
                when (tab) {
                    FolderTab.All -> client.chatsForFolder(null, false)
                    FolderTab.Archive -> client.chatsForFolder(null, true)
                    is FolderTab.Folder -> client.chatsForFolder(tab.id, false)
                }
            }.getOrNull() ?: return@launch
            withContext(Dispatchers.Main) {
                if (gen == chatListGeneration && activeFolder == tab) chatAdapter.submit(chats)
            }
        }
    }

    /** TDLib's loadChats pages: each call loads the next batch (404 "no more" is swallowed by the core). */
    private fun loadMoreChats() {
        if (loadingMoreChats || chatsExhausted || isGlobalSearchActive) return
        val client = MiligramSession.client ?: return
        val tab = activeFolder
        val before = chatAdapter.itemCount
        loadingMoreChats = true
        MiligramSession.scope.launch {
            val res = runCatching {
                when (tab) {
                    FolderTab.All -> client.loadChats(50u)
                    FolderTab.Archive -> client.loadArchivedChats(50u)
                    is FolderTab.Folder -> client.loadFolderChats(tab.id, 50u)
                }
            }
            withContext(Dispatchers.Main) {
                loadingMoreChats = false
                if (activeFolder != tab) return@withContext
                res.onSuccess { chats ->
                    if (chats.size <= before) chatsExhausted = true
                    if (!isGlobalSearchActive) {
                        chatListGeneration++
                        chatAdapter.submit(chats)
                    }
                }.onFailure { err -> showError(MiligramLogic.formatError(err)) }
            }
        }
    }

    private fun setGlobalSearchVisible(visible: Boolean) {
        isGlobalSearchActive = visible
        globalSearchBar.visibility = if (visible) View.VISIBLE else View.GONE
        folderScroll.visibility = if (visible) View.GONE else View.VISIBLE
        if (!visible) {
            globalSearchRunnable?.let { mainHandler.removeCallbacks(it) }
            globalSearchInput.text.clear()
            refreshActiveFolderFromCache()
        } else {
            globalSearchInput.requestFocus()
        }
    }

    private fun scheduleGlobalSearch(rawQuery: String) {
        globalSearchRunnable?.let { mainHandler.removeCallbacks(it) }
        val query = rawQuery.trim()
        if (query.isEmpty()) {
            if (isGlobalSearchActive) refreshActiveFolderFromCache()
            return
        }
        val r = Runnable {
            val client = MiligramSession.client ?: return@Runnable
            MiligramSession.scope.launch {
                val res = runCatching { client.searchChats(query, 30u) }
                withContext(Dispatchers.Main) {
                    res.onSuccess { list ->
                        if (isGlobalSearchActive && globalSearchInput.text.toString().trim() == query) {
                            chatListGeneration++
                            chatAdapter.submit(list)
                        }
                    }.onFailure { err -> showError(MiligramLogic.formatError(err)) }
                }
            }
        }
        globalSearchRunnable = r
        mainHandler.postDelayed(r, 250L)
    }

    private fun showChatActionsDialog(chat: ChatSummary) {
        val client = MiligramSession.client ?: return
        val items = arrayOf(
            getString(if (chat.isPinned) R.string.unpin_chat else R.string.pin_chat),
            getString(if (chat.isMuted) R.string.unmute_notifications else R.string.mute_notifications),
            getString(if (chat.isArchived) R.string.unarchive_chat else R.string.archive_chat),
        )
        AlertDialog.Builder(this)
            .setTitle(chat.title)
            .setItems(items) { _, which ->
                MiligramSession.scope.launch {
                    val res = runCatching {
                        when (which) {
                            0 -> client.toggleChatPinned(chat.id, !chat.isPinned)
                            1 -> client.toggleChatMuted(chat.id, !chat.isMuted)
                            2 -> client.toggleChatArchived(chat.id, !chat.isArchived)
                        }
                    }
                    withContext(Dispatchers.Main) {
                        res.onSuccess {
                            if (!isGlobalSearchActive) refreshActiveFolderFromCache()
                        }.onFailure { err -> showError(MiligramLogic.formatError(err)) }
                    }
                }
            }
            .show()
    }

    // ---- Auth Actions ----

    private fun onConnectClicked() {
        clearErrors()
        val apiId = apiIdInput.text.toString().trim().toIntOrNull() ?: 0
        val apiHash = apiHashInput.text.toString().trim()
        val useTestDc = useTestDcSwitch.isChecked
        connectButton.isEnabled = false
        authStatusLabel.text = getString(R.string.status_format, getString(R.string.auth_connecting))

        MiligramSession.scope.launch {
            val result = MiligramSession.connect(this@MainActivity, apiId, apiHash, useTestDc)
            withContext(Dispatchers.Main) {
                connectButton.isEnabled = true
                result.onSuccess { snap ->
                    currentAuthState = snap.authState
                    currentMe = snap.me
                    chatFolders = snap.folders
                    updateDrawerHeader()
                    rebuildFolderTabs()
                    updateAuthUi(snap.authState)
                    if (snap.authState is AuthState.Ready) {
                        ensureNotificationsConfigured()
                        refreshActiveFolderFromCache(snap.chats)
                        showScreen(Screen.CHATS)
                    }
                }.onFailure { err ->
                    authStatusLabel.text = getString(R.string.status_format, getString(R.string.auth_error))
                    showError(MiligramLogic.formatError(err))
                }
            }
        }
    }

    private fun onAuthStepSubmitted() {
        val client = MiligramSession.client ?: return
        val value = stepInput.text.toString()
        val state = currentAuthState
        clearErrors()
        stepSubmitButton.isEnabled = false

        MiligramSession.scope.launch {
            val result = runCatching {
                when (state) {
                    is AuthState.WaitPhoneNumber -> client.submitPhoneNumber(value)
                    is AuthState.WaitCode -> client.submitAuthCode(value)
                    is AuthState.WaitPassword -> client.submitPassword(value)
                    else -> Unit
                }
            }
            withContext(Dispatchers.Main) {
                stepSubmitButton.isEnabled = true
                result.onSuccess { stepInput.text.clear() }
                    .onFailure { err -> showError(MiligramLogic.formatError(err)) }
            }
        }
    }

    // ---- Message View, Composer, Media & Actions ----

    private fun openChat(chat: ChatSummary) {
        if (chat.isForum) {
            openForumTopics(chat)
            return
        }
        pendingRestore = null
        val prevChatId = activeChatId
        val prevTopicId = activeTopicId
        if (prevChatId != null && prevChatId != chat.id) {
            saveActiveDraft()
        }
        setMessageSearchVisible(false)
        clearComposerContext(clearText = false)

        activeForumChat = null
        activeTopicId = null
        activeTopic = null
        activeChatId = chat.id
        activeChat = chat
        historyExhausted = false
        msgAdapter.showSenderNames = chat.kind !is ChatKind.Private && chat.kind !is ChatKind.Secret
        updateMessageHeader(chat)

        // Restore draft without triggering sendTyping.
        suppressTypingWatcher = true
        val draft = chat.draftText.orEmpty()
        composerInput.setText(draft)
        composerInput.setSelection(draft.length)
        suppressTypingWatcher = false

        if (prevChatId != chat.id || prevTopicId != null) clearMessageList()
        showScreen(Screen.MESSAGES)
        loadCachedMessages(chat.id, null) { scrollMessagesToBottom() }
        setPinnedMessages(emptyList())
        refreshPinnedMessages()

        val client = MiligramSession.client ?: return
        MiligramSession.scope.launch {
            if (prevChatId != null && prevChatId != chat.id) {
                runCatching { client.closeChat(prevChatId) }
            }
            runCatching { client.openChat(chat.id) }
            val res = runCatching { client.getChatHistory(chat.id, 0L, 50u) }
            res.onSuccess { list ->
                if (list.isNotEmpty()) {
                    runCatching { client.markMessagesRead(chat.id, list.map { it.id }) }
                }
            }
            withContext(Dispatchers.Main) {
                res.onSuccess { list ->
                    if (activeChatId == chat.id && activeTopicId == null && !isMsgSearchActive) {
                        msgAdapter.submit(list)
                        scrollMessagesToBottom()
                    }
                }.onFailure { err -> showError(MiligramLogic.formatError(err)) }
            }
        }
    }

    private fun openForumTopics(chat: ChatSummary) {
        pendingRestore = null
        activeChatId?.let { closeActiveChat(it, keepForum = true) }
        activeForumChat = chat
        activeTopicId = null
        activeTopic = null
        topicsTitleLabel.text = chat.title
        topicsSubtitleLabel.text = MiligramLogic.chatSubtitle(chat)
        topicAdapter.submit(emptyList())
        showScreen(Screen.TOPICS)
        refreshForumTopics(chat.id)
    }

    private fun refreshForumTopics(chatId: Long) {
        val client = MiligramSession.client ?: return
        MiligramSession.scope.launch {
            val res = runCatching { client.getForumTopics(chatId, 50u) }
            withContext(Dispatchers.Main) {
                res.onSuccess { topics ->
                    if (activeForumChat?.id == chatId) {
                        topicAdapter.submit(topics)
                    }
                }.onFailure { err -> showError(MiligramLogic.formatError(err)) }
            }
        }
    }

    private fun openForumTopic(chat: ChatSummary, topic: ForumTopicSummary) {
        val prevChatId = activeChatId
        val prevTopicId = activeTopicId
        setMessageSearchVisible(false)
        clearComposerContext(clearText = false)

        activeForumChat = chat
        activeChatId = chat.id
        activeChat = chat
        activeTopicId = topic.forumTopicId
        activeTopic = topic
        historyExhausted = false
        msgAdapter.showSenderNames = chat.kind !is ChatKind.Private && chat.kind !is ChatKind.Secret
        updateMessageHeader(chat)

        suppressTypingWatcher = true
        composerInput.text.clear()
        suppressTypingWatcher = false

        if (prevChatId != chat.id || prevTopicId != topic.forumTopicId) clearMessageList()
        showScreen(Screen.MESSAGES)
        loadCachedMessages(chat.id, topic.forumTopicId) { scrollMessagesToBottom() }
        setPinnedMessages(emptyList())
        refreshPinnedMessages()

        val client = MiligramSession.client ?: return
        MiligramSession.scope.launch {
            if (prevChatId != null && prevChatId != chat.id) {
                runCatching { client.closeChat(prevChatId) }
            }
            runCatching { client.openChat(chat.id) }
            val res = runCatching { client.getForumTopicHistory(chat.id, topic.forumTopicId, 0L, 40u) }
            res.onSuccess { list ->
                if (list.isNotEmpty()) {
                    runCatching { client.markMessagesRead(chat.id, list.map { it.id }) }
                }
            }
            withContext(Dispatchers.Main) {
                res.onSuccess { list ->
                    if (activeChatId == chat.id && activeTopicId == topic.forumTopicId && !isMsgSearchActive) {
                        msgAdapter.submit(list)
                        scrollMessagesToBottom()
                    }
                }.onFailure { err -> showError(MiligramLogic.formatError(err)) }
            }
        }
    }

    private fun loadOlderMessages() {
        val chatId = activeChatId ?: return
        if (loadingOlder || historyExhausted || isMsgSearchActive) return
        val client = MiligramSession.client ?: return
        val topicId = activeTopicId
        val oldestId = MiligramLogic.oldestServerMessageId(msgAdapter.items) ?: return
        loadingOlder = true
        MiligramSession.scope.launch {
            val res = runCatching {
                if (topicId != null) {
                    client.getForumTopicHistory(chatId, topicId, oldestId, 40u)
                } else {
                    client.getChatHistory(chatId, oldestId, 50u)
                }
            }
            withContext(Dispatchers.Main) {
                loadingOlder = false
                if (activeChatId != chatId || activeTopicId != topicId || isMsgSearchActive) return@withContext
                res.onSuccess { list ->
                    val newOldest = MiligramLogic.oldestServerMessageId(list)
                    if (newOldest == null || newOldest >= oldestId) historyExhausted = true
                    submitMessages(list)
                }.onFailure { err -> showError(MiligramLogic.formatError(err)) }
            }
        }
    }

    /** Empty the list without fading out the previous chat's rows (dataset change skips item animations). */
    private fun clearMessageList() {
        msgAdapter.submit(emptyList())
        msgAdapter.notifyDataSetChanged()
    }

    /** Submit a list, following the bottom only if already there; otherwise keep the top visible message in place. */
    private fun submitMessages(list: List<MessageItem>) {
        val lm = msgRecycler.layoutManager as LinearLayoutManager
        val atBottom = lm.findLastVisibleItemPosition() >= msgAdapter.itemCount - 2
        val anchorPos = lm.findFirstVisibleItemPosition()
        val anchorId = msgAdapter.items.getOrNull(anchorPos)?.id
        val anchorTop = lm.findViewByPosition(anchorPos)?.top ?: 0
        msgAdapter.submit(list)
        if (atBottom) {
            scrollMessagesToBottom(smooth = true)
            return
        }
        val newPos = list.indexOfFirst { it.id == anchorId }
        if (newPos >= 0) lm.scrollToPositionWithOffset(newPos, anchorTop - msgRecycler.paddingTop)
    }

    // ponytail: refreshed on open and after our own pin/unpin only; live pins by others need a core pinned-update event.
    private fun refreshPinnedMessages() {
        val chatId = activeChatId ?: return
        val client = MiligramSession.client ?: return
        MiligramSession.scope.launch {
            val res = runCatching { client.getPinnedMessages(chatId, 50u) }
            withContext(Dispatchers.Main) {
                if (activeChatId != chatId) return@withContext
                res.onSuccess { setPinnedMessages(it) }
            }
        }
    }

    private fun setPinnedMessages(list: List<MessageItem>) {
        pinnedMessages = list
        pinnedIndex = pinnedIndex.coerceIn(0, maxOf(0, list.size - 1))
        val msg = list.getOrNull(pinnedIndex)
        pinnedBar.visibility = if (msg == null) View.GONE else View.VISIBLE
        if (msg == null) return
        pinnedTitle.text = if (list.size > 1) {
            getString(R.string.pinned_message_index, pinnedIndex + 1, list.size)
        } else {
            getString(R.string.pinned_message)
        }
        pinnedPreview.text = messageSnippet(msg)
    }

    /** Jump to pinned #[index], then advance the bar to the next older pin (cycling), like Telegram. */
    private fun jumpToPinned(index: Int) {
        val msg = pinnedMessages.getOrNull(index) ?: return
        pinnedIndex = (index + 1) % pinnedMessages.size
        setPinnedMessages(pinnedMessages)
        jumpToMessage(msg)
    }

    private fun jumpToMessage(msg: MessageItem) {
        if (isMsgSearchActive) setMessageSearchVisible(false)
        if (scrollToMessageId(msg.id)) return
        val chatId = activeChatId ?: return
        val topicId = activeTopicId
        val client = MiligramSession.client ?: return showMessageTextDialog(msg)
        MiligramSession.scope.launch {
            // offset 0 returns messages older than the anchor, so anchor at id + 1 to include the pinned one.
            // ponytail: loaded chunk can leave a gap below it (no "load newer"); scrolling down skips that gap.
            val res = runCatching {
                if (topicId != null) {
                    client.getForumTopicHistory(chatId, topicId, msg.id + 1, 40u)
                } else {
                    client.getChatHistory(chatId, msg.id + 1, 50u)
                }
            }
            withContext(Dispatchers.Main) {
                if (activeChatId != chatId || activeTopicId != topicId || isMsgSearchActive) return@withContext
                val list = res.getOrNull()
                if (list != null && list.any { it.id == msg.id }) {
                    msgAdapter.submit(list)
                    scrollToMessageId(msg.id)
                } else {
                    showMessageTextDialog(msg)
                }
            }
        }
    }

    private fun scrollToMessageId(id: Long): Boolean {
        val pos = msgAdapter.items.indexOfFirst { it.id == id }
        if (pos < 0) return false
        (msgRecycler.layoutManager as LinearLayoutManager).scrollToPositionWithOffset(pos, dp(48))
        return true
    }

    private fun showMessageTextDialog(msg: MessageItem) {
        AlertDialog.Builder(this)
            .setTitle(msg.senderName.ifBlank { getString(R.string.pinned_message) })
            .setMessage(messageSnippet(msg))
            .setPositiveButton(R.string.close, null)
            .show()
    }

    private fun showPinnedListDialog() {
        val list = pinnedMessages
        if (list.isEmpty()) return
        val labels = list.map { m ->
            val snippet = messageSnippet(m).replace('\n', ' ').take(80)
            if (m.senderName.isBlank()) snippet else "${m.senderName}: $snippet"
        }
        AlertDialog.Builder(this)
            .setTitle(R.string.pinned_messages)
            .setItems(labels.toTypedArray()) { _, which -> jumpToPinned(which) }
            .show()
    }

    private fun messageSnippet(msg: MessageItem): String =
        msg.text.ifBlank { msg.mediaFileName ?: msg.mediaKind.name.lowercase(Locale.ROOT) }

    private fun updateMessageHeader(chat: ChatSummary) {
        val topic = activeTopic
        msgChatTitle.text = if (topic != null) "${chat.title} · ${topic.name}" else chat.title
        msgChatSubtitle.text = MiligramLogic.chatSubtitle(chat)
        msgChatSubtitle.setTextColor(
            if (!chat.typingStatus.isNullOrBlank()) palette.accent else palette.textSecondary,
        )
    }

    private fun setMessageSearchVisible(visible: Boolean) {
        val wasActive = isMsgSearchActive
        isMsgSearchActive = visible
        msgSearchBar.visibility = if (visible) View.VISIBLE else View.GONE
        if (!visible) {
            msgSearchInput.text.clear()
            // Only search results need replacing; the plain history is already shown otherwise.
            if (wasActive) activeChatId?.let { id -> loadCachedMessages(id, activeTopicId) { scrollMessagesToBottom() } }
        } else {
            msgSearchInput.requestFocus()
        }
    }

    private fun runInChatSearch() {
        val chatId = activeChatId ?: return
        val client = MiligramSession.client ?: return
        val query = msgSearchInput.text.toString().trim()
        if (query.isEmpty()) {
            loadCachedMessages(chatId, activeTopicId)
            return
        }
        MiligramSession.scope.launch {
            val res = runCatching { client.searchChatMessages(chatId, query, 50u) }
            withContext(Dispatchers.Main) {
                res.onSuccess { list ->
                    if (activeChatId == chatId && isMsgSearchActive) {
                        msgAdapter.submit(list)
                    }
                }.onFailure { err -> showError(MiligramLogic.formatError(err)) }
            }
        }
    }

    private fun showMessageOverflowMenu() {
        val chat = activeChat ?: return
        val client = MiligramSession.client ?: return
        val popup = PopupMenu(this, msgOverflowButton)
        popup.menu.add(0, 1, 0, R.string.chat_info)
        popup.menu.add(0, 2, 1, if (chat.isMuted) R.string.unmute else R.string.mute)
        popup.menu.add(0, 3, 2, if (chat.isPinned) R.string.unpin else R.string.pin)
        popup.menu.add(0, 4, 3, if (chat.isArchived) R.string.unarchive else R.string.archive)
        popup.setOnMenuItemClickListener { item ->
            when (item.itemId) {
                1 -> showChatInfoDialog(chat)
                2 -> runChatToggle { client.toggleChatMuted(chat.id, !chat.isMuted) }
                3 -> runChatToggle { client.toggleChatPinned(chat.id, !chat.isPinned) }
                4 -> runChatToggle { client.toggleChatArchived(chat.id, !chat.isArchived) }
            }
            true
        }
        popup.show()
    }

    private fun runChatToggle(block: suspend () -> Unit) {
        MiligramSession.scope.launch {
            val res = runCatching { block() }
            withContext(Dispatchers.Main) {
                res.onFailure { err -> showError(MiligramLogic.formatError(err)) }
            }
        }
    }

    private fun showChatInfoDialog(chat: ChatSummary) {
        val client = MiligramSession.client ?: return
        MiligramSession.scope.launch {
            val res = runCatching { client.getChatDetails(chat.id) }
            withContext(Dispatchers.Main) {
                res.onFailure { err ->
                    showError(MiligramLogic.formatError(err))
                    showBasicChatInfoDialog(chat)
                }.onSuccess { details ->
                    showRichChatInfoDialog(chat, details)
                }
            }
        }
    }

    private fun showBasicChatInfoDialog(chat: ChatSummary) {
        val info = buildString {
            fun yesNo(v: Boolean) = getString(if (v) R.string.yes else R.string.no)
            appendLine(getString(R.string.info_title, chat.title))
            appendLine(getString(R.string.info_type, MiligramLogic.chatKindLabel(chat.kind)))
            if (chat.statusSubtitle.isNotBlank()) appendLine(getString(R.string.status_format, chat.statusSubtitle))
            appendLine(getString(R.string.info_flags, yesNo(chat.isPinned), yesNo(chat.isMuted), yesNo(chat.isArchived)))
            append(getString(R.string.info_chat_id, chat.id))
        }
        AlertDialog.Builder(this)
            .setTitle(R.string.chat_info_title)
            .setMessage(info)
            .setPositiveButton(R.string.close, null)
            .show()
    }

    private fun showRichChatInfoDialog(chat: ChatSummary, details: ChatDetails) {
        val client = MiligramSession.client
        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(Ui.L), dp(Ui.L), dp(Ui.L), dp(Ui.L))
        }

        fun addField(label: String, value: String) {
            if (value.isBlank()) return
            val labelTv = TextView(this).apply {
                text = label
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f)
                typeface = Typeface.DEFAULT_BOLD
                setTextColor(palette.accent)
            }
            val valTv = TextView(this).apply {
                text = value
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
                setTextColor(palette.textPrimary)
                setTextIsSelectable(true)
            }
            col.addView(labelTv)
            col.addView(valTv, marginBottom(dp(Ui.M)))
        }

        val headerTitle = TextView(this).apply {
            text = details.title.ifBlank { chat.title }
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(palette.textPrimary)
        }
        col.addView(headerTitle)

        val subtitleText = details.subtitle.ifBlank { MiligramLogic.chatSubtitle(chat) }
        val kindSuffix = if (chat.isForum) getString(R.string.kind_forum, MiligramLogic.chatKindLabel(chat.kind)) else MiligramLogic.chatKindLabel(chat.kind)
        val headerSub = TextView(this).apply {
            text = if (subtitleText.isNotBlank()) "$subtitleText · $kindSuffix" else kindSuffix
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            setTextColor(palette.textSecondary)
        }
        col.addView(headerSub, marginBottom(dp(Ui.M)))

        addField(getString(R.string.field_bio), details.bio)
        addField(getString(R.string.field_description), details.description)
        details.birthday?.takeIf { it.isNotBlank() }?.let { addField(getString(R.string.field_birthday), it) }
        details.username.takeIf { it.isNotBlank() }?.let { addField(getString(R.string.field_username), "@${it.removePrefix("@")}") }
        addField(getString(R.string.field_phone), details.phoneNumber)
        addField(getString(R.string.field_invite_link), details.inviteLink)

        val mediaSummary = MiligramLogic.formatMediaCounts(details)
        if (mediaSummary.isNotBlank()) {
            val mediaCard = TextView(this).apply {
                text = mediaSummary
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
                setTextColor(palette.textPrimary)
                background = roundedRect(palette.surfaceAlt, dp(Ui.R_MD).toFloat())
                setPadding(dp(Ui.M), dp(Ui.S), dp(Ui.M), dp(Ui.S))
            }
            col.addView(mediaCard, marginBottom(dp(Ui.M)))
        }

        val dialogHolder = arrayOfNulls<AlertDialog>(1)
        if (details.members.isNotEmpty()) {
            val totalCount = if (details.memberCount > 0u) details.memberCount else details.members.size.toUInt()
            val membersHeader = TextView(this).apply {
                text = getString(R.string.members_count, totalCount.toString())
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
                typeface = Typeface.DEFAULT_BOLD
                setTextColor(palette.accent)
            }
            col.addView(membersHeader, marginBottom(dp(Ui.S)))

            for (member in details.members) {
                col.addView(buildMemberRow(member) { picked ->
                    dialogHolder[0]?.dismiss()
                    if (client == null) return@buildMemberRow
                    MiligramSession.scope.launch {
                        val chatRes = runCatching { client.createPrivateChat(picked.user.id) }
                        withContext(Dispatchers.Main) {
                            chatRes.onSuccess { privateChat -> openChat(privateChat) }
                                .onFailure { err -> showError(MiligramLogic.formatError(err)) }
                        }
                    }
                })
            }
        }

        val scroll = ScrollView(this).apply { addView(col) }
        val dialog = AlertDialog.Builder(this)
            .setTitle(R.string.chat_info_title)
            .setView(scroll)
            .setPositiveButton(R.string.close, null)
            .create()
        dialogHolder[0] = dialog
        dialog.show()
    }

    private fun buildMemberRow(member: GroupMemberItem, onTap: (GroupMemberItem) -> Unit): LinearLayout {
        val u = member.user
        val displayName = u.displayName.ifBlank { "${u.firstName} ${u.lastName}".trim() }.ifBlank { getString(R.string.user_fallback, u.id) }
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, dp(Ui.S), 0, dp(Ui.S))
            setOnClickListener { onTap(member) }
        }

        val avatarSize = dp(36)
        val avatarBox = FrameLayout(this)
        val initialsTv = TextView(this).apply {
            text = MiligramLogic.initials(displayName)
            gravity = Gravity.CENTER
            setTextColor(Color.WHITE)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            typeface = Typeface.DEFAULT_BOLD
            background = circleDrawable(MiligramLogic.avatarColor(u.id))
        }
        val avatarImg = ImageView(this).apply {
            scaleType = ImageView.ScaleType.CENTER_CROP
            visibility = View.GONE
        }
        avatarBox.addView(initialsTv, FrameLayout.LayoutParams(avatarSize, avatarSize))
        avatarBox.addView(avatarImg, FrameLayout.LayoutParams(avatarSize, avatarSize))
        val avatarPath = u.avatarPath?.takeIf { it.isNotBlank() } ?: u.avatarFileId?.let { resolvedFilePaths[it] }
        if (avatarPath == null && u.avatarFileId != null) {
            requestAutoDownload(u.avatarFileId!!, priority = 4)
        }
        ImageCache.loadInto(avatarImg, avatarPath, avatarSize, circular = true) { ok ->
            avatarImg.visibility = if (ok) View.VISIBLE else View.GONE
        }
        row.addView(avatarBox, LinearLayout.LayoutParams(avatarSize, avatarSize).apply { marginEnd = dp(Ui.M) })

        val textCol = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        val nameRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        val nameTv = TextView(this).apply {
            text = displayName
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(palette.textPrimary)
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        nameRow.addView(nameTv, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))

        if (member.role.isNotBlank()) {
            val roleTv = TextView(this).apply {
                text = member.role
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f)
                typeface = Typeface.DEFAULT_BOLD
                setTextColor(palette.accent)
                setPadding(dp(Ui.M), dp(Ui.S), dp(Ui.M), dp(Ui.S))
                background = roundedRect(palette.surfaceAlt, dp(Ui.R_PILL).toFloat())
            }
            nameRow.addView(roleTv, marginStart(dp(Ui.S)))
        }
        textCol.addView(nameRow)

        val subParts = buildList {
            if (u.statusText.isNotBlank()) add(u.statusText)
            if (u.username.isNotBlank()) add("@${u.username.removePrefix("@")}")
        }
        if (subParts.isNotEmpty()) {
            val statusTv = TextView(this).apply {
                text = subParts.joinToString(" · ")
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
                setTextColor(
                    if (u.statusText.equals("online", ignoreCase = true)) palette.accent else palette.textSecondary,
                )
                maxLines = 1
                ellipsize = TextUtils.TruncateAt.END
            }
            textCol.addView(statusTv)
        }
        row.addView(textCol, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        return row
    }

    private fun onSendClicked() {
        val chatId = activeChatId ?: return
        val client = MiligramSession.client ?: return
        val text = composerInput.text.toString().trim()
        if (text.isEmpty()) return

        val editing = editingMessage
        val replying = replyingTo
        val topicId = activeTopicId
        suppressTypingWatcher = true
        composerInput.text.clear()
        suppressTypingWatcher = false
        clearComposerContext(clearText = false)
        if (editing == null) scrollMessagesToBottom(smooth = true)

        MiligramSession.scope.launch {
            val res = runCatching {
                when {
                    editing != null -> client.editTextMessage(chatId, editing.id, text)
                    topicId != null -> client.sendTopicTextMessage(chatId, topicId, replying?.id, text)
                    replying != null -> client.sendReplyMessage(chatId, replying.id, text)
                    else -> client.sendTextMessage(chatId, text)
                }
                if (topicId == null) {
                    runCatching { client.setDraft(chatId, "") }
                }
            }
            withContext(Dispatchers.Main) {
                res.onFailure { err -> showError(MiligramLogic.formatError(err)) }
            }
        }
    }

    private fun maybeSendTyping() {
        val chatId = activeChatId ?: return
        val client = MiligramSession.client ?: return
        val now = System.currentTimeMillis()
        if (!MiligramLogic.shouldSendTyping(lastTypingSentMs, now)) return
        lastTypingSentMs = now
        MiligramSession.scope.launch { runCatching { client.sendTyping(chatId) } }
    }

    private fun enterReplyMode(msg: MessageItem) {
        editingMessage = null
        replyingTo = msg
        val snippet = messageSnippet(msg)
        composerContextLabel.text = getString(R.string.replying_to, msg.senderName, snippet.take(50))
        composerContextBar.visibility = View.VISIBLE
        sendButton.text = getString(R.string.send)
        composerInput.requestFocus()
    }

    private fun enterEditMode(msg: MessageItem) {
        replyingTo = null
        editingMessage = msg
        composerContextLabel.text = getString(R.string.editing_message)
        composerContextBar.visibility = View.VISIBLE
        sendButton.text = getString(R.string.save)
        suppressTypingWatcher = true
        composerInput.setText(msg.text)
        composerInput.setSelection(msg.text.length)
        suppressTypingWatcher = false
        composerInput.requestFocus()
    }

    private fun clearComposerContext(clearText: Boolean) {
        replyingTo = null
        editingMessage = null
        composerContextBar.visibility = View.GONE
        sendButton.text = getString(R.string.send)
        if (clearText) {
            suppressTypingWatcher = true
            composerInput.text.clear()
            suppressTypingWatcher = false
        }
    }

    @Suppress("DEPRECATION")
    private fun launchAttachmentPicker() {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = "*/*"
        }
        runCatching { startActivityForResult(intent, REQ_PICK_ATTACHMENT) }
            .onFailure { err -> showError(MiligramLogic.formatError(err)) }
    }

    private fun handlePickedAttachment(uri: Uri) {
        val chatId = activeChatId ?: return
        val client = MiligramSession.client ?: return
        val topicId = activeTopicId
        val caption = composerInput.text.toString().trim()
        if (caption.isNotEmpty()) {
            suppressTypingWatcher = true
            composerInput.text.clear()
            suppressTypingWatcher = false
        }
        scrollMessagesToBottom(smooth = true)

        MiligramSession.scope.launch {
            val res = runCatching {
                val mime = contentResolver.getType(uri)
                val name = queryDisplayName(uri) ?: "attachment_${System.currentTimeMillis()}"
                val safeName = name.replace(Regex("[^A-Za-z0-9._-]"), "_")
                val dest = File(cacheDir, "upload_${System.currentTimeMillis()}_$safeName")
                contentResolver.openInputStream(uri)?.use { input ->
                    dest.outputStream().use { output -> input.copyTo(output) }
                } ?: error(getString(R.string.unable_read_file))
                val isImg = MiligramLogic.isImageMime(mime)
                when {
                    topicId != null && isImg -> client.sendTopicPhoto(chatId, topicId, dest.absolutePath, caption)
                    topicId != null -> client.sendTopicDocument(chatId, topicId, dest.absolutePath, caption)
                    isImg -> client.sendPhoto(chatId, dest.absolutePath, caption)
                    else -> client.sendDocument(chatId, dest.absolutePath, caption)
                }
            }
            withContext(Dispatchers.Main) {
                res.onFailure { err -> showError(MiligramLogic.formatError(err)) }
            }
        }
    }

    private fun queryDisplayName(uri: Uri): String? =
        runCatching {
            contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst()) c.getString(0) else null
            }
        }.getOrNull()

    private fun requestAutoDownload(fileId: Int, priority: Int) {
        if (!autoRequestedFiles.add(fileId)) return
        val client = MiligramSession.client ?: return
        downloadingFileIds.add(fileId)
        MiligramSession.scope.launch {
            val path = runCatching { client.downloadFile(fileId, priority) }.getOrNull()
            withContext(Dispatchers.Main) {
                if (!path.isNullOrBlank()) {
                    downloadingFileIds.remove(fileId)
                    resolvedFilePaths[fileId] = path
                    if (currentMe?.avatarFileId == fileId) updateDrawerHeader()
                    if (chatAdapter.hasFileId(fileId)) chatAdapter.notifyDataSetChanged()
                    if (activeChatId != null && msgAdapter.hasFileId(fileId)) msgAdapter.notifyDataSetChanged()
                }
            }
        }
    }

    private fun handleMediaClick(msg: MessageItem, resolvedPath: String?, targetFileId: Int?) {
        val local = resolvedPath?.takeIf { it.isNotBlank() && File(it).isFile }
        val inApp = msg.mediaKind == MediaKind.VOICE || msg.mediaKind == MediaKind.AUDIO
        val fid = targetFileId ?: msg.downloadFileId ?: msg.mediaFileId
        if (local != null) {
            if (inApp && fid != null) toggleVoice(fid, local) else openLocalFile(local, msg.mediaKind)
            return
        }
        fid ?: return
        val client = MiligramSession.client ?: return
        if (inApp) pendingVoiceFileId = fid // auto-play once the download lands (here or via FileUpdated)
        downloadingFileIds.add(fid)
        msgAdapter.notifyDataSetChanged()
        MiligramSession.scope.launch {
            val res = runCatching { client.downloadFile(fid, 16) }
            withContext(Dispatchers.Main) {
                res.onSuccess { path ->
                    // Null path = still downloading; FileUpdated finishes the job.
                    if (!path.isNullOrBlank()) {
                        downloadingFileIds.remove(fid)
                        resolvedFilePaths[fid] = path
                        msgAdapter.notifyDataSetChanged()
                        if (fid == pendingVoiceFileId) {
                            pendingVoiceFileId = null
                            toggleVoice(fid, path)
                        }
                    }
                }.onFailure { err ->
                    downloadingFileIds.remove(fid)
                    if (fid == pendingVoiceFileId) pendingVoiceFileId = null
                    msgAdapter.notifyDataSetChanged()
                    showError(MiligramLogic.formatError(err))
                }
            }
        }
    }

    // ---- In-app voice/audio playback ----
    // ponytail: no audio focus handling (other apps keep playing); add AudioFocusRequest if that bites.
    private var voicePlayer: MediaPlayer? = null
    private var voiceFileId: Int? = null
    private var pendingVoiceFileId: Int? = null
    private val voiceTick = object : Runnable {
        override fun run() {
            refreshVoiceItem()
            if (voicePlayer?.isPlaying == true) mainHandler.postDelayed(this, 250L)
        }
    }

    /** Same file: pause/resume. Other file: stop the previous one and play this. */
    private fun toggleVoice(fileId: Int, path: String) {
        val cur = voicePlayer
        if (cur != null && voiceFileId == fileId) {
            if (cur.isPlaying) cur.pause() else cur.start()
        } else {
            stopVoice()
            val mp = MediaPlayer()
            try {
                mp.setAudioAttributes(
                    AudioAttributes.Builder()
                        .setUsage(AudioAttributes.USAGE_MEDIA)
                        .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                        .build(),
                )
                mp.setDataSource(path)
                mp.setOnCompletionListener { stopVoice() }
                mp.prepare() // local file, fast enough for the main thread
                mp.start()
                voicePlayer = mp
                voiceFileId = fileId
            } catch (e: Exception) {
                mp.release()
                showError(getString(R.string.unable_open_file, MiligramLogic.formatError(e)))
                return
            }
        }
        mainHandler.removeCallbacks(voiceTick)
        voiceTick.run()
    }

    private fun stopVoice() {
        pendingVoiceFileId = null
        val mp = voicePlayer ?: return
        mainHandler.removeCallbacks(voiceTick)
        voicePlayer = null
        mp.release()
        refreshVoiceItem()
        voiceFileId = null
    }

    /** Rebind only the row holding the loaded voice file. */
    private fun refreshVoiceItem() {
        val fid = voiceFileId ?: return
        val pos = msgAdapter.items.indexOfFirst { (it.downloadFileId ?: it.mediaFileId) == fid }
        if (pos >= 0) msgAdapter.notifyItemChanged(pos)
    }

    private fun voiceLabel(fileId: Int): String? {
        val mp = voicePlayer?.takeIf { voiceFileId == fileId } ?: return null
        fun t(ms: Int) = (ms.coerceAtLeast(0) / 1000).let { "%d:%02d".format(it / 60, it % 60) }
        return (if (mp.isPlaying) "⏸ " else "▶ ") + "${t(mp.currentPosition)} / ${t(mp.duration)}"
    }

    private fun openLocalFile(path: String, kind: MediaKind) {
        runCatching {
            val file = File(path)
            val uri = FileProvider.getUriForFile(this, "$packageName.fileprovider", file)
            val ext = file.extension.lowercase(Locale.ROOT)
            val mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext) ?: when (kind) {
                MediaKind.PHOTO, MediaKind.STICKER -> "image/*"
                MediaKind.VIDEO, MediaKind.VIDEO_NOTE, MediaKind.ANIMATION -> "video/*"
                MediaKind.AUDIO, MediaKind.VOICE -> "audio/*"
                else -> "*/*"
            }
            val intent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, mime)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            // Plain ACTION_VIEW lets the system remember the default viewer; chooser only as fallback.
            try {
                startActivity(intent)
            } catch (_: ActivityNotFoundException) {
                startActivity(Intent.createChooser(intent, file.name))
            }
        }.onFailure { err ->
            showError(getString(R.string.unable_open_file, MiligramLogic.formatError(err)))
        }
    }

    private fun showMessageActionsDialog(item: MessageItem) {
        val chatId = activeChatId ?: return
        val client = MiligramSession.client ?: return
        val actions = mutableListOf<Pair<String, () -> Unit>>()
        if (item.text.isNotBlank()) {
            actions += getString(R.string.copy) to { copyToClipboard(item.text) }
        }
        if (item.id > 0L) {
            actions += getString(R.string.reply) to { enterReplyMode(item) }
            if (item.isOutgoing && item.mediaKind == MediaKind.NONE) {
                actions += getString(R.string.edit) to { enterEditMode(item) }
            }
            actions += getString(R.string.forward) to { showForwardDialog(item) }
            actions += getString(R.string.react) to { showReactionPickerDialog(item) }
            val isPinned = pinnedMessages.any { it.id == item.id }
            actions += getString(if (isPinned) R.string.unpin else R.string.pin) to {
                MiligramSession.scope.launch {
                    val res = runCatching {
                        if (isPinned) client.unpinMessage(chatId, item.id) else client.pinMessage(chatId, item.id)
                    }
                    withContext(Dispatchers.Main) {
                        res.onSuccess { refreshPinnedMessages() }
                        res.onFailure { err ->
                            val noRights = err is MiligramException.TdlibException && (err.code == 400 || err.code == 403)
                            showError(if (noRights) getString(R.string.cannot_pin) else MiligramLogic.formatError(err))
                        }
                    }
                }
            }
            if (item.isOutgoing) {
                actions += getString(R.string.delete) to { confirmDeleteMessage(item) }
            }
        }
        if (actions.isEmpty()) return

        AlertDialog.Builder(this)
            .setTitle(item.senderName.ifBlank { getString(R.string.message_title) })
            .setItems(actions.map { it.first }.toTypedArray()) { _, which ->
                actions[which].second()
            }
            .show()
    }

    private fun copyToClipboard(text: String) {
        getSystemService(ClipboardManager::class.java)?.setPrimaryClip(ClipData.newPlainText(null, text))
        // API 33+ shows its own clipboard confirmation.
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
            Toast.makeText(this, R.string.copied, Toast.LENGTH_SHORT).show()
        }
    }

    private fun showReactionPickerDialog(item: MessageItem) {
        val emojis = arrayOf("👍", "❤️", "😂", "🔥", "👏")
        AlertDialog.Builder(this)
            .setTitle(R.string.react)
            .setItems(emojis) { _, which ->
                val emoji = emojis[which]
                val alreadyChosen = item.reactions.any { it.emoji == emoji && it.isChosen }
                toggleMessageReaction(item, emoji, !alreadyChosen)
            }
            .show()
    }

    private fun toggleMessageReaction(item: MessageItem, emoji: String, add: Boolean) {
        val client = MiligramSession.client ?: return
        MiligramSession.scope.launch {
            val res = runCatching { client.toggleReaction(item.chatId, item.id, emoji, add) }
            withContext(Dispatchers.Main) {
                res.onFailure { err -> showError(MiligramLogic.formatError(err)) }
            }
        }
    }

    private fun showForwardDialog(item: MessageItem) =
        offMain({ MiligramSession.cachedChats() }) { showForwardDialog(item, it) }

    private fun showForwardDialog(item: MessageItem, targets: List<ChatSummary>) {
        val fromChatId = activeChatId ?: return
        val client = MiligramSession.client ?: return
        if (targets.isEmpty()) {
            showError(getString(R.string.no_forward_targets))
            return
        }

        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(Ui.L), dp(Ui.L), dp(Ui.L), dp(Ui.L))
        }
        val hideSenderCheck = CheckBox(this).apply {
            text = getString(R.string.pref_forward_without_sender)
            isChecked = userPrefs.forwardWithoutSender
        }
        col.addView(hideSenderCheck, marginBottom(dp(Ui.M)))

        val listView = ListView(this).apply {
            adapter = ArrayAdapter(
                this@MainActivity,
                android.R.layout.simple_list_item_1,
                targets.map { it.title },
            )
        }
        col.addView(listView, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(300)))

        val dialog = AlertDialog.Builder(this)
            .setTitle(R.string.forward_to)
            .setView(col)
            .setNegativeButton(R.string.cancel, null)
            .create()

        listView.setOnItemClickListener { _, _, pos, _ ->
            val target = targets.getOrNull(pos) ?: return@setOnItemClickListener
            val withoutSender = hideSenderCheck.isChecked
            dialog.dismiss()
            MiligramSession.scope.launch {
                val res = runCatching {
                    client.forwardMessages(target.id, fromChatId, listOf(item.id), withoutSender)
                }
                withContext(Dispatchers.Main) {
                    res.onFailure { err -> showError(MiligramLogic.formatError(err)) }
                }
            }
        }
        dialog.show()
    }

    private fun confirmDeleteMessage(item: MessageItem) {
        if (!item.isOutgoing || item.id <= 0L) return
        val chatId = activeChatId ?: return
        val client = MiligramSession.client ?: return
        val revokeCheck = CheckBox(this).apply {
            text = getString(R.string.delete_for_everyone)
            isChecked = userPrefs.defaultDeleteForEveryone
            setPadding(dp(Ui.L), dp(Ui.L), dp(Ui.L), dp(Ui.L))
        }
        AlertDialog.Builder(this)
            .setTitle(R.string.delete_message_title)
            .setView(revokeCheck)
            .setPositiveButton(R.string.delete) { _, _ ->
                val revoke = revokeCheck.isChecked
                MiligramSession.scope.launch {
                    val res = runCatching { client.deleteMessages(chatId, listOf(item.id), revoke) }
                    withContext(Dispatchers.Main) {
                        res.onFailure { err -> showError(MiligramLogic.formatError(err)) }
                    }
                }
            }
            .setNegativeButton(R.string.cancel, null)
            .show()
    }

    // ---- UI State & Theme Application ----

    /** [chatId] from [extra], else from the full snapshot (main + archived) fetched off-main. */
    private fun withChat(chatId: Long, extra: List<ChatSummary>, block: (ChatSummary) -> Unit) {
        extra.firstOrNull { it.id == chatId }?.let { return block(it) }
        offMain({ findChatById(chatId) }) { it?.let(block) }
    }

    /** Calls the snapshot FFI: background threads only (see [withChat]). */
    private fun findChatById(chatId: Long, extra: List<ChatSummary> = emptyList()): ChatSummary? {
        extra.firstOrNull { it.id == chatId }?.let { return it }
        val snap = MiligramSession.currentSnapshot() ?: return null
        return snap.chats.firstOrNull { it.id == chatId }
            ?: snap.archivedChats.firstOrNull { it.id == chatId }
    }

    private fun updateAuthUi(state: AuthState) {
        authStatusLabel.text = getString(R.string.status_format, authStateLabel(state))
        when (state) {
            is AuthState.WaitPhoneNumber -> {
                stepContainer.visibility = View.VISIBLE
                stepHintLabel.text = getString(R.string.enter_phone)
                stepInput.hint = "+15550100"
                stepInput.inputType = InputType.TYPE_CLASS_PHONE
                stepSubmitButton.text = getString(R.string.send_code)
            }
            is AuthState.WaitCode -> {
                stepContainer.visibility = View.VISIBLE
                stepHintLabel.text = getString(R.string.enter_code, state.codeInfo.ifBlank { getString(R.string.check_telegram) })
                stepInput.hint = "12345"
                stepInput.inputType = InputType.TYPE_CLASS_NUMBER
                stepSubmitButton.text = getString(R.string.verify_code)
            }
            is AuthState.WaitPassword -> {
                stepContainer.visibility = View.VISIBLE
                val hint = state.passwordHint.takeIf { it.isNotBlank() }?.let { getString(R.string.password_hint_suffix, it) }.orEmpty()
                stepHintLabel.text = getString(R.string.enter_password, hint)
                stepInput.hint = getString(R.string.password)
                stepInput.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
                stepSubmitButton.text = getString(R.string.unlock)
            }
            else -> {
                stepContainer.visibility = View.GONE
            }
        }
    }

    private fun authStateLabel(state: AuthState): String = getString(
        when (state) {
            is AuthState.Uninitialized -> R.string.auth_disconnected
            is AuthState.WaitTdlibParameters -> R.string.auth_configuring
            is AuthState.WaitPhoneNumber -> R.string.auth_wait_phone
            is AuthState.WaitOtherDeviceConfirmation -> R.string.auth_wait_qr
            is AuthState.WaitCode -> R.string.auth_wait_code
            is AuthState.WaitPassword -> R.string.auth_wait_password
            is AuthState.WaitRegistration -> R.string.auth_registration
            is AuthState.Ready -> R.string.auth_connected
            is AuthState.LoggingOut -> R.string.auth_logging_out
            is AuthState.Closing -> R.string.auth_closing
            is AuthState.Closed -> R.string.auth_closed
        },
    )

    private fun updateNotificationBadge() {
        notifBadge.text = MiligramSession.notificationMode.shortLabel
        notifBadge.background = roundedRect(palette.badgeBg, dp(Ui.R_PILL).toFloat())
        notifBadge.setTextColor(palette.badgeText)
    }

    /** Show on the visible screen's banner only; auto-hides after 5s. */
    private fun showError(message: String) {
        clearErrors()
        val banner = when (currentScreen) {
            Screen.LOGIN -> loginErrorBanner
            Screen.TOPICS -> topicsErrorBanner
            Screen.MESSAGES -> msgErrorBanner
            else -> chatErrorBanner
        }
        banner.text = getString(R.string.error_banner, message)
        banner.visibility = View.VISIBLE
        mainHandler.postDelayed(hideErrorsRunnable, 5_000L)
    }

    private fun clearErrors() {
        mainHandler.removeCallbacks(hideErrorsRunnable)
        loginErrorBanner.visibility = View.GONE
        chatErrorBanner.visibility = View.GONE
        topicsErrorBanner.visibility = View.GONE
        msgErrorBanner.visibility = View.GONE
    }

    /** [smooth] animates when the bottom is ≤10 rows away (new/sent message); farther away it jumps. */
    private fun scrollMessagesToBottom(smooth: Boolean = false) {
        val last = msgAdapter.itemCount - 1
        if (last < 0) return
        // Before the next layout this is still the pre-submit position, so the gap counts the new rows.
        val lastVisible = (msgRecycler.layoutManager as LinearLayoutManager).findLastVisibleItemPosition()
        if (smooth && animationsOn && lastVisible >= 0 && last - lastVisible <= 10) {
            msgRecycler.smoothScrollToPosition(last)
        } else {
            msgRecycler.scrollToPosition(last)
        }
    }

    private fun applyTheme() {
        window.statusBarColor = palette.bg
        window.navigationBarColor = palette.bg
        WindowInsetsControllerCompat(window, window.decorView).apply {
            isAppearanceLightStatusBars = !palette.isDark
            isAppearanceLightNavigationBars = !palette.isDark
        }

        // Overdraw: the window is the only full-screen fill under the opaque screens (which slide over
        // each other); rootContainer and list rows stay transparent. Was 4x per pixel, GPU-bound at WQHD.
        window.setBackgroundDrawable(ColorDrawable(palette.bg))
        rootContainer.background = null
        loginView.setBackgroundColor(palette.bg)
        chatListView.setBackgroundColor(palette.bg)
        topicsView.setBackgroundColor(palette.bg)
        messageView.setBackgroundColor(palette.bg)
        drawerPanel.setBackgroundColor(palette.surface)
        drawerNameLabel.setTextColor(palette.textPrimary)
        drawerSubLabel.setTextColor(palette.textSecondary)
        drawerHeader.background = ripple(ColorDrawable(palette.surfaceAlt))
        drawerMenuItems.forEach {
            it.setTextColor(palette.textPrimary)
            it.background = ripple(null)
        }

        loginTitle.setTextColor(palette.textPrimary)
        loginNotice.setTextColor(palette.textSecondary)
        authStatusLabel.setTextColor(palette.accent)
        stepHintLabel.setTextColor(palette.textPrimary)
        useTestDcSwitch.setTextColor(palette.textPrimary)
        advancedToggle.setTextColor(palette.accent)

        listOf(apiIdInput, apiHashInput, stepInput, composerInput, globalSearchInput, msgSearchInput).forEach { input ->
            input.setTextColor(palette.textPrimary)
            input.setHintTextColor(palette.textSecondary)
            input.background = roundedRect(palette.surfaceAlt, dp(Ui.R_MD).toFloat())
            input.setPadding(dp(Ui.M), dp(Ui.S), dp(Ui.M), dp(Ui.S))
        }

        listOf(loginErrorBanner, chatErrorBanner, topicsErrorBanner, msgErrorBanner).forEach { banner ->
            banner.background = roundedRect(palette.errorBg, dp(Ui.R_MD).toFloat())
            banner.setTextColor(palette.errorText)
        }

        listOf(connectButton, stepSubmitButton).forEach { btn ->
            btn.background = roundedRect(palette.accent, dp(Ui.R_MD).toFloat())
            btn.setTextColor(palette.accentText)
        }
        listOf(sendButton, msgSearchRun).forEach { btn ->
            btn.background = compactBackground(palette.accent)
            btn.setTextColor(palette.accentText)
        }

        listOf(
            drawerButton,
            globalSearchToggle,
            globalSearchClose,
            topicsBackButton,
            topicsInfoButton,
            backButton,
            msgSearchToggle,
            msgOverflowButton,
            msgSearchClose,
            pinnedListButton,
            attachButton,
            composerContextCancel,
        ).forEach { btn ->
            btn.background = compactBackground(palette.surfaceAlt)
            btn.setTextColor(palette.textPrimary)
        }

        chatTopBar.setBackgroundColor(palette.surface)
        globalSearchBar.setBackgroundColor(palette.surface)
        folderScroll.setBackgroundColor(palette.surface)
        chatTitleLabel.setTextColor(palette.textPrimary)
        topicsTopBar.setBackgroundColor(palette.surface)
        topicsTitleLabel.setTextColor(palette.textPrimary)
        topicsSubtitleLabel.setTextColor(palette.textSecondary)
        msgTopBar.setBackgroundColor(palette.surface)
        msgSearchBar.setBackgroundColor(palette.surface)
        pinnedBar.background = ripple(ColorDrawable(palette.surfaceAlt))
        pinnedTitle.setTextColor(palette.accent)
        pinnedPreview.setTextColor(palette.textPrimary)
        msgChatTitle.setTextColor(palette.textPrimary)
        msgChatSubtitle.setTextColor(palette.textSecondary)
        composerContextBar.setBackgroundColor(palette.surfaceAlt)
        composerContextLabel.setTextColor(palette.accent)
        composerBar.setBackgroundColor(palette.surface)

        rebuildFolderTabs()
        updateNotificationBadge()
        chatAdapter.notifyDataSetChanged()
        topicAdapter.notifyDataSetChanged()
        msgAdapter.notifyDataSetChanged()
    }

    /** 48dp touch target; [compactBackground] keeps the visible shape at 32dp. */
    private fun compactButton(label: String, descRes: Int = 0, onClick: () -> Unit): Button =
        Button(this).apply {
            text = label
            if (descRes != 0) contentDescription = getString(descRes)
            isAllCaps = false
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            minWidth = dp(48)
            minimumWidth = dp(48)
            minHeight = dp(48)
            minimumHeight = dp(48)
            setPadding(dp(Ui.M), dp(Ui.XS), dp(Ui.M), dp(Ui.XS))
            setOnClickListener { onClick() }
        }

    // The custom background replaced Button's stock ripple, so wrap it in one.
    private fun compactBackground(color: Int) =
        ripple(InsetDrawable(roundedRect(color, dp(Ui.R_MD).toFloat()), 0, dp(Ui.S), 0, dp(Ui.S)))

    /** Touch ripple masked to [content]'s shape, or a bounded rectangle when there is no content. */
    private fun ripple(content: Drawable?) = RippleDrawable(
        ColorStateList.valueOf(palette.textPrimary and 0x00FFFFFF or 0x30000000),
        content,
        if (content == null) ColorDrawable(Color.WHITE) else null,
    )

    /** Short adds/removes/moves; no change crossfade, which flickers on in-place updates. Null when animations are off. */
    private fun listAnimator() = if (!animationsOn) null else DefaultItemAnimator().apply {
        supportsChangeAnimations = false
        addDuration = 150
        removeDuration = 150
        moveDuration = 150
    }

    private fun dp(value: Int): Int =
        TypedValue.applyDimension(
            TypedValue.COMPLEX_UNIT_DIP,
            value.toFloat(),
            resources.displayMetrics,
        ).toInt()

    private fun marginBottom(px: Int) = LinearLayout.LayoutParams(
        ViewGroup.LayoutParams.MATCH_PARENT,
        ViewGroup.LayoutParams.WRAP_CONTENT,
    ).apply { bottomMargin = px }

    private fun bannerParams() = LinearLayout.LayoutParams(
        ViewGroup.LayoutParams.MATCH_PARENT,
        ViewGroup.LayoutParams.WRAP_CONTENT,
    ).apply { setMargins(dp(Ui.GUTTER), dp(Ui.S), dp(Ui.GUTTER), dp(Ui.S)) }

    private fun marginEnd(px: Int) = LinearLayout.LayoutParams(
        ViewGroup.LayoutParams.WRAP_CONTENT,
        ViewGroup.LayoutParams.WRAP_CONTENT,
    ).apply { marginEnd = px }

    private fun marginStart(px: Int) = LinearLayout.LayoutParams(
        ViewGroup.LayoutParams.WRAP_CONTENT,
        ViewGroup.LayoutParams.WRAP_CONTENT,
    ).apply { marginStart = px }

    companion object {
        private const val SCREEN_ANIM_MS = 200L
        private const val PARALLAX = 0.2f
        private val EASE = PathInterpolator(0.4f, 0f, 0.2f, 1f)
        private const val REQ_POST_NOTIFICATIONS = 100
        private const val REQ_PICK_ATTACHMENT = 101
        private const val STATE_CHAT_ID = "active_chat_id"
        private const val STATE_TOPIC_ID = "active_topic_id"
        private const val STATE_FORUM_CHAT_ID = "forum_chat_id"
        private const val STATE_COMPOSER = "composer_text"
    }
}
