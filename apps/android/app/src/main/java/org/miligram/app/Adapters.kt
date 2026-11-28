package org.miligram.app

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import android.graphics.Outline
import android.graphics.RenderEffect
import android.graphics.Shader
import android.graphics.Typeface
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.os.Build
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.SpannedString
import android.text.TextUtils
import android.text.format.DateFormat
import android.text.format.DateUtils
import android.text.format.Formatter
import android.text.style.ClickableSpan
import android.text.style.RelativeSizeSpan
import android.text.style.StrikethroughSpan
import android.text.style.StyleSpan
import android.text.style.TypefaceSpan
import android.text.style.URLSpan
import android.text.style.UnderlineSpan
import android.util.LruCache
import android.util.TypedValue
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.view.ViewOutlineProvider
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import androidx.recyclerview.widget.DiffUtil
import androidx.recyclerview.widget.RecyclerView
import uniffi.miligram_core.ChatSummary
import uniffi.miligram_core.FormattedSpan
import uniffi.miligram_core.ForumTopicSummary
import uniffi.miligram_core.MediaKind
import uniffi.miligram_core.MessageItem
import uniffi.miligram_core.MessageReactionItem
import uniffi.miligram_core.TextSpanKind
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.util.Locale
import kotlin.math.roundToInt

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

/** Recolor a background created once in onCreateViewHolder (no per-bind drawable allocation). */
private fun View.tintBg(color: Int) = (background as GradientDrawable).setColor(color)

/** Bounded press ripple, created once per holder; [mask] null = the view's rectangle. Recolored per bind via [tintRipple]. */
private fun rippleForeground(mask: android.graphics.drawable.Drawable? = null) =
    RippleDrawable(ColorStateList.valueOf(0), null, mask ?: ColorDrawable(Color.WHITE))

// Main-thread only; one ColorStateList per palette instead of per bind.
private var ripplePalette: ThemePalette? = null
private var rippleColors: ColorStateList? = null // not initialized statically: JVM unit tests load this file

private fun View.tintRipple(p: ThemePalette) {
    val colors = rippleColors?.takeIf { p === ripplePalette }
        ?: ColorStateList.valueOf((p.textPrimary and 0xFFFFFF) or 0x24000000).also { // ~14% alpha
            ripplePalette = p
            rippleColors = it
        }
    (foreground as RippleDrawable).setColor(colors)
}

// ---- Pure helpers (unit-tested in AndroidLogicTest) ----

/** Local calendar day number for a unix timestamp (DST-aware). */
internal fun localEpochDay(unixSecs: Long, zone: ZoneId = ZoneId.systemDefault()): Long =
    Math.floorDiv(unixSecs + zone.rules.getOffset(Instant.ofEpochSecond(unixSecs)).totalSeconds, 86_400L)

internal enum class ListTimeStyle { TIME, WEEKDAY, DATE, DATE_WITH_YEAR }

/** Chat/topic list stamp: time today, weekday within a week, date this year, date+year otherwise. */
internal fun listTimeStyle(unixSecs: Long, nowSecs: Long, zone: ZoneId = ZoneId.systemDefault()): ListTimeStyle {
    val day = localEpochDay(unixSecs, zone)
    val today = localEpochDay(nowSecs, zone)
    return when {
        day >= today -> ListTimeStyle.TIME
        today - day < 7 -> ListTimeStyle.WEEKDAY
        LocalDate.ofEpochDay(day).year == LocalDate.ofEpochDay(today).year -> ListTimeStyle.DATE
        else -> ListTimeStyle.DATE_WITH_YEAR
    }
}

/** Scale (up or down, aspect kept) to fill the box, min 64px; unknown size → full width at 4:3. */
internal fun fitMediaBox(width: Int, height: Int, maxW: Int, maxH: Int): Pair<Int, Int> {
    if (width <= 0 || height <= 0) return maxW to minOf(maxH, maxW * 3 / 4)
    val scale = minOf(maxW.toFloat() / width, maxH.toFloat() / height)
    return (width * scale).roundToInt().coerceIn(64, maxW) to (height * scale).roundToInt().coerceIn(64, maxH)
}

/**
 * Asymmetric bubble radii (`GradientDrawable.cornerRadii` order: TL, TR, BR, BL):
 * [big] on outer corners, [small] on the directional bottom corner and any grouped top corner.
 */
internal fun bubbleCornerRadii(onRight: Boolean, groupedWithPrev: Boolean, big: Float, small: Float): FloatArray {
    val topSide = if (groupedWithPrev) small else big
    return if (onRight) {
        floatArrayOf(big, big, topSide, topSide, small, small, big, big)
    } else {
        floatArrayOf(topSide, topSide, big, big, big, big, small, small)
    }
}

