package org.miligram.app

import android.graphics.Color
import android.graphics.Outline
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.TextUtils
import android.text.method.LinkMovementMethod
import android.text.style.RelativeSizeSpan
import android.text.style.StrikethroughSpan
import android.text.style.StyleSpan
import android.text.style.TypefaceSpan
import android.text.style.URLSpan
import android.text.style.UnderlineSpan
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.ViewOutlineProvider
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import androidx.recyclerview.widget.RecyclerView
import uniffi.miligram_core.ChatSummary
import uniffi.miligram_core.ForumTopicSummary
import uniffi.miligram_core.MediaKind
import uniffi.miligram_core.MessageItem
import uniffi.miligram_core.MessageReactionItem
import uniffi.miligram_core.TextSpanKind
import uniffi.miligram_core.fitMediaBounds
import uniffi.miligram_core.formatDateLabel
import uniffi.miligram_core.formatFileSize
import uniffi.miligram_core.formatTimestamp
import uniffi.miligram_core.renderRichText

internal fun roundedRect(color: Int, radiusPx: Float): GradientDrawable =
    GradientDrawable().apply {
        setColor(color)
        cornerRadius = radiusPx
    }

internal fun circleDrawable(color: Int): GradientDrawable =
    GradientDrawable().apply {
        shape = GradientDrawable.OVAL
        setColor(color)
    }

private class SafeUrlSpan(url: String) : URLSpan(url) {
    override fun onClick(widget: View) {
        runCatching { super.onClick(widget) }
    }
}

private fun buildFormattedBody(msg: MessageItem): Pair<CharSequence, Boolean> {
    val rendered = renderRichText(msg.text, msg.entities)
    val plain = rendered.plainText
    if (rendered.spans.isEmpty()) return plain to false
    val sb = SpannableStringBuilder(plain)
    var hasLinks = false
    for (span in rendered.spans) {
        val start = MiligramLogic.utf8ByteOffsetToCharIndex(plain, span.start.toInt())
            .coerceIn(0, plain.length)
        val end = MiligramLogic.utf8ByteOffsetToCharIndex(plain, span.end.toInt())
            .coerceIn(start, plain.length)
        if (start >= end) continue
        val flags = Spanned.SPAN_EXCLUSIVE_EXCLUSIVE
        when (span.kind) {
            TextSpanKind.BOLD -> sb.setSpan(StyleSpan(Typeface.BOLD), start, end, flags)
            TextSpanKind.HEADING -> {
                sb.setSpan(StyleSpan(Typeface.BOLD), start, end, flags)
                sb.setSpan(RelativeSizeSpan(1.1f), start, end, flags)
            }
            TextSpanKind.ITALIC -> sb.setSpan(StyleSpan(Typeface.ITALIC), start, end, flags)
            TextSpanKind.CODE -> sb.setSpan(TypefaceSpan("monospace"), start, end, flags)
            TextSpanKind.STRIKETHROUGH -> sb.setSpan(StrikethroughSpan(), start, end, flags)
            TextSpanKind.UNDERLINE -> sb.setSpan(UnderlineSpan(), start, end, flags)
            TextSpanKind.LINK -> {
                val rawUrl = span.url?.takeIf { it.isNotBlank() } ?: plain.substring(start, end)
                val url = MiligramLogic.normalizeLinkUrl(rawUrl)
                if (url.isNotBlank()) {
                    sb.setSpan(SafeUrlSpan(url), start, end, flags)
                    hasLinks = true
                }
            }
        }
    }
    return sb to hasLinks
}

