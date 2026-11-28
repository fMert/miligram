package org.miligram.app

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.Typeface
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
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.recyclerview.widget.LinearLayoutManager
import androidx.recyclerview.widget.RecyclerView
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.miligram.app.push.MiligramPushService
import uniffi.miligram_core.AuthState
import uniffi.miligram_core.ChatDetails
import uniffi.miligram_core.ChatFolderSummary
import uniffi.miligram_core.ChatSummary
import uniffi.miligram_core.CoreEvent
import uniffi.miligram_core.CoreEventListener
import uniffi.miligram_core.ForumTopicSummary
import uniffi.miligram_core.GroupMemberItem
import uniffi.miligram_core.MediaKind
import uniffi.miligram_core.MessageItem
import uniffi.miligram_core.MessageReactionItem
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

    private val resolvedFilePaths = HashMap<Int, String>()
    private val downloadingFileIds = HashSet<Int>()
    private val autoRequestedFiles = HashSet<Int>()

    private var drawerOpen = false
    private var notificationsConfigured = false

    private sealed class FolderTab {
        object All : FolderTab()
        object Archive : FolderTab()
        data class Folder(val id: Int, val title: String) : FolderTab()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        MiligramSession.init(this)
        userPrefs = MiligramSession.loadPreferences(this)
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
        hydrateFromSession()
        requestNotificationPermissionIfNeeded()
    }

    override fun onStart() {
        super.onStart()
        MiligramSession.attachUi(this) { updateNotificationBadge() }
        hydrateFromSession()
    }

    override fun onStop() {
        saveActiveDraft()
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

    private fun showScreen(screen: Screen) {
        loginView.visibility = if (screen == Screen.LOGIN) View.VISIBLE else View.GONE
        chatListView.visibility = if (screen == Screen.CHATS) View.VISIBLE else View.GONE
        topicsView.visibility = if (screen == Screen.TOPICS) View.VISIBLE else View.GONE
        messageView.visibility = if (screen == Screen.MESSAGES) View.VISIBLE else View.GONE
        if (screen != Screen.CHATS) closeDrawer()
    }

    private fun hydrateFromSession() {
        val snap = MiligramSession.currentSnapshot()
        if (snap != null) {
            currentAuthState = snap.authState
            userPrefs = snap.preferences
            currentMe = snap.me
            chatFolders = snap.folders
            updateDrawerHeader()
            rebuildFolderTabs()
            if (!isGlobalSearchActive) refreshActiveFolderFromCache()
            updateAuthUi(snap.authState)
            if (snap.authState is AuthState.Ready) {
                ensureNotificationsConfigured()
                if (currentMe == null) {
                    MiligramSession.scope.launch { runCatching { MiligramSession.client?.getMe() } }
                }
                if (activeChatId != null) {
                    if (!isMsgSearchActive) {
                        val tid = activeTopicId
                        val cached = if (tid != null) {
                            MiligramSession.cachedTopicMessages(activeChatId!!, tid)
                        } else {
                            MiligramSession.cachedMessages(activeChatId!!)
                        }
                        msgAdapter.submit(cached)
                    }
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
                    refreshActiveFolderFromCache(fallback = event.chats)
                }
                activeForumChat?.let { fc ->
                    findChatById(fc.id, event.chats)?.let { updated ->
                        activeForumChat = updated
                        topicsTitleLabel.text = updated.title
                        topicsSubtitleLabel.text = MiligramLogic.chatSubtitle(updated)
                    }
                }
                activeChatId?.let { id ->
                    val updated = findChatById(id, event.chats)
                    if (updated != null) {
                        activeChat = updated
                        updateMessageHeader(updated)
                    }
                }
            }
            is CoreEvent.MessagesUpdated -> {
                if (event.chatId == activeChatId && !isMsgSearchActive) {
                    val tid = activeTopicId
                    val list = if (tid != null) {
                        MiligramSession.cachedTopicMessages(event.chatId, tid)
                    } else {
                        event.messages
                    }
                    msgAdapter.submit(list)
                    scrollMessagesToBottom()
                }
            }
            is CoreEvent.MessageReceived -> {
                if (event.message.chatId == activeChatId && !isMsgSearchActive) {
                    val tid = activeTopicId
                    if (tid == null || event.message.topicId == tid) {
                        val list = if (tid != null) {
                            MiligramSession.cachedTopicMessages(event.message.chatId, tid)
                        } else {
                            MiligramSession.cachedMessages(event.message.chatId)
                        }
                        msgAdapter.submit(list)
                        scrollMessagesToBottom()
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
                        "Miligram · ${event.state}"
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
            setPadding(dp(20), dp(24), dp(20), dp(24))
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
            setPadding(0, dp(4), 0, dp(16))
        }
        col.addView(loginNotice)

        loginErrorBanner = TextView(this).apply {
            visibility = View.GONE
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            setPadding(dp(12), dp(10), dp(12), dp(10))
            setOnClickListener { clearErrors() }
        }
        col.addView(loginErrorBanner, marginBottom(dp(12)))

        authStatusLabel = TextView(this).apply {
            text = "Status: Disconnected"
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            setPadding(0, 0, 0, dp(12))
        }
        col.addView(authStatusLabel)

        apiIdInput = EditText(this).apply {
            hint = "Telegram API ID (from my.telegram.org)"
            inputType = InputType.TYPE_CLASS_NUMBER
            if (creds.apiId > 0) setText(creds.apiId.toString())
        }
        col.addView(apiIdInput, marginBottom(dp(10)))

        apiHashInput = EditText(this).apply {
            hint = "Telegram API Hash"
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
            if (creds.apiHash.isNotBlank()) setText(creds.apiHash)
        }
        col.addView(apiHashInput, marginBottom(dp(10)))

        useTestDcSwitch = Switch(this).apply {
            text = "Use Telegram Test DC (use_test_dc)"
            isChecked = creds.useTestDc
            setPadding(0, dp(6), 0, dp(12))
        }
        col.addView(useTestDcSwitch)

        connectButton = Button(this).apply {
            text = "Connect TDLib"
            setOnClickListener { onConnectClicked() }
        }
        col.addView(connectButton, marginBottom(dp(20)))

        stepContainer = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            visibility = View.GONE
        }
        stepHintLabel = TextView(this).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            setPadding(0, 0, 0, dp(8))
        }
        stepInput = EditText(this)
        stepSubmitButton = Button(this).apply {
            text = "Submit"
            setOnClickListener { onAuthStepSubmitted() }
        }
        stepContainer.addView(stepHintLabel)
        stepContainer.addView(stepInput, marginBottom(dp(10)))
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
            setPadding(dp(8), dp(8), dp(8), dp(8))
        }

        drawerButton = compactButton("☰") { openDrawer() }
        chatTopBar.addView(drawerButton, marginEnd(dp(8)))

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
            setPadding(dp(8), dp(3), dp(8), dp(3))
            setOnClickListener { showNotificationStatusDialog() }
        }
        chatTopBar.addView(notifBadge, marginEnd(dp(6)))

        globalSearchToggle = compactButton("🔍") { setGlobalSearchVisible(!isGlobalSearchActive) }
        chatTopBar.addView(globalSearchToggle)

        root.addView(chatTopBar)

        globalSearchBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(8), dp(4), dp(8), dp(6))
            visibility = View.GONE
        }
        globalSearchInput = EditText(this).apply {
            hint = "Search chats or @username"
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
        globalSearchClose = compactButton("×") { setGlobalSearchVisible(false) }
        globalSearchBar.addView(globalSearchInput, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        globalSearchBar.addView(globalSearchClose, marginStart(dp(6)))
        root.addView(globalSearchBar)

        folderTabsRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(8), dp(4), dp(8), dp(6))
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
            setPadding(dp(12), dp(8), dp(12), dp(8))
            setOnClickListener { clearErrors() }
        }
        root.addView(chatErrorBanner)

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
            itemAnimator = null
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
            setPadding(dp(8), dp(6), dp(8), dp(6))
        }

        topicsBackButton = compactButton("←") {
            activeForumChat = null
            showScreen(Screen.CHATS)
        }
        topicsTopBar.addView(topicsBackButton, marginEnd(dp(8)))

        val titleCol = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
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

        topicsInfoButton = compactButton("ℹ") { activeForumChat?.let { showChatInfoDialog(it) } }
        topicsTopBar.addView(topicsInfoButton)
        root.addView(topicsTopBar)

        topicsErrorBanner = TextView(this).apply {
            visibility = View.GONE
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            setPadding(dp(12), dp(8), dp(12), dp(8))
            setOnClickListener { clearErrors() }
        }
        root.addView(topicsErrorBanner)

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
            setPadding(dp(8), dp(6), dp(8), dp(6))
        }

        backButton = compactButton("←") { navigateBackFromMessages() }
        msgTopBar.addView(backButton, marginEnd(dp(8)))

        val titleCol = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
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

        msgSearchToggle = compactButton("🔍") { setMessageSearchVisible(!isMsgSearchActive) }
        msgTopBar.addView(msgSearchToggle, marginEnd(dp(4)))

        msgOverflowButton = compactButton("⋮") { showMessageOverflowMenu() }
        msgTopBar.addView(msgOverflowButton)
        root.addView(msgTopBar)

        msgSearchBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(8), dp(4), dp(8), dp(6))
            visibility = View.GONE
        }
        msgSearchInput = EditText(this).apply {
            hint = "Search in chat"
            maxLines = 1
            inputType = InputType.TYPE_CLASS_TEXT
        }
        msgSearchRun = compactButton("Find") { runInChatSearch() }
        msgSearchClose = compactButton("×") { setMessageSearchVisible(false) }
        msgSearchBar.addView(msgSearchInput, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        msgSearchBar.addView(msgSearchRun, marginStart(dp(6)))
        msgSearchBar.addView(msgSearchClose, marginStart(dp(4)))
        root.addView(msgSearchBar)

        msgErrorBanner = TextView(this).apply {
            visibility = View.GONE
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            setPadding(dp(12), dp(8), dp(12), dp(8))
            setOnClickListener { clearErrors() }
        }
        root.addView(msgErrorBanner)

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
        msgRecycler = RecyclerView(this).apply {
            layoutManager = LinearLayoutManager(this@MainActivity).apply { stackFromEnd = true }
            adapter = msgAdapter
            itemAnimator = null
        }
        root.addView(msgRecycler, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))

        composerContextBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(10), dp(6), dp(8), dp(6))
            visibility = View.GONE
        }
        composerContextLabel = TextView(this).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        composerContextCancel = compactButton("×") {
            val wasEditing = editingMessage != null
            clearComposerContext(clearText = wasEditing)
        }
        composerContextBar.addView(composerContextLabel, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        composerContextBar.addView(composerContextCancel, marginStart(dp(6)))
        root.addView(composerContextBar)

        composerBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(8), dp(6), dp(8), dp(6))
        }
        attachButton = compactButton("📎") { launchAttachmentPicker() }
        composerBar.addView(attachButton, marginEnd(dp(6)))

        composerInput = EditText(this).apply {
            hint = "Message"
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

        sendButton = compactButton("Send") { onSendClicked() }
        composerBar.addView(sendButton, marginStart(dp(6)))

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
            setPadding(dp(16), dp(20), dp(16), dp(16))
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
            LinearLayout.LayoutParams(avatarSize, avatarSize).apply { bottomMargin = dp(10) },
        )

        drawerNameLabel = TextView(this).apply {
            text = "Account"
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
                setPadding(dp(16), dp(10), dp(16), dp(10))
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

        addDrawerItem("👤  My Profile") { showMyProfileDialog() }
        addDrawerItem("🔖  Saved Messages") { openSavedMessagesChat() }
        addDrawerItem("👥  Contacts") { showContactsDialog() }
        addDrawerItem("➕  New Group") { showNewGroupDialog() }
        addDrawerItem("📢  New Channel") { showNewChannelDialog() }
        addDrawerItem("⚙  Settings") { showSettingsDialog() }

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

    private fun openDrawer() {
        updateDrawerHeader()
        drawerOpen = true
        drawerOverlay.visibility = View.VISIBLE
        if (currentMe == null) {
            MiligramSession.scope.launch { runCatching { MiligramSession.client?.getMe() } }
        }
    }

    private fun closeDrawer() {
        drawerOpen = false
        drawerOverlay.visibility = View.GONE
    }

    private fun updateDrawerHeader() {
        val me = currentMe
        val displayName = me?.displayName?.takeIf { it.isNotBlank() } ?: "Miligram Account"
        drawerNameLabel.text = displayName
        val subParts = buildList {
            me?.username?.takeIf { it.isNotBlank() }?.let { add("@${it.removePrefix("@")}") }
            me?.phoneNumber?.takeIf { it.isNotBlank() }?.let { add(it) }
        }
        drawerSubLabel.text = subParts.joinToString(" · ").ifBlank { "Tap to view profile" }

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
            "Profile not loaded yet."
        } else {
            buildString {
                appendLine("Name: ${me.displayName.ifBlank { "${me.firstName} ${me.lastName}".trim() }}")
                if (me.username.isNotBlank()) appendLine("Username: @${me.username.removePrefix("@")}")
                if (me.phoneNumber.isNotBlank()) appendLine("Phone: ${me.phoneNumber}")
                if (me.bio.isNotBlank()) appendLine("Bio: ${me.bio}")
                me.birthday?.takeIf { it.isNotBlank() }?.let { appendLine("Birthday: $it") }
                if (me.statusText.isNotBlank()) appendLine("Status: ${me.statusText}")
                append("User ID: ${me.id}")
            }
        }
        AlertDialog.Builder(this)
            .setTitle("My Profile")
            .setMessage(body)
            .setPositiveButton("Close", null)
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
                            .setTitle("Contacts")
                            .setMessage("No contacts returned.")
                            .setPositiveButton("Close", null)
                            .show()
                        return@onSuccess
                    }
                    val container = LinearLayout(this@MainActivity).apply {
                        orientation = LinearLayout.VERTICAL
                        setPadding(dp(12), dp(8), dp(12), dp(8))
                    }
                    val filterInput = EditText(this@MainActivity).apply {
                        hint = "Filter contacts..."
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
                    container.addView(filterInput, marginBottom(dp(6)))
                    container.addView(listView, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(320)))

                    val dialog = AlertDialog.Builder(this@MainActivity)
                        .setTitle("Contacts (${contacts.size})")
                        .setView(container)
                        .setNegativeButton("Close", null)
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
                    setPadding(dp(16), dp(10), dp(16), dp(4))
                }
                val titleInput = EditText(this@MainActivity).apply {
                    hint = "Group title"
                    maxLines = 1
                }
                col.addView(titleInput, marginBottom(dp(8)))

                val listView = ListView(this@MainActivity).apply {
                    choiceMode = ListView.CHOICE_MODE_MULTIPLE
                    adapter = ArrayAdapter(
                        this@MainActivity,
                        android.R.layout.simple_list_item_multiple_choice,
                        contacts.map { it.displayName.ifBlank { "User #${it.id}" } },
                    )
                }
                col.addView(listView, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(260)))

                AlertDialog.Builder(this@MainActivity)
                    .setTitle("New Group")
                    .setView(col)
                    .setPositiveButton("Create") { _, _ ->
                        val title = titleInput.text.toString().trim()
                        if (title.isEmpty()) {
                            showError("Group title cannot be empty.")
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
                    .setNegativeButton("Cancel", null)
                    .show()
            }
        }
    }

    private fun showNewChannelDialog() {
        val client = MiligramSession.client ?: return
        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16), dp(10), dp(16), dp(4))
        }
        val titleInput = EditText(this).apply {
            hint = "Channel title"
            maxLines = 1
        }
        val descInput = EditText(this).apply {
            hint = "Description (optional)"
            maxLines = 3
        }
        col.addView(titleInput, marginBottom(dp(8)))
        col.addView(descInput)

        AlertDialog.Builder(this)
            .setTitle("New Channel")
            .setView(col)
            .setPositiveButton("Create") { _, _ ->
                val title = titleInput.text.toString().trim()
                if (title.isEmpty()) {
                    showError("Channel title cannot be empty.")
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
            .setNegativeButton("Cancel", null)
            .show()
    }

    private fun showSettingsDialog() {
        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16), dp(12), dp(16), dp(8))
        }

        fun addPrefSwitch(label: String, initial: Boolean, onChange: (Boolean) -> Unit) {
            val sw = Switch(this).apply {
                text = label
                isChecked = initial
                setPadding(0, dp(8), 0, dp(8))
                setOnCheckedChangeListener { _, checked -> onChange(checked) }
            }
            col.addView(sw, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        }

        addPrefSwitch("Default delete for everyone", userPrefs.defaultDeleteForEveryone) { v ->
            updateUserPrefs(userPrefs.copy(defaultDeleteForEveryone = v))
        }
        addPrefSwitch("Forward without sender (send copy)", userPrefs.forwardWithoutSender) { v ->
            updateUserPrefs(userPrefs.copy(forwardWithoutSender = v))
        }
        addPrefSwitch("Show exact timestamps (HH:MM:SS)", userPrefs.showExactTimestamps) { v ->
            updateUserPrefs(userPrefs.copy(showExactTimestamps = v))
            chatAdapter.notifyDataSetChanged()
            topicAdapter.notifyDataSetChanged()
            msgAdapter.notifyDataSetChanged()
        }
        addPrefSwitch("AMOLED #000000 black theme", userPrefs.amoledBlackTheme) { v ->
            updateUserPrefs(userPrefs.copy(amoledBlackTheme = v))
            palette = ThemePalette.resolve(this, v)
            applyTheme()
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
        col.addView(sortRow, marginBottom(dp(10)))

        val notifStatus = TextView(this).apply {
            text = "Notifications: ${MiligramSession.notificationMode.shortLabel} — ${MiligramSession.notificationDetail}"
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            setPadding(0, dp(4), 0, dp(10))
        }
        col.addView(notifStatus)

        val scroll = ScrollView(this).apply { addView(col) }
        AlertDialog.Builder(this)
            .setTitle("Settings")
            .setView(scroll)
            .setPositiveButton("Done", null)
            .setNeutralButton("Re-check Push") { _, _ ->
                notificationsConfigured = false
                ensureNotificationsConfigured()
            }
            .setNegativeButton("Log Out") { _, _ -> confirmLogOut() }
            .show()
    }

    private fun confirmLogOut() {
        val client = MiligramSession.client ?: return
        AlertDialog.Builder(this)
            .setTitle("Log Out?")
            .setMessage("Sign out of this Telegram session on this device?")
            .setPositiveButton("Log Out") { _, _ ->
                MiligramSession.scope.launch {
                    val res = runCatching { client.logOut() }
                    withContext(Dispatchers.Main) {
                        res.onFailure { err -> showError(MiligramLogic.formatError(err)) }
                    }
                }
            }
            .setNegativeButton("Cancel", null)
            .show()
    }

    private fun showNotificationStatusDialog() {
        AlertDialog.Builder(this)
            .setTitle("Notifications (${MiligramSession.notificationMode.shortLabel})")
            .setMessage(MiligramSession.notificationDetail)
            .setPositiveButton("Re-check") { _, _ ->
                notificationsConfigured = false
                ensureNotificationsConfigured()
            }
            .setNegativeButton("Close", null)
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
                FolderTab.All -> "All"
                FolderTab.Archive -> "Archive"
                is FolderTab.Folder -> tab.title.ifBlank { "Folder #${tab.id}" }
            }
            val pill = TextView(this).apply {
                text = label
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
                typeface = if (selected) Typeface.DEFAULT_BOLD else Typeface.DEFAULT
                setPadding(dp(12), dp(6), dp(12), dp(6))
                background = roundedRect(if (selected) palette.accent else palette.surfaceAlt, dp(14).toFloat())
                setTextColor(if (selected) palette.accentText else palette.textPrimary)
                setOnClickListener { selectFolderTab(tab) }
            }
            folderTabsRow.addView(pill, marginEnd(dp(6)))
        }
    }

    private fun selectFolderTab(tab: FolderTab) {
        activeFolder = tab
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

    private fun refreshActiveFolderFromCache(fallback: List<ChatSummary>? = null) {
        val client = MiligramSession.client
        val chats = if (client != null) {
            when (val tab = activeFolder) {
                FolderTab.All -> client.chatsForFolder(null, false)
                FolderTab.Archive -> client.chatsForFolder(null, true)
                is FolderTab.Folder -> client.chatsForFolder(tab.id, false)
            }
        } else {
            fallback.orEmpty()
        }
        chatAdapter.submit(chats)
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
            if (chat.isPinned) "Unpin chat" else "Pin chat",
            if (chat.isMuted) "Unmute notifications" else "Mute notifications",
            if (chat.isArchived) "Unarchive chat" else "Archive chat",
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
        authStatusLabel.text = "Status: Connecting..."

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
                    authStatusLabel.text = "Status: Error"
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
        val prevChatId = activeChatId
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
        updateMessageHeader(chat)

        // Restore draft without triggering sendTyping.
        suppressTypingWatcher = true
        val draft = chat.draftText.orEmpty()
        composerInput.setText(draft)
        composerInput.setSelection(draft.length)
        suppressTypingWatcher = false

        msgAdapter.submit(MiligramSession.cachedMessages(chat.id))
        showScreen(Screen.MESSAGES)
        scrollMessagesToBottom()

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
        setMessageSearchVisible(false)
        clearComposerContext(clearText = false)

        activeForumChat = chat
        activeChatId = chat.id
        activeChat = chat
        activeTopicId = topic.forumTopicId
        activeTopic = topic
        updateMessageHeader(chat)

        suppressTypingWatcher = true
        composerInput.text.clear()
        suppressTypingWatcher = false

        msgAdapter.submit(MiligramSession.cachedTopicMessages(chat.id, topic.forumTopicId))
        showScreen(Screen.MESSAGES)
        scrollMessagesToBottom()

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

    private fun updateMessageHeader(chat: ChatSummary) {
        val topic = activeTopic
        msgChatTitle.text = if (topic != null) "${chat.title} · ${topic.name}" else chat.title
        msgChatSubtitle.text = MiligramLogic.chatSubtitle(chat)
        msgChatSubtitle.setTextColor(
            if (!chat.typingStatus.isNullOrBlank()) palette.accent else palette.textSecondary,
        )
    }

    private fun setMessageSearchVisible(visible: Boolean) {
        isMsgSearchActive = visible
        msgSearchBar.visibility = if (visible) View.VISIBLE else View.GONE
        if (!visible) {
            msgSearchInput.text.clear()
            activeChatId?.let { id ->
                val tid = activeTopicId
                val cached = if (tid != null) {
                    MiligramSession.cachedTopicMessages(id, tid)
                } else {
                    MiligramSession.cachedMessages(id)
                }
                msgAdapter.submit(cached)
                scrollMessagesToBottom()
            }
        } else {
            msgSearchInput.requestFocus()
        }
    }

    private fun runInChatSearch() {
        val chatId = activeChatId ?: return
        val client = MiligramSession.client ?: return
        val query = msgSearchInput.text.toString().trim()
        if (query.isEmpty()) {
            val tid = activeTopicId
            val cached = if (tid != null) {
                MiligramSession.cachedTopicMessages(chatId, tid)
            } else {
                MiligramSession.cachedMessages(chatId)
            }
            msgAdapter.submit(cached)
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
        popup.menu.add(0, 1, 0, "Chat info")
        popup.menu.add(0, 2, 1, if (chat.isMuted) "Unmute" else "Mute")
        popup.menu.add(0, 3, 2, if (chat.isPinned) "Unpin" else "Pin")
        popup.menu.add(0, 4, 3, if (chat.isArchived) "Unarchive" else "Archive")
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
            appendLine("Title: ${chat.title}")
            appendLine("Type: ${MiligramLogic.chatKindLabel(chat.kind)}")
            if (chat.statusSubtitle.isNotBlank()) appendLine("Status: ${chat.statusSubtitle}")
            appendLine("Pinned: ${if (chat.isPinned) "Yes" else "No"} · Muted: ${if (chat.isMuted) "Yes" else "No"} · Archived: ${if (chat.isArchived) "Yes" else "No"}")
            append("Chat ID: ${chat.id}")
        }
        AlertDialog.Builder(this)
            .setTitle("Chat Info")
            .setMessage(info)
            .setPositiveButton("Close", null)
            .show()
    }

    private fun showRichChatInfoDialog(chat: ChatSummary, details: ChatDetails) {
        val client = MiligramSession.client
        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16), dp(12), dp(16), dp(12))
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
            col.addView(valTv, marginBottom(dp(8)))
        }

        val headerTitle = TextView(this).apply {
            text = details.title.ifBlank { chat.title }
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 18f)
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(palette.textPrimary)
        }
        col.addView(headerTitle)

        val subtitleText = details.subtitle.ifBlank { MiligramLogic.chatSubtitle(chat) }
        val kindSuffix = if (chat.isForum) "${MiligramLogic.chatKindLabel(chat.kind)} · Forum" else MiligramLogic.chatKindLabel(chat.kind)
        val headerSub = TextView(this).apply {
            text = if (subtitleText.isNotBlank()) "$subtitleText · $kindSuffix" else kindSuffix
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            setTextColor(palette.textSecondary)
        }
        col.addView(headerSub, marginBottom(dp(12)))

        addField("Bio", details.bio)
        addField("Description", details.description)
        details.birthday?.takeIf { it.isNotBlank() }?.let { addField("Birthday", it) }
        details.username.takeIf { it.isNotBlank() }?.let { addField("Username", "@${it.removePrefix("@")}") }
        addField("Phone", details.phoneNumber)
        addField("Invite Link", details.inviteLink)

        val mediaSummary = MiligramLogic.formatMediaCounts(details)
        if (mediaSummary.isNotBlank()) {
            val mediaCard = TextView(this).apply {
                text = mediaSummary
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
                setTextColor(palette.textPrimary)
                background = roundedRect(palette.surfaceAlt, dp(8).toFloat())
                setPadding(dp(10), dp(8), dp(10), dp(8))
            }
            col.addView(mediaCard, marginBottom(dp(12)))
        }

        val dialogHolder = arrayOfNulls<AlertDialog>(1)
        if (details.members.isNotEmpty()) {
            val totalCount = if (details.memberCount > 0u) details.memberCount else details.members.size.toUInt()
            val membersHeader = TextView(this).apply {
                text = "Members ($totalCount)"
                setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
                typeface = Typeface.DEFAULT_BOLD
                setTextColor(palette.accent)
            }
            col.addView(membersHeader, marginBottom(dp(6)))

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
            .setTitle("Chat Info")
            .setView(scroll)
            .setPositiveButton("Close", null)
            .create()
        dialogHolder[0] = dialog
        dialog.show()
    }

    private fun buildMemberRow(member: GroupMemberItem, onTap: (GroupMemberItem) -> Unit): LinearLayout {
        val u = member.user
        val displayName = u.displayName.ifBlank { "${u.firstName} ${u.lastName}".trim() }.ifBlank { "User #${u.id}" }
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(0, dp(6), 0, dp(6))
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
        row.addView(avatarBox, LinearLayout.LayoutParams(avatarSize, avatarSize).apply { marginEnd = dp(10) })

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
                setPadding(dp(6), dp(1), dp(6), dp(1))
                background = roundedRect(palette.surfaceAlt, dp(6).toFloat())
            }
            nameRow.addView(roleTv, marginStart(dp(6)))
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
        val snippet = msg.text.ifBlank { msg.mediaFileName ?: msg.mediaKind.name.lowercase(Locale.ROOT) }
        composerContextLabel.text = "Replying to ${msg.senderName}: ${snippet.take(50)}"
        composerContextBar.visibility = View.VISIBLE
        sendButton.text = "Send"
        composerInput.requestFocus()
    }

    private fun enterEditMode(msg: MessageItem) {
        replyingTo = null
        editingMessage = msg
        composerContextLabel.text = "Editing message"
        composerContextBar.visibility = View.VISIBLE
        sendButton.text = "Save"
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
        sendButton.text = "Send"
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

        MiligramSession.scope.launch {
            val res = runCatching {
                val mime = contentResolver.getType(uri)
                val name = queryDisplayName(uri) ?: "attachment_${System.currentTimeMillis()}"
                val safeName = name.replace(Regex("[^A-Za-z0-9._-]"), "_")
                val dest = File(cacheDir, "upload_${System.currentTimeMillis()}_$safeName")
                contentResolver.openInputStream(uri)?.use { input ->
                    dest.outputStream().use { output -> input.copyTo(output) }
                } ?: error("Unable to read selected file.")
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
        if (local != null) {
            openLocalFile(local, msg.mediaKind)
            return
        }
        val fid = targetFileId ?: msg.downloadFileId ?: msg.mediaFileId ?: return
        val client = MiligramSession.client ?: return
        downloadingFileIds.add(fid)
        msgAdapter.notifyDataSetChanged()
        MiligramSession.scope.launch {
            val res = runCatching { client.downloadFile(fid, 16) }
            withContext(Dispatchers.Main) {
                downloadingFileIds.remove(fid)
                res.onSuccess { path ->
                    if (!path.isNullOrBlank()) {
                        resolvedFilePaths[fid] = path
                        msgAdapter.notifyDataSetChanged()
                    }
                }.onFailure { err ->
                    msgAdapter.notifyDataSetChanged()
                    showError(MiligramLogic.formatError(err))
                }
            }
        }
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
            startActivity(Intent.createChooser(intent, file.name))
        }.onFailure { err ->
            showError("Unable to open file: ${MiligramLogic.formatError(err)}")
        }
    }

    private fun showMessageActionsDialog(item: MessageItem) {
        val chatId = activeChatId ?: return
        val client = MiligramSession.client ?: return
        val actions = mutableListOf<Pair<String, () -> Unit>>()
        if (item.id > 0L) {
            actions += "Reply" to { enterReplyMode(item) }
            if (item.isOutgoing && item.mediaKind == MediaKind.NONE) {
                actions += "Edit" to { enterEditMode(item) }
            }
            actions += "Forward" to { showForwardDialog(item) }
            actions += "React" to { showReactionPickerDialog(item) }
            actions += "Pin" to {
                MiligramSession.scope.launch {
                    val res = runCatching { client.pinMessage(chatId, item.id) }
                    withContext(Dispatchers.Main) {
                        res.onFailure { err -> showError(MiligramLogic.formatError(err)) }
                    }
                }
            }
            if (item.isOutgoing) {
                actions += "Delete" to { confirmDeleteMessage(item) }
            }
        }
        if (actions.isEmpty()) return

        AlertDialog.Builder(this)
            .setTitle(item.senderName.ifBlank { "Message" })
            .setItems(actions.map { it.first }.toTypedArray()) { _, which ->
                actions[which].second()
            }
            .show()
    }

    private fun showReactionPickerDialog(item: MessageItem) {
        val emojis = arrayOf("👍", "❤️", "😂", "🔥", "👏")
        AlertDialog.Builder(this)
            .setTitle("React")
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

    private fun showForwardDialog(item: MessageItem) {
        val fromChatId = activeChatId ?: return
        val client = MiligramSession.client ?: return
        val targets = MiligramSession.cachedChats()
        if (targets.isEmpty()) {
            showError("No chats loaded to forward to.")
            return
        }

        val col = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(12), dp(8), dp(12), dp(8))
        }
        val hideSenderCheck = CheckBox(this).apply {
            text = "Forward without sender (send copy)"
            isChecked = userPrefs.forwardWithoutSender
        }
        col.addView(hideSenderCheck, marginBottom(dp(6)))

        val listView = ListView(this).apply {
            adapter = ArrayAdapter(
                this@MainActivity,
                android.R.layout.simple_list_item_1,
                targets.map { it.title },
            )
        }
        col.addView(listView, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(300)))

        val dialog = AlertDialog.Builder(this)
            .setTitle("Forward to...")
            .setView(col)
            .setNegativeButton("Cancel", null)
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
            text = "Delete for everyone"
            isChecked = userPrefs.defaultDeleteForEveryone
            setPadding(dp(16), dp(8), dp(16), dp(4))
        }
        AlertDialog.Builder(this)
            .setTitle("Delete message?")
            .setView(revokeCheck)
            .setPositiveButton("Delete") { _, _ ->
                val revoke = revokeCheck.isChecked
                MiligramSession.scope.launch {
                    val res = runCatching { client.deleteMessages(chatId, listOf(item.id), revoke) }
                    withContext(Dispatchers.Main) {
                        res.onFailure { err -> showError(MiligramLogic.formatError(err)) }
                    }
                }
            }
            .setNegativeButton("Cancel", null)
            .show()
    }

    // ---- UI State & Theme Application ----

    private fun findChatById(chatId: Long, extra: List<ChatSummary> = emptyList()): ChatSummary? {
        extra.firstOrNull { it.id == chatId }?.let { return it }
        val snap = MiligramSession.currentSnapshot() ?: return null
        return snap.chats.firstOrNull { it.id == chatId }
            ?: snap.archivedChats.firstOrNull { it.id == chatId }
    }

    private fun updateAuthUi(state: AuthState) {
        authStatusLabel.text = "Status: ${authStateLabel(state)}"
        when (state) {
            is AuthState.WaitPhoneNumber -> {
                stepContainer.visibility = View.VISIBLE
                stepHintLabel.text = "Enter phone number (international format, e.g. +1...)"
                stepInput.hint = "+15550100"
                stepInput.inputType = InputType.TYPE_CLASS_PHONE
                stepSubmitButton.text = "Send Code"
            }
            is AuthState.WaitCode -> {
                stepContainer.visibility = View.VISIBLE
                stepHintLabel.text = "Enter login code (${state.codeInfo.ifBlank { "check Telegram" }})"
                stepInput.hint = "12345"
                stepInput.inputType = InputType.TYPE_CLASS_NUMBER
                stepSubmitButton.text = "Verify Code"
            }
            is AuthState.WaitPassword -> {
                stepContainer.visibility = View.VISIBLE
                val hint = state.passwordHint.takeIf { it.isNotBlank() }?.let { " (hint: $it)" }.orEmpty()
                stepHintLabel.text = "Enter 2FA password$hint"
                stepInput.hint = "Password"
                stepInput.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
                stepSubmitButton.text = "Unlock"
            }
            else -> {
                stepContainer.visibility = View.GONE
            }
        }
    }

    private fun authStateLabel(state: AuthState): String = when (state) {
        is AuthState.Uninitialized -> "Disconnected"
        is AuthState.WaitTdlibParameters -> "Configuring TDLib..."
        is AuthState.WaitPhoneNumber -> "Waiting for phone number"
        is AuthState.WaitOtherDeviceConfirmation -> "Waiting for QR confirmation"
        is AuthState.WaitCode -> "Waiting for login code"
        is AuthState.WaitPassword -> "Waiting for 2FA password"
        is AuthState.WaitRegistration -> "Registration required (use official client)"
        is AuthState.Ready -> "Connected"
        is AuthState.LoggingOut -> "Logging out..."
        is AuthState.Closing -> "Closing..."
        is AuthState.Closed -> "Closed"
    }

    private fun updateNotificationBadge() {
        notifBadge.text = MiligramSession.notificationMode.shortLabel
        notifBadge.background = roundedRect(palette.badgeBg, dp(8).toFloat())
        notifBadge.setTextColor(palette.badgeText)
    }

    private fun showError(message: String) {
        listOf(loginErrorBanner, chatErrorBanner, topicsErrorBanner, msgErrorBanner).forEach { banner ->
            banner.text = "$message  (tap to dismiss)"
            banner.visibility = View.VISIBLE
        }
    }

    private fun clearErrors() {
        loginErrorBanner.visibility = View.GONE
        chatErrorBanner.visibility = View.GONE
        topicsErrorBanner.visibility = View.GONE
        msgErrorBanner.visibility = View.GONE
    }

    private fun scrollMessagesToBottom() {
        val count = msgAdapter.itemCount
        if (count > 0) msgRecycler.scrollToPosition(count - 1)
    }

    private fun applyTheme() {
        window.statusBarColor = palette.bg
        window.navigationBarColor = palette.bg
        WindowInsetsControllerCompat(window, window.decorView).apply {
            isAppearanceLightStatusBars = !palette.isDark
            isAppearanceLightNavigationBars = !palette.isDark
        }

        rootContainer.setBackgroundColor(palette.bg)
        loginView.setBackgroundColor(palette.bg)
        chatListView.setBackgroundColor(palette.bg)
        topicsView.setBackgroundColor(palette.bg)
        messageView.setBackgroundColor(palette.bg)
        drawerPanel.setBackgroundColor(palette.surface)
        drawerHeader.setBackgroundColor(palette.surfaceAlt)
        drawerNameLabel.setTextColor(palette.textPrimary)
        drawerSubLabel.setTextColor(palette.textSecondary)
        drawerMenuItems.forEach { it.setTextColor(palette.textPrimary) }

        loginTitle.setTextColor(palette.textPrimary)
        loginNotice.setTextColor(palette.textSecondary)
        authStatusLabel.setTextColor(palette.accent)
        stepHintLabel.setTextColor(palette.textPrimary)
        useTestDcSwitch.setTextColor(palette.textPrimary)

        listOf(apiIdInput, apiHashInput, stepInput, composerInput, globalSearchInput, msgSearchInput).forEach { input ->
            input.setTextColor(palette.textPrimary)
            input.setHintTextColor(palette.textSecondary)
            input.background = roundedRect(palette.surfaceAlt, dp(8).toFloat())
            input.setPadding(dp(12), dp(9), dp(12), dp(9))
        }

        listOf(loginErrorBanner, chatErrorBanner, topicsErrorBanner, msgErrorBanner).forEach { banner ->
            banner.background = roundedRect(palette.errorBg, dp(6).toFloat())
            banner.setTextColor(palette.errorText)
        }

        listOf(connectButton, stepSubmitButton, sendButton, msgSearchRun).forEach { btn ->
            btn.background = roundedRect(palette.accent, dp(8).toFloat())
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
            attachButton,
            composerContextCancel,
        ).forEach { btn ->
            btn.background = roundedRect(palette.surfaceAlt, dp(6).toFloat())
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

    private fun compactButton(label: String, onClick: () -> Unit): Button =
        Button(this).apply {
            text = label
            isAllCaps = false
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            minWidth = 0
            minimumWidth = 0
            minHeight = dp(34)
            minimumHeight = dp(34)
            setPadding(dp(10), dp(4), dp(10), dp(4))
            setOnClickListener { onClick() }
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

    private fun marginEnd(px: Int) = LinearLayout.LayoutParams(
        ViewGroup.LayoutParams.WRAP_CONTENT,
        ViewGroup.LayoutParams.WRAP_CONTENT,
    ).apply { marginEnd = px }

    private fun marginStart(px: Int) = LinearLayout.LayoutParams(
        ViewGroup.LayoutParams.WRAP_CONTENT,
        ViewGroup.LayoutParams.WRAP_CONTENT,
    ).apply { marginStart = px }

    companion object {
        private const val REQ_POST_NOTIFICATIONS = 100
        private const val REQ_PICK_ATTACHMENT = 101
    }
}