private val bareUrlRegex = Regex("https?://[^\\s\\p{Z}<>\"']+")

/** Char ranges of bare http(s) URLs, trailing punctuation trimmed (mirrors core `append_bare_url_spans`). */
internal fun bareUrlRanges(text: String): List<IntRange> =
    bareUrlRegex.findAll(text).mapNotNull { m ->
        var end = m.range.last + 1
        while (end > m.range.first && text[end - 1] in ".,;)]") end--
        if (end > m.range.first) m.range.first until end else null
    }.toList()

// ---- Formatting (platform APIs, no FFI) ----

private fun clockText(ctx: Context, ms: Long, exact: Boolean): String {
    val skeleton = (if (DateFormat.is24HourFormat(ctx)) "Hm" else "hm") + if (exact) "s" else ""
    return DateFormat.format(DateFormat.getBestDateTimePattern(Locale.getDefault(), skeleton), ms).toString()
}

private fun listTimeText(ctx: Context, unixSecs: Long, exact: Boolean): String {
    if (unixSecs <= 0L) return ""
    val ms = unixSecs * 1000
    return when (listTimeStyle(unixSecs, System.currentTimeMillis() / 1000)) {
        ListTimeStyle.TIME -> clockText(ctx, ms, exact)
        ListTimeStyle.WEEKDAY ->
            DateUtils.formatDateTime(ctx, ms, DateUtils.FORMAT_SHOW_WEEKDAY or DateUtils.FORMAT_ABBREV_WEEKDAY)
        ListTimeStyle.DATE ->
            DateUtils.formatDateTime(ctx, ms, DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_NO_YEAR or DateUtils.FORMAT_ABBREV_MONTH)
        ListTimeStyle.DATE_WITH_YEAR ->
            DateUtils.formatDateTime(ctx, ms, DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_YEAR or DateUtils.FORMAT_NUMERIC_DATE)
    }
}

private fun dateHeaderText(ctx: Context, unixSecs: Long): String {
    val ms = unixSecs * 1000
    val nowMs = System.currentTimeMillis()
    val daysAgo = localEpochDay(nowMs / 1000) - localEpochDay(unixSecs)
    if (daysAgo in 0..1) return DateUtils.getRelativeTimeSpanString(ms, nowMs, DateUtils.DAY_IN_MILLIS).toString()
    val year = if (listTimeStyle(unixSecs, nowMs / 1000) == ListTimeStyle.DATE_WITH_YEAR) {
        DateUtils.FORMAT_SHOW_YEAR
    } else {
        DateUtils.FORMAT_NO_YEAR
    }
    return DateUtils.formatDateTime(ctx, ms, DateUtils.FORMAT_SHOW_DATE or year)
}

// ---- Rich text ----

private class SafeUrlSpan(url: String) : URLSpan(url) {
    override fun onClick(widget: View) {
        runCatching { super.onClick(widget) }
    }
}

/** TDLib entities as-is plus bare-URL autolinks, built in Kotlin (no FFI). */
private fun buildFormattedBody(text: String, entities: List<FormattedSpan>): CharSequence {
    val sb = SpannableStringBuilder(text)
    val links = ArrayList<IntRange>()
    val flags = Spanned.SPAN_EXCLUSIVE_EXCLUSIVE
    for (span in entities) {
        val start = MiligramLogic.utf8ByteOffsetToCharIndex(text, span.start.toInt()).coerceIn(0, text.length)
        val end = MiligramLogic.utf8ByteOffsetToCharIndex(text, span.end.toInt()).coerceIn(start, text.length)
        if (start >= end) continue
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
                val url = MiligramLogic.normalizeLinkUrl(span.url?.takeIf { it.isNotBlank() } ?: text.substring(start, end))
                if (url.isNotBlank()) {
                    sb.setSpan(SafeUrlSpan(url), start, end, flags)
                    links += start until end
                }
            }
        }
    }
    for (r in bareUrlRanges(text)) {
        if (links.none { it.first <= r.last && r.first <= it.last }) {
            sb.setSpan(SafeUrlSpan(text.substring(r)), r.first, r.last + 1, flags)
        }
    }
    return SpannedString(sb)
}

/**
 * Link taps without LinkMovementMethod: fires the ClickableSpan on a short tap only, so a long-press
 * (context menu) never also opens the link. Returns false so normal click/long-click handling continues.
 */