internal class ChatListAdapter(
    private val paletteProvider: () -> ThemePalette,
    private val exactTimestampProvider: () -> Boolean,
    private val resolvedFilePath: (Int?) -> String?,
    private val onRequestDownload: (Int) -> Unit,
    private val onClick: (ChatSummary) -> Unit,
    private val onLongClick: (ChatSummary) -> Unit,
) : RecyclerView.Adapter<ChatListAdapter.Holder>() {

    private var items: List<ChatSummary> = emptyList()

    fun submit(chats: List<ChatSummary>) {
        items = chats
        notifyDataSetChanged()
    }

    fun hasFileId(fileId: Int): Boolean = items.any { it.avatarFileId == fileId }

    fun hasChatId(chatId: Long): Boolean = items.any { it.id == chatId }

    override fun getItemCount(): Int = items.size

    override fun onCreateViewHolder(parent: ViewGroup, viewType: Int): Holder {
        val ctx = parent.context
        val d = ctx.resources.displayMetrics.density
        fun px(v: Int) = (v * d).toInt()

        val row = LinearLayout(ctx).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(px(12), px(10), px(12), px(10))
            layoutParams = RecyclerView.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            )
        }

        val avatarSize = px(46)
        val avatarBox = FrameLayout(ctx)
        val avatarInitials = TextView(ctx).apply {
            gravity = Gravity.CENTER
            setTextColor(Color.WHITE)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
            typeface = Typeface.DEFAULT_BOLD
        }
        val avatarImg = ImageView(ctx).apply {
            scaleType = ImageView.ScaleType.CENTER_CROP
            visibility = View.GONE
        }
        avatarBox.addView(avatarInitials, FrameLayout.LayoutParams(avatarSize, avatarSize))
        avatarBox.addView(avatarImg, FrameLayout.LayoutParams(avatarSize, avatarSize))
        row.addView(
            avatarBox,
            LinearLayout.LayoutParams(avatarSize, avatarSize).apply { marginEnd = px(12) },
        )

        val leftCol = LinearLayout(ctx).apply { orientation = LinearLayout.VERTICAL }
        val title = TextView(ctx).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
            typeface = Typeface.DEFAULT_BOLD
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        val preview = TextView(ctx).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        leftCol.addView(title)
        leftCol.addView(preview)
        row.addView(leftCol, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))

        val rightCol = LinearLayout(ctx).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.END
            setPadding(px(8), 0, 0, 0)
        }
        val time = TextView(ctx).apply { setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f) }
        val unread = TextView(ctx).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f)
            setPadding(px(6), px(1), px(6), px(1))
        }
        rightCol.addView(time)
        rightCol.addView(unread)
        row.addView(rightCol)

        return Holder(row, avatarInitials, avatarImg, title, preview, time, unread)
    }

    override fun onBindViewHolder(holder: Holder, position: Int) {
        val chat = items[position]
        val p = paletteProvider()
        val d = holder.itemView.resources.displayMetrics.density
        val avatarPx = (46 * d).toInt()

        holder.itemView.setBackgroundColor(p.bg)
        holder.avatarInitials.text = MiligramLogic.initials(chat.title)
        holder.avatarInitials.background = circleDrawable(MiligramLogic.avatarColor(chat.id))

        val avatarPath = chat.avatarPath?.takeIf { it.isNotBlank() } ?: resolvedFilePath(chat.avatarFileId)
        if (avatarPath == null && chat.avatarFileId != null) {
            onRequestDownload(chat.avatarFileId!!)
        }
        ImageCache.loadInto(holder.avatarImg, avatarPath, avatarPx, circular = true) { ok ->
            holder.avatarImg.visibility = if (ok) View.VISIBLE else View.GONE
        }

        val pinPrefix = if (chat.isPinned) "📌 " else ""
        val forumPrefix = if (chat.isForum) "📑 " else ""
        val muteSuffix = if (chat.isMuted) " 🔇" else ""
        holder.title.text = "$pinPrefix$forumPrefix${chat.title}$muteSuffix"
        holder.title.setTextColor(p.textPrimary)

        holder.preview.text = MiligramLogic.chatPreviewText(chat)
        holder.preview.setTextColor(
            when {
                !chat.typingStatus.isNullOrBlank() -> p.accent
                !chat.draftText.isNullOrBlank() -> p.errorText
                else -> p.textSecondary
            },
        )

        holder.time.text = formatTimestamp(chat.lastMessageTimestamp, exactTimestampProvider())
        holder.time.setTextColor(p.textSecondary)

        if (chat.unreadCount > 0u) {
            holder.unread.visibility = View.VISIBLE
            holder.unread.text = chat.unreadCount.toString()
            holder.unread.background = roundedRect(if (chat.isMuted) p.surfaceAlt else p.badgeBg, 10f * d)
            holder.unread.setTextColor(if (chat.isMuted) p.textSecondary else p.badgeText)
        } else {
            holder.unread.visibility = View.GONE
        }

        holder.itemView.setOnClickListener { onClick(chat) }
        holder.itemView.setOnLongClickListener {
            onLongClick(chat)
            true
        }
    }

    class Holder(
        root: View,
        val avatarInitials: TextView,
        val avatarImg: ImageView,
        val title: TextView,
        val preview: TextView,
        val time: TextView,
        val unread: TextView,
    ) : RecyclerView.ViewHolder(root)
}