private val linkTapListener = View.OnTouchListener { v, e ->
    if (e.actionMasked == MotionEvent.ACTION_UP &&
        e.eventTime - e.downTime < ViewConfiguration.getLongPressTimeout()
    ) {
        val tv = v as TextView
        val off = tv.getOffsetForPosition(e.x, e.y)
        (tv.text as? Spanned)?.getSpans(off, off, ClickableSpan::class.java)?.firstOrNull()?.onClick(tv)
    }
    false
}

/** Minimal wrapping row for reaction chips, capped at [maxW]. */
private class FlowLayout(ctx: Context, private val maxW: Int, private val gap: Int) : ViewGroup(ctx) {
    private inline fun place(limit: Int, at: (View, Int, Int) -> Unit): Pair<Int, Int> {
        var x = 0
        var y = 0
        var rowH = 0
        var usedW = 0
        for (i in 0 until childCount) {
            val c = getChildAt(i)
            if (c.visibility == GONE) continue
            if (x > 0 && x + c.measuredWidth > limit) {
                x = 0
                y += rowH + gap
                rowH = 0
            }
            at(c, x, y)
            usedW = maxOf(usedW, x + c.measuredWidth)
            x += c.measuredWidth + gap
            rowH = maxOf(rowH, c.measuredHeight)
        }
        return usedW to y + rowH
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val spec = MeasureSpec.getSize(widthMeasureSpec)
        val limit = if (MeasureSpec.getMode(widthMeasureSpec) == MeasureSpec.UNSPECIFIED) maxW else minOf(spec, maxW)
        val childSpec = MeasureSpec.makeMeasureSpec(limit, MeasureSpec.AT_MOST)
        for (i in 0 until childCount) getChildAt(i).measure(childSpec, MeasureSpec.UNSPECIFIED)
        val (w, h) = place(limit) { _, _, _ -> }
        setMeasuredDimension(w, h)
    }

    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        place(maxOf(r - l, 1)) { c, x, y -> c.layout(x, y, x + c.measuredWidth, y + c.measuredHeight) }
    }
}

/** Data-class equality except [MessageItem.mediaMinithumbnail], which is compared by content (arrays compare by reference). */
internal fun sameMessageContent(a: MessageItem, b: MessageItem): Boolean {
    val am = a.mediaMinithumbnail
    val bm = b.mediaMinithumbnail
    return if (am === bm) a == b else am.contentEquals(bm) && a == b.copy(mediaMinithumbnail = am)
}

/**
 * Synchronous DiffUtil (not ListAdapter): callers read itemCount / scroll right after submit(), which an
 * async differ would break. Lists here are hundreds of rows, so main-thread diffing is cheap.
 */
private fun <T> RecyclerView.Adapter<*>.dispatchDiff(
    old: List<T>,
    new: List<T>,
    sameItem: (T, T) -> Boolean,
    sameContents: (Int, Int) -> Boolean = { o, n -> old[o] == new[n] },
) {
    DiffUtil.calculateDiff(object : DiffUtil.Callback() {
        override fun getOldListSize() = old.size
        override fun getNewListSize() = new.size
        override fun areItemsTheSame(o: Int, n: Int) = sameItem(old[o], new[n])
        override fun areContentsTheSame(o: Int, n: Int) = sameContents(o, n)
    }).dispatchUpdatesTo(this)
}

/** Chat avatar and forum topic icon size in list rows. */
private const val LIST_AVATAR_DP = 48

private fun unreadBadge(ctx: Context, px: (Int) -> Int) = TextView(ctx).apply {
    setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f)
    gravity = Gravity.CENTER
    minWidth = px(20)
    minHeight = px(20)
    setPadding(px(Ui.XS), 0, px(Ui.XS), 0)
    background = roundedRect(0, px(Ui.R_PILL).toFloat())
}

/** Shared row layout for chat list and forum topic list. */
internal class ListRowHolder(
    root: View,
    val avatarInitials: TextView,
    val avatarImg: ImageView?,
    val title: TextView,
    val preview: TextView,
    val time: TextView,
    val unread: TextView,
) : RecyclerView.ViewHolder(root)

private fun createListRow(parent: ViewGroup, withAvatarImage: Boolean): ListRowHolder {
    val ctx = parent.context
    val d = ctx.resources.displayMetrics.density
    fun px(v: Int) = (v * d).roundToInt()

    val row = LinearLayout(ctx).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
        setPadding(px(Ui.GUTTER), px(Ui.M), px(Ui.GUTTER), px(Ui.M))
        layoutParams = RecyclerView.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT,
            ViewGroup.LayoutParams.WRAP_CONTENT,
        )
        foreground = rippleForeground()
    }

    val avatarSize = px(LIST_AVATAR_DP)
    val avatarInitials = TextView(ctx).apply {
        gravity = Gravity.CENTER
        setTextColor(Color.WHITE)
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f)
        typeface = Typeface.DEFAULT_BOLD
        background = circleDrawable(0)
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
    }
    val avatarImg = if (withAvatarImage) {
        val avatarBox = FrameLayout(ctx)
        val img = ImageView(ctx).apply {
            scaleType = ImageView.ScaleType.CENTER_CROP
            visibility = View.GONE
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        avatarBox.addView(avatarInitials, FrameLayout.LayoutParams(avatarSize, avatarSize))
        avatarBox.addView(img, FrameLayout.LayoutParams(avatarSize, avatarSize))
        row.addView(
            avatarBox,
            LinearLayout.LayoutParams(avatarSize, avatarSize).apply { marginEnd = px(Ui.M) },
        )
        img
    } else {
        row.addView(
            avatarInitials,
            LinearLayout.LayoutParams(avatarSize, avatarSize).apply { marginEnd = px(Ui.M) },
        )
        null
    }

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
        setPadding(px(Ui.S), 0, 0, 0)
    }
    val time = TextView(ctx).apply { setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f) }
    val unread = unreadBadge(ctx, ::px)
    rightCol.addView(time)
    rightCol.addView(unread)
    row.addView(rightCol)

    return ListRowHolder(row, avatarInitials, avatarImg, title, preview, time, unread)
}