internal class ForumTopicListAdapter(
    private val paletteProvider: () -> ThemePalette,
    private val exactTimestampProvider: () -> Boolean,
    private val onClick: (ForumTopicSummary) -> Unit,
) : RecyclerView.Adapter<ForumTopicListAdapter.Holder>() {

    private var items: List<ForumTopicSummary> = emptyList()

    fun submit(topics: List<ForumTopicSummary>) {
        items = topics
        notifyDataSetChanged()
    }

    override fun getItemCount(): Int = items.size

    override fun onCreateViewHolder(parent: ViewGroup, viewType: Int): Holder {
        val ctx = parent.context
        val d = ctx.resources.displayMetrics.density
        fun px(v: Int) = (v * d).toInt()

        val row = LinearLayout(ctx).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            setPadding(px(12), px(10), px(12), px(10))
            layoutParams = RecyclerView.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            )
        }

        val iconSize = px(40)
        val icon = TextView(ctx).apply {
            gravity = Gravity.CENTER
            setTextColor(Color.WHITE)
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
            typeface = Typeface.DEFAULT_BOLD
        }
        row.addView(icon, LinearLayout.LayoutParams(iconSize, iconSize).apply { marginEnd = px(12) })

        val leftCol = LinearLayout(ctx).apply { orientation = LinearLayout.VERTICAL }
        val title = TextView(ctx).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
            typeface = Typeface.DEFAULT_BOLD
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        val preview = TextView(ctx).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            maxLines = 1
            ellipsize = TextUtils.TruncateAt.END
        }
        leftCol.addView(title)
        leftCol.addView(preview)
        row.addView(leftCol, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))

        val rightCol = LinearLayout(ctx).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.END
            setPadding(px(8), 0, 0, 0)
        }
        val time = TextView(ctx).apply { setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f) }
        val unread = TextView(ctx).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f)
            setPadding(px(6), px(1), px(6), px(1))
        }
        rightCol.addView(time)
        rightCol.addView(unread)
        row.addView(rightCol)

        return Holder(row, icon, title, preview, time, unread)
    }

    override fun onBindViewHolder(holder: Holder, position: Int) {
        val topic = items[position]
        val p = paletteProvider()
        val d = holder.itemView.resources.displayMetrics.density

        holder.itemView.setBackgroundColor(p.bg)
        val iconColor = if (topic.iconColor != 0) {
            0xFF000000.toInt() or (topic.iconColor and 0xFFFFFF)
        } else {
            MiligramLogic.avatarColor(topic.forumTopicId.toLong())
        }
        holder.icon.background = circleDrawable(iconColor)
        holder.icon.text = when {
            topic.isGeneral -> "#"
            topic.isClosed -> "🔒"
            else -> MiligramLogic.initials(topic.name)
        }

        val baseName = topic.name.ifBlank { if (topic.isGeneral) "General" else "Topic #${topic.forumTopicId}" }
        val pinPrefix = if (topic.isPinned) "📌 " else ""
        val closedSuffix = if (topic.isClosed) " 🔒" else ""
        holder.title.text = "$pinPrefix$baseName$closedSuffix"
        holder.title.setTextColor(p.textPrimary)

        holder.preview.text = topic.lastMessagePreview.ifBlank { "No messages yet" }
        holder.preview.setTextColor(p.textSecondary)

        holder.time.text = if (topic.lastMessageTimestamp > 0L) {
            formatTimestamp(topic.lastMessageTimestamp, exactTimestampProvider())
        } else {
            ""
        }
        holder.time.setTextColor(p.textSecondary)

        if (topic.unreadCount > 0u) {
            holder.unread.visibility = View.VISIBLE
            holder.unread.text = topic.unreadCount.toString()
            holder.unread.background = roundedRect(p.badgeBg, 10f * d)
            holder.unread.setTextColor(p.badgeText)
        } else {
            holder.unread.visibility = View.GONE
        }

        holder.itemView.setOnClickListener { onClick(topic) }
    }

    class Holder(
        root: View,
        val icon: TextView,
        val title: TextView,
        val preview: TextView,
        val time: TextView,
        val unread: TextView,
    ) : RecyclerView.ViewHolder(root)
}