internal class ChatListAdapter(
    private val paletteProvider: () -> ThemePalette,
    private val exactTimestampProvider: () -> Boolean,
    private val resolvedFilePath: (Int?) -> String?,
    private val onRequestDownload: (Int) -> Unit,
    private val onClick: (ChatSummary) -> Unit,
    private val onLongClick: (ChatSummary) -> Unit,
) : RecyclerView.Adapter<ListRowHolder>() {

    private var items: List<ChatSummary> = emptyList()

    fun submit(chats: List<ChatSummary>) {
        val old = items
        items = chats
        dispatchDiff(old, chats, { a, b -> a.id == b.id })
    }

    fun notifyFileUpdated(fileId: Int) {
        items.forEachIndexed { i, chat ->
            if (chat.avatarFileId == fileId) notifyItemChanged(i)
        }
    }

    fun hasChatId(chatId: Long): Boolean = items.any { it.id == chatId }

    override fun getItemCount(): Int = items.size

    override fun onCreateViewHolder(parent: ViewGroup, viewType: Int): ListRowHolder =
        createListRow(parent, withAvatarImage = true)

    override fun onBindViewHolder(holder: ListRowHolder, position: Int) {
        val chat = items[position]
        val p = paletteProvider()
        val ctx = holder.itemView.context
        val avatarPx = (LIST_AVATAR_DP * ctx.resources.displayMetrics.density).roundToInt()

        holder.itemView.tintRipple(p)
        holder.avatarInitials.text = MiligramLogic.initials(chat.title)
        holder.avatarInitials.tintBg(MiligramLogic.avatarColor(chat.id))

        val avatarPath = chat.avatarPath?.takeIf { it.isNotBlank() } ?: resolvedFilePath(chat.avatarFileId)
        if (avatarPath == null && chat.avatarFileId != null) {
            onRequestDownload(chat.avatarFileId!!)
        }
        val avatarImg = holder.avatarImg!!
        ImageCache.loadInto(avatarImg, avatarPath, avatarPx, circular = true) { ok ->
            avatarImg.visibility = if (ok) View.VISIBLE else View.GONE
            holder.avatarInitials.visibility = if (ok) View.INVISIBLE else View.VISIBLE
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

        holder.time.text = listTimeText(ctx, chat.lastMessageTimestamp, exactTimestampProvider())
        holder.time.setTextColor(p.textSecondary)

        if (chat.unreadCount > 0u) {
            holder.unread.visibility = View.VISIBLE
            holder.unread.text = chat.unreadCount.toString()
            holder.unread.tintBg(if (chat.isMuted) p.surfaceAlt else p.badgeBg)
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
}

internal class ForumTopicListAdapter(
    private val paletteProvider: () -> ThemePalette,
    private val exactTimestampProvider: () -> Boolean,
    private val onClick: (ForumTopicSummary) -> Unit,
) : RecyclerView.Adapter<ListRowHolder>() {

    private var items: List<ForumTopicSummary> = emptyList()

    fun submit(topics: List<ForumTopicSummary>) {
        val old = items
        items = topics
        dispatchDiff(old, topics, { a, b -> a.forumTopicId == b.forumTopicId })
    }

    override fun getItemCount(): Int = items.size

    override fun onCreateViewHolder(parent: ViewGroup, viewType: Int): ListRowHolder =
        createListRow(parent, withAvatarImage = false)

    override fun onBindViewHolder(holder: ListRowHolder, position: Int) {
        val topic = items[position]
        val p = paletteProvider()

        holder.itemView.tintRipple(p)
        val iconColor = if (topic.iconColor != 0) {
            0xFF000000.toInt() or (topic.iconColor and 0xFFFFFF)
        } else {
            MiligramLogic.avatarColor(topic.forumTopicId.toLong())
        }
        holder.avatarInitials.tintBg(iconColor)
        holder.avatarInitials.text = when {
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

        holder.time.text = listTimeText(holder.itemView.context, topic.lastMessageTimestamp, exactTimestampProvider())
        holder.time.setTextColor(p.textSecondary)

        if (topic.unreadCount > 0u) {
            holder.unread.visibility = View.VISIBLE
            holder.unread.text = topic.unreadCount.toString()
            holder.unread.tintBg(p.badgeBg)
            holder.unread.setTextColor(p.badgeText)
        } else {
            holder.unread.visibility = View.GONE
        }

        holder.itemView.setOnClickListener { onClick(topic) }
    }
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

    var items: List<MessageItem> = emptyList()
        private set

    /** In-app audio state label for a file id ("⏸ 0:12 / 0:42"), null when that file isn't loaded in the player. */
    var voiceLabel: (Int) -> String? = { null }

    /** False for private/secret chats: incoming bubbles then never show the sender name. */
    var showSenderNames: Boolean = true
        set(value) {
            if (field != value) {
                field = value
                notifyDataSetChanged()
            }
        }

    private val bodyCache = LruCache<Pair<String, List<FormattedSpan>>, CharSequence>(256)

    // ~40px TDLib inline previews (~6KB each decoded), keyed by (chatId, messageId).
    private val miniCache = LruCache<Pair<Long, Long>, Bitmap>(128)

    private var cachedRadiiDensity = -1f
    private var cachedRadii: Array<FloatArray>? = null

    private fun bubbleRadii(onRight: Boolean, groupedWithPrev: Boolean, density: Float): FloatArray {
        val table = cachedRadii?.takeIf { cachedRadiiDensity == density } ?: arrayOf(
            bubbleCornerRadii(false, false, Ui.R_LG * density, Ui.R_XS * density),
            bubbleCornerRadii(false, true, Ui.R_LG * density, Ui.R_XS * density),
            bubbleCornerRadii(true, false, Ui.R_LG * density, Ui.R_XS * density),
            bubbleCornerRadii(true, true, Ui.R_LG * density, Ui.R_XS * density),
        ).also {
            cachedRadiiDensity = density
            cachedRadii = it
        }
        return table[(if (onRight) 2 else 0) + (if (groupedWithPrev) 1 else 0)]
    }

    fun clearCaches() {
        bodyCache.evictAll()
        miniCache.evictAll()
    }

    private fun minithumbnail(msg: MessageItem): Bitmap? {
        val bytes = msg.mediaMinithumbnail ?: return null
        val key = msg.chatId to msg.id
        return miniCache.get(key)
            ?: BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.also { miniCache.put(key, it) }
    }

    fun submit(messages: List<MessageItem>) {
        val old = items
        items = messages
        dispatchDiff(
            old,
            messages,
            { a, b -> a.id == b.id || (a.localId != null && a.localId == b.localId) },
            // Date header / grouped sender depend on the previous row, so a changed neighbour forces a rebind.
            { o, n -> sameMessageContent(old[o], messages[n]) && groupKey(old, o) == groupKey(messages, n) },
        )
    }

    fun notifyFileUpdated(fileId: Int) {
        items.forEachIndexed { i, msg ->
            if (msg.mediaFileId == fileId || msg.downloadFileId == fileId) notifyItemChanged(i)
        }
    }

    override fun getItemCount(): Int = items.size

    private fun groupKey(list: List<MessageItem>, i: Int): Any? =
        list.getOrNull(i - 1)?.let { Triple(it.senderName, it.isOutgoing, localEpochDay(it.timestamp)) }

    override fun onCreateViewHolder(parent: ViewGroup, viewType: Int): Holder {
        val ctx = parent.context
        val dm = ctx.resources.displayMetrics
        val d = dm.density
        fun px(v: Int) = (v * d).roundToInt()
        val maxBubbleTextWidth = (dm.widthPixels * 0.78f).roundToInt()
        fun wrap() = LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT)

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
            setPadding(px(Ui.M), px(Ui.XS), px(Ui.M), px(Ui.XS))
            visibility = View.GONE
            background = roundedRect(0, Ui.R_PILL * d)
        }
        container.addView(
            dateHeader,
            wrap().apply {
                gravity = Gravity.CENTER_HORIZONTAL
                topMargin = px(Ui.S)
                bottomMargin = px(Ui.S)
            },
        )

        val row = LinearLayout(ctx).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(px(Ui.GUTTER), 0, px(Ui.GUTTER), 0)
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            )
        }

        val bubbleBg = roundedRect(0, Ui.R_LG * d)
        val bubbleMask = roundedRect(Color.WHITE, Ui.R_LG * d)
        val bubble = LinearLayout(ctx).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(px(Ui.M), px(Ui.S), px(Ui.M), px(Ui.S))
            background = bubbleBg
            foreground = rippleForeground(bubbleMask)
            // Children (body/media) consume their own touches; mirror their pressed state so the bubble ripples.
            setAddStatesFromChildren(true)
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
            setPadding(px(Ui.S), px(Ui.XS), px(Ui.S), px(Ui.XS))
            visibility = View.GONE
            background = roundedRect(0, Ui.R_XS * d)
        }
        val radiusPx = Ui.R_SM * d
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
            background = roundedRect(0, radiusPx)
        }
        val mediaButton = TextView(ctx).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
            maxWidth = maxBubbleTextWidth
            setPadding(px(Ui.M), px(Ui.S), px(Ui.M), px(Ui.S))
            visibility = View.GONE
            background = roundedRect(0, Ui.R_SM * d)
        }
        val body = TextView(ctx).apply {
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
            maxWidth = maxBubbleTextWidth
            setOnTouchListener(linkTapListener)
        }
        val reactionsRow = FlowLayout(ctx, maxBubbleTextWidth, px(Ui.XS)).apply { visibility = View.GONE }
        val meta = TextView(ctx).apply { setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f) }

        // Every child must be WRAP_CONTENT: a MATCH_PARENT child inside this wrap_content bubble gets
        // squeezed to the widest wrap_content sibling (e.g. the time stamp).
        bubble.addView(sender, wrap().apply { bottomMargin = px(Ui.XS) })
        bubble.addView(replyBar, wrap().apply { bottomMargin = px(Ui.XS) })
        bubble.addView(mediaImage, wrap().apply { bottomMargin = px(Ui.XS) })
        bubble.addView(mediaButton, wrap().apply { bottomMargin = px(Ui.XS) })
        bubble.addView(body, wrap())
        bubble.addView(reactionsRow, wrap().apply { topMargin = px(Ui.XS) })
        bubble.addView(meta, wrap().apply { gravity = Gravity.END })
        row.addView(bubble, wrap())
        container.addView(row)

        return Holder(
            container,
            dateHeader,
            row,
            bubble,
            bubbleBg,
            bubbleMask,
            sender,
            replyBar,
            mediaImage,
            mediaButton,
            body,
            reactionsRow,
            meta,
        )
    }

    override fun onBindViewHolder(holder: Holder, position: Int) {
        val msg = items[position]
        val p = paletteProvider()
        val ctx = holder.itemView.context
        val d = ctx.resources.displayMetrics.density
        fun px(v: Int) = (v * d).roundToInt()

        val prev = items.getOrNull(position - 1)
        val newDay = msg.timestamp > 0L &&
            (prev == null || localEpochDay(prev.timestamp) != localEpochDay(msg.timestamp))
        if (newDay) {
            holder.dateHeader.visibility = View.VISIBLE
            holder.dateHeader.text = dateHeaderText(ctx, msg.timestamp)
            holder.dateHeader.setTextColor(p.textSecondary)
            holder.dateHeader.tintBg(p.surfaceAlt)
        } else {
            holder.dateHeader.visibility = View.GONE
        }

        val sameSenderAsPrev = prev != null && !newDay && !prev.isOutgoing && prev.senderName == msg.senderName
        // Tight gap inside a same-sender run, wider on sender change; the date header brings its own margin.
        val grouped = prev != null && !newDay && prev.isOutgoing == msg.isOutgoing && prev.senderName == msg.senderName
        val onRight = msg.isOutgoing xor (holder.row.layoutDirection == View.LAYOUT_DIRECTION_RTL)
        val radii = bubbleRadii(onRight, grouped, d)

        holder.row.gravity = if (msg.isOutgoing) Gravity.END else Gravity.START
        holder.bubbleBg.cornerRadii = radii
        holder.bubbleMask.cornerRadii = radii
        holder.bubbleBg.setColor(if (msg.isOutgoing) p.bubbleOut else p.bubbleIn)
        holder.bubble.tintRipple(p)
        val rowTop = when {
            newDay -> 0
            grouped -> px(Ui.XS) / 2
            else -> px(Ui.S)
        }
        holder.row.setPadding(holder.row.paddingLeft, rowTop, holder.row.paddingRight, 0)
        holder.sender.text = msg.senderName
        holder.sender.setTextColor(p.accent)
        holder.sender.visibility =
            if (msg.isOutgoing || !showSenderNames || sameSenderAsPrev) View.GONE else View.VISIBLE

        val replyText = msg.replyPreview?.takeIf { it.isNotBlank() }
            ?: msg.replyToMessageId?.let { "Reply" }
        if (replyText != null) {
            holder.replyBar.visibility = View.VISIBLE
            holder.replyBar.text = "┃ $replyText"
            holder.replyBar.setTextColor(p.textSecondary)
            holder.replyBar.tintBg(p.surface)
        } else {
            holder.replyBar.visibility = View.GONE
        }

        bindMedia(holder, msg, p, d)

        if (msg.text.isNotBlank()) {
            val key = msg.text to msg.entities
            val formatted = bodyCache.get(key) ?: buildFormattedBody(msg.text, msg.entities).also { bodyCache.put(key, it) }
            holder.body.visibility = View.VISIBLE
            holder.body.text = formatted
            holder.body.setTextColor(p.textPrimary)
            holder.body.setLinkTextColor(p.accent)
        } else {
            holder.body.visibility = View.GONE
            holder.body.text = ""
        }

        bindReactions(holder, msg, p, ::px)

        val timeText = if (msg.timestamp > 0L) clockText(ctx, msg.timestamp * 1000, exactTimestampProvider()) else ""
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

    private fun bindReactions(holder: Holder, msg: MessageItem, p: ThemePalette, px: (Int) -> Int) {
        val row = holder.reactionsRow
        val n = msg.reactions.size
        row.visibility = if (n > 0) View.VISIBLE else View.GONE
        // Reuse chip views; only add/remove when the count changes.
        while (row.childCount > n) row.removeViewAt(row.childCount - 1)
        while (row.childCount < n) {
            val pillRadius = px(Ui.R_PILL).toFloat()
            row.addView(
                TextView(row.context).apply {
                    setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
                    setPadding(px(8), px(6), px(8), px(6))
                    background = roundedRect(0, pillRadius)
                    foreground = rippleForeground(roundedRect(Color.WHITE, pillRadius))
                },
            )
        }
        msg.reactions.forEachIndexed { i, r ->
            val chip = row.getChildAt(i) as TextView
            val label = "${r.emoji} ${r.count}"
            chip.text = label
            chip.contentDescription = if (r.isChosen) "$label, selected" else label
            chip.tintBg(if (r.isChosen) p.accent else p.surface)
            chip.tintRipple(p)
            chip.setTextColor(if (r.isChosen) p.accentText else p.textPrimary)
            chip.setOnClickListener { onReactionClick(msg, r) }
        }
    }

    private fun bindMedia(holder: Holder, msg: MessageItem, p: ThemePalette, density: Float) {
        if (msg.mediaKind == MediaKind.NONE) {
            clearMediaImage(holder)
            holder.mediaButton.visibility = View.GONE
            return
        }

        val dm = holder.itemView.resources.displayMetrics
        // Same max as the body text (TextView maxWidth = 78%), so media and caption line up. Stickers stay small.
        val maxW = if (msg.mediaKind == MediaKind.STICKER) {
            (160 * density).toInt()
        } else {
            (dm.widthPixels * 0.78f).toInt()
        }
        // With a caption, media spans the full bubble width (tall images center-cropped to maxH) so there's
        // no empty strip beside a height-capped portrait image; without a caption the bubble hugs the image.
        val fillWidth = msg.mediaKind != MediaKind.STICKER && msg.text.isNotBlank()
        val maxH = if (msg.mediaKind == MediaKind.STICKER) maxW else minOf(maxW * 13 / 10, (dm.heightPixels * 0.6f).toInt())

        fun bindBoundedImage(thumbPath: String?, clickPath: String?, clickFileId: Int?) {
            val (bw, bh) = fitMediaBox(msg.mediaWidth.toInt(), msg.mediaHeight.toInt(), maxW, maxH)
            val wPx = (if (fillWidth) maxW else bw).coerceAtLeast(1)
            val hPx = (if (fillWidth && msg.mediaWidth > 0u && msg.mediaHeight > 0u) {
                (maxW.toLong() * msg.mediaHeight.toLong() / msg.mediaWidth.toLong()).toInt().coerceIn(64, maxH)
            } else {
                bh
            }).coerceAtLeast(1)
            holder.mediaImage.scaleType = if (fillWidth) ImageView.ScaleType.CENTER_CROP else ImageView.ScaleType.FIT_CENTER
            val lp = holder.mediaImage.layoutParams as LinearLayout.LayoutParams
            if (lp.width != wPx || lp.height != hPx) {
                lp.width = wPx
                lp.height = hPx
                holder.mediaImage.layoutParams = lp
            }
            holder.mediaImage.tintBg(p.surface)
            holder.mediaImage.contentDescription = when (msg.mediaKind) {
                MediaKind.STICKER -> "Sticker"
                MediaKind.ANIMATION -> "GIF"
                MediaKind.VIDEO, MediaKind.VIDEO_NOTE -> "Video"
                else -> "Photo"
            }
            holder.mediaImage.visibility = View.VISIBLE
            // Blurred inline preview until the real thumbnail is decoded (or downloaded).
            val mini = minithumbnail(msg)
            ImageCache.loadInto(holder.mediaImage, thumbPath, maxOf(wPx, hPx), placeholder = mini) { ok ->
                setBlur(holder.mediaImage, !ok && mini != null, density)
            }
            holder.mediaImage.setOnClickListener { onMediaClick(msg, clickPath, clickFileId) }
        }

        fun bindButton(targetPath: String?, targetFileId: Int?) {
            val sizeLabel = if (msg.mediaSizeBytes > 0L) {
                Formatter.formatShortFileSize(holder.itemView.context, msg.mediaSizeBytes)
            } else {
                ""
            }
            holder.mediaButton.visibility = View.VISIBLE
            val downloading = isDownloading(targetFileId)
            holder.mediaButton.text = targetFileId?.let(voiceLabel)
                ?: if (msg.mediaKind == MediaKind.VOICE && !downloading) {
                    "▶ " + holder.itemView.context.getString(R.string.voice_message)
                } else {
                    MiligramLogic.mediaDisplayLabel(
                        msg = msg,
                        isDownloaded = targetPath != null,
                        isDownloading = downloading,
                        sizeLabel = sizeLabel,
                    )
                }
            holder.mediaButton.tintBg(p.surface)
            holder.mediaButton.setTextColor(p.accent)
            holder.mediaButton.setOnClickListener { onMediaClick(msg, targetPath, targetFileId) }
        }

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
                if (thumbPath != null || msg.mediaFileId != null || msg.mediaMinithumbnail != null) {
                    bindBoundedImage(thumbPath, targetPath, targetFileId)
                } else {
                    clearMediaImage(holder)
                }
                bindButton(targetPath, targetFileId)
            }
            MediaKind.DOCUMENT, MediaKind.AUDIO, MediaKind.VOICE -> {
                clearMediaImage(holder)
                val targetFileId = msg.downloadFileId ?: msg.mediaFileId
                val targetPath = msg.downloadPath?.takeIf { it.isNotBlank() } ?: resolvedFilePath(targetFileId)
                bindButton(targetPath, targetFileId)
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
        setBlur(holder.mediaImage, false, 0f)
    }

    /** API 31+ blur for the minithumbnail placeholder; older devices show it upscaled (bilinear) unblurred. */
    private fun setBlur(view: View, on: Boolean, density: Float) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return
        view.setRenderEffect(if (on) RenderEffect.createBlurEffect(12 * density, 12 * density, Shader.TileMode.CLAMP) else null)
    }

    class Holder(
        root: View,
        val dateHeader: TextView,
        val row: LinearLayout,
        val bubble: LinearLayout,
        val bubbleBg: GradientDrawable,
        val bubbleMask: GradientDrawable,
        val sender: TextView,
        val replyBar: TextView,
        val mediaImage: ImageView,
        val mediaButton: TextView,
        val body: TextView,
        val reactionsRow: ViewGroup,
        val meta: TextView,
    ) : RecyclerView.ViewHolder(root)
}