internal class MessageListAdapter(
    private val paletteProvider: () -> ThemePalette,
    private val exactTimestampProvider: () -> Boolean,
    private val resolvedFilePath: (Int?) -> String?,
    private val isDownloading: (Int?) -> Boolean,
    private val onRequestDownload: (Int) -> Unit,
    private val onMediaClick: (MessageItem, String?, Int?) -> Unit,
    private val onReactionClick: (MessageItem, MessageReactionItem) -> Unit,
    private val onLongPress: (MessageItem) -> Unit,
) : RecyclerView.Adapter<MessageListAdapter.Holder>() {

    private var items: List<MessageItem> = emptyList()

    fun submit(messages: List<MessageItem>) {
        items = messages
        notifyDataSetChanged()
    }

    fun hasFileId(fileId: Int): Boolean =
        items.any { it.mediaFileId == fileId || it.downloadFileId == fileId }

    override fun getItemCount(): Int = items.size

    override fun onCreateViewHolder(parent: ViewGroup, viewType: Int): Holder {
        val ctx = parent.context
        val dm = ctx.resources.displayMetrics
        val d = dm.density
        fun px(v: Int) = (v * d).toInt()
        val maxBubbleTextWidth = (dm.widthPixels * 0.78f).toInt()

        val container = LinearLayout(ctx).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = RecyclerView.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            )
        }
        val dateHeader = TextView(ctx).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f)
            gravity = Gravity.CENTER
            setPadding(px(12), px(4), px(12), px(4))
            visibility = View.GONE
        }
        container.addView(
            dateHeader,
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply {
                gravity = Gravity.CENTER_HORIZONTAL
                topMargin = px(6)
                bottomMargin = px(4)
            },
        )

        val row = LinearLayout(ctx).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(px(10), px(3), px(10), px(3))
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            )
        }

        val bubble = LinearLayout(ctx).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(px(12), px(8), px(12), px(8))
        }
        val sender = TextView(ctx).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            typeface = Typeface.DEFAULT_BOLD
            maxWidth = maxBubbleTextWidth
        }
        val replyBar = TextView(ctx).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            maxLines = 2
            ellipsize = TextUtils.TruncateAt.END
            maxWidth = maxBubbleTextWidth
            setPadding(px(8), px(4), px(8), px(4))
            visibility = View.GONE
        }
        val radiusPx = 10f * d
        val mediaImage = ImageView(ctx).apply {
            adjustViewBounds = false
            scaleType = ImageView.ScaleType.FIT_CENTER
            clipToOutline = true
            outlineProvider = object : ViewOutlineProvider() {
                override fun getOutline(view: View, outline: Outline) {
                    outline.setRoundRect(0, 0, view.width, view.height, radiusPx)
                }
            }
            visibility = View.GONE
        }
        val mediaButton = TextView(ctx).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            maxWidth = maxBubbleTextWidth
            setPadding(px(10), px(7), px(10), px(7))
            visibility = View.GONE
        }
        val body = TextView(ctx).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
            maxWidth = maxBubbleTextWidth
        }
        val reactionsRow = LinearLayout(ctx).apply {
            orientation = LinearLayout.HORIZONTAL
            visibility = View.GONE
        }
        val meta = TextView(ctx).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f)
            gravity = Gravity.END
        }

        bubble.addView(sender)
        bubble.addView(
            replyBar,
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply { bottomMargin = px(4) },
        )
        bubble.addView(
            mediaImage,
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply { bottomMargin = px(4) },
        )
        bubble.addView(
            mediaButton,
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply { bottomMargin = px(4) },
        )
        bubble.addView(body)
        bubble.addView(
            reactionsRow,
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply { topMargin = px(4) },
        )
        bubble.addView(meta)
        row.addView(
            bubble,
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            ),
        )
        container.addView(row)

        return Holder(container, dateHeader, row, bubble, sender, replyBar, mediaImage, mediaButton, body, reactionsRow, meta)
    }

    override fun onBindViewHolder(holder: Holder, position: Int) {
        val msg = items[position]
        val p = paletteProvider()
        val d = holder.itemView.resources.displayMetrics.density
        fun px(v: Int) = (v * d).toInt()

        val dateLabel = formatDateLabel(msg.timestamp)
        val prevDate = if (position > 0) formatDateLabel(items[position - 1].timestamp) else ""
        if (dateLabel.isNotBlank() && dateLabel != prevDate) {
            holder.dateHeader.visibility = View.VISIBLE
            holder.dateHeader.text = dateLabel
            holder.dateHeader.setTextColor(p.textSecondary)
            holder.dateHeader.background = roundedRect(p.surfaceAlt, 10f * d)
        } else {
            holder.dateHeader.visibility = View.GONE
        }

        holder.row.gravity = if (msg.isOutgoing) Gravity.END else Gravity.START
        holder.bubble.background = roundedRect(if (msg.isOutgoing) p.bubbleOut else p.bubbleIn, 12f * d)

        holder.sender.text = msg.senderName
        holder.sender.setTextColor(p.accent)
        holder.sender.visibility = if (msg.isOutgoing) View.GONE else View.VISIBLE

        val replyText = msg.replyPreview?.takeIf { it.isNotBlank() }
            ?: msg.replyToMessageId?.let { "Replying to #$it" }
        if (replyText != null) {
            holder.replyBar.visibility = View.VISIBLE
            holder.replyBar.text = "┃ $replyText"
            holder.replyBar.setTextColor(p.textSecondary)
            holder.replyBar.background = roundedRect(p.surface, 6f * d)
        } else {
            holder.replyBar.visibility = View.GONE
        }

        bindMedia(holder, msg, p, d)

        if (msg.text.isNotBlank()) {
            val (formatted, hasLinks) = buildFormattedBody(msg)
            holder.body.visibility = View.VISIBLE
            holder.body.text = formatted
            holder.body.setTextColor(p.textPrimary)
            holder.body.setLinkTextColor(p.accent)
            holder.body.linksClickable = hasLinks
            holder.body.movementMethod = if (hasLinks) LinkMovementMethod.getInstance() else null
        } else {
            holder.body.visibility = View.GONE
            holder.body.text = ""
            holder.body.movementMethod = null
        }

        holder.reactionsRow.removeAllViews()
        if (msg.reactions.isNotEmpty()) {
            holder.reactionsRow.visibility = View.VISIBLE
            val ctx = holder.itemView.context
            for (r in msg.reactions) {
                val chip = TextView(ctx).apply {
                    text = "${r.emoji} ${r.count}"
                    setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
                    setPadding(px(8), px(3), px(8), px(3))
                    background = roundedRect(if (r.isChosen) p.accent else p.surface, 10f * d)
                    setTextColor(if (r.isChosen) p.accentText else p.textPrimary)
                    setOnClickListener { onReactionClick(msg, r) }
                }
                holder.reactionsRow.addView(
                    chip,
                    LinearLayout.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                        ViewGroup.LayoutParams.WRAP_CONTENT,
                    ).apply { marginEnd = px(4) },
                )
            }
        } else {
            holder.reactionsRow.visibility = View.GONE
        }

        val timeText = formatTimestamp(msg.timestamp, exactTimestampProvider())
        holder.meta.text = MiligramLogic.messageMetaText(msg, timeText)
        holder.meta.setTextColor(p.textSecondary)

        val longClick = View.OnLongClickListener {
            onLongPress(msg)
            true
        }
        holder.itemView.setOnLongClickListener(longClick)
        holder.bubble.setOnLongClickListener(longClick)
        holder.body.setOnLongClickListener(longClick)
        holder.mediaImage.setOnLongClickListener(longClick)
        holder.mediaButton.setOnLongClickListener(longClick)
    }

    private fun bindMedia(holder: Holder, msg: MessageItem, p: ThemePalette, density: Float) {
        if (msg.mediaKind == MediaKind.NONE) {
            clearMediaImage(holder)
            holder.mediaButton.visibility = View.GONE
            return
        }

        val dm = holder.itemView.resources.displayMetrics
        val maxW = ((dm.widthPixels * 0.70f).toInt() - (24 * density).toInt())
            .coerceIn((160 * density).toInt(), (260 * density).toInt())
        val maxH = (260 * density).toInt()

        fun bindBoundedImage(thumbPath: String?, clickPath: String?, clickFileId: Int?) {
            val bounds = fitMediaBounds(msg.mediaWidth, msg.mediaHeight, maxW.toUInt(), maxH.toUInt())
            val wPx = bounds.width.toInt().coerceAtLeast(1)
            val hPx = bounds.height.toInt().coerceAtLeast(1)
            val lp = LinearLayout.LayoutParams(wPx, hPx).apply { bottomMargin = (4 * density).toInt() }
            holder.mediaImage.layoutParams = lp
            holder.mediaImage.background = roundedRect(p.surface, 10f * density)
            holder.mediaImage.visibility = View.VISIBLE
            if (thumbPath != null) {
                ImageCache.loadInto(holder.mediaImage, thumbPath, maxOf(wPx, hPx), circular = false)
            } else {
                holder.mediaImage.tag = null
                holder.mediaImage.setImageDrawable(null)
            }
            holder.mediaImage.setOnClickListener { onMediaClick(msg, clickPath, clickFileId) }
        }

        val sizeLabel = if (msg.mediaSizeBytes > 0L) formatFileSize(msg.mediaSizeBytes) else ""

        when (msg.mediaKind) {
            MediaKind.PHOTO, MediaKind.STICKER -> {
                val thumbPath = msg.mediaPath?.takeIf { it.isNotBlank() } ?: resolvedFilePath(msg.mediaFileId)
                if (thumbPath == null && msg.mediaFileId != null) {
                    onRequestDownload(msg.mediaFileId!!)
                }
                bindBoundedImage(thumbPath, thumbPath, msg.mediaFileId)
                holder.mediaButton.visibility = View.GONE
            }
            MediaKind.VIDEO, MediaKind.ANIMATION, MediaKind.VIDEO_NOTE -> {
                val thumbPath = msg.mediaPath?.takeIf { it.isNotBlank() } ?: resolvedFilePath(msg.mediaFileId)
                if (thumbPath == null && msg.mediaFileId != null) {
                    // Thumbnail only; never auto-download full video files.
                    onRequestDownload(msg.mediaFileId!!)
                }
                val targetFileId = msg.downloadFileId ?: msg.mediaFileId
                val targetPath = msg.downloadPath?.takeIf { it.isNotBlank() } ?: resolvedFilePath(targetFileId)
                if (thumbPath != null || msg.mediaFileId != null) {
                    bindBoundedImage(thumbPath, targetPath, targetFileId)
                } else {
                    clearMediaImage(holder)
                }
                holder.mediaButton.visibility = View.VISIBLE
                holder.mediaButton.text = MiligramLogic.mediaDisplayLabel(
                    msg = msg,
                    isDownloaded = targetPath != null,
                    isDownloading = isDownloading(targetFileId),
                    sizeLabel = sizeLabel,
                )
                holder.mediaButton.background = roundedRect(p.surface, 8f * density)
                holder.mediaButton.setTextColor(p.accent)
                holder.mediaButton.setOnClickListener { onMediaClick(msg, targetPath, targetFileId) }
            }
            MediaKind.DOCUMENT, MediaKind.AUDIO, MediaKind.VOICE -> {
                clearMediaImage(holder)
                val targetFileId = msg.downloadFileId ?: msg.mediaFileId
                val targetPath = msg.downloadPath?.takeIf { it.isNotBlank() } ?: resolvedFilePath(targetFileId)
                holder.mediaButton.visibility = View.VISIBLE
                holder.mediaButton.text = MiligramLogic.mediaDisplayLabel(
                    msg = msg,
                    isDownloaded = targetPath != null,
                    isDownloading = isDownloading(targetFileId),
                    sizeLabel = sizeLabel,
                )
                holder.mediaButton.background = roundedRect(p.surface, 8f * density)
                holder.mediaButton.setTextColor(p.accent)
                holder.mediaButton.setOnClickListener { onMediaClick(msg, targetPath, targetFileId) }
            }
            MediaKind.NONE -> {
                clearMediaImage(holder)
                holder.mediaButton.visibility = View.GONE
            }
        }
    }

    private fun clearMediaImage(holder: Holder) {
        holder.mediaImage.visibility = View.GONE
        holder.mediaImage.tag = null
        holder.mediaImage.setImageDrawable(null)
    }

    class Holder(
        root: View,
        val dateHeader: TextView,
        val row: LinearLayout,
        val bubble: LinearLayout,
        val sender: TextView,
        val replyBar: TextView,
        val mediaImage: ImageView,
        val mediaButton: TextView,
        val body: TextView,
        val reactionsRow: LinearLayout,
        val meta: TextView,
    ) : RecyclerView.ViewHolder(root)
}
