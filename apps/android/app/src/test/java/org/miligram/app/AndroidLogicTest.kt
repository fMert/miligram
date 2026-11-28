package org.miligram.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.miligram_core.ChatDetails
import uniffi.miligram_core.ChatKind
import uniffi.miligram_core.ChatSortMode
import uniffi.miligram_core.ChatSummary
import uniffi.miligram_core.MediaKind
import uniffi.miligram_core.MessageDeliveryState
import uniffi.miligram_core.MessageItem

class AndroidLogicTest {

    @Test
    fun sortModeCyclesInOrder() {
        var mode = ChatSortMode.DEFAULT
        mode = MiligramLogic.nextSortMode(mode)
        assertEquals(ChatSortMode.UNREAD_FIRST, mode)
        mode = MiligramLogic.nextSortMode(mode)
        assertEquals(ChatSortMode.ALPHABETICAL, mode)
        mode = MiligramLogic.nextSortMode(mode)
        assertEquals(ChatSortMode.PINNED_THEN_UNREAD, mode)
        mode = MiligramLogic.nextSortMode(mode)
        assertEquals(ChatSortMode.DEFAULT, mode)
    }

    @Test
    fun credentialsFallbackToOptionalBuildConfigWithoutHardcoding() {
        val fromBuild = MiligramLogic.resolveInitialCredentials(
            savedApiId = 0,
            savedApiHash = "",
            savedUseTestDc = null,
            buildApiId = 0,
            buildApiHash = "",
            buildUseTestDc = true,
        )
        assertEquals(0, fromBuild.apiId)
        assertEquals("", fromBuild.apiHash)
        assertTrue(fromBuild.useTestDc)

        val buildOverridesSaved = MiligramLogic.resolveInitialCredentials(
            savedApiId = 12345,
            savedApiHash = "0123456789abcdef0123456789abcdef",
            savedUseTestDc = true,
            buildApiId = 99999,
            buildApiHash = "ffffffffffffffffffffffffffffffff",
            buildUseTestDc = false,
        )
        assertEquals(99999, buildOverridesSaved.apiId)
        assertEquals("ffffffffffffffffffffffffffffffff", buildOverridesSaved.apiHash)
        assertFalse(buildOverridesSaved.useTestDc)

        val savedWithoutBuild = MiligramLogic.resolveInitialCredentials(
            savedApiId = 12345,
            savedApiHash = "0123456789abcdef0123456789abcdef",
            savedUseTestDc = false,
            buildApiId = 0,
            buildApiHash = "",
            buildUseTestDc = true,
        )
        assertEquals(12345, savedWithoutBuild.apiId)
        assertFalse(savedWithoutBuild.useTestDc)
    }

    @Test
    fun initialsAndTypingThrottleBehaveCorrectly() {
        assertEquals("JD", MiligramLogic.initials("John Doe"))
        assertEquals("A", MiligramLogic.initials("alice"))
        assertEquals("?", MiligramLogic.initials("   "))

        assertFalse(MiligramLogic.shouldSendTyping(lastSentMs = 10_000L, nowMs = 12_000L))
        assertTrue(MiligramLogic.shouldSendTyping(lastSentMs = 10_000L, nowMs = 14_000L))
        assertTrue(MiligramLogic.isImageMime("image/jpeg"))
        assertFalse(MiligramLogic.isImageMime("application/pdf"))
    }

    @Test
    fun chatPreviewAndMessageMetaPrioritizeLiveState() {
        val base = ChatSummary(
            id = 42L,
            title = "Miligram Devs",
            kind = ChatKind.Supergroup(100L),
            isForum = false,
            lastMessagePreview = "Hello",
            lastMessageTimestamp = 1_700_000_000L,
            unreadCount = 2u,
            isPinned = false,
            isMuted = true,
            isArchived = false,
            folderIds = emptyList(),
            order = 1uL,
            lastReadOutboxMessageId = 10L,
            avatarFileId = null,
            avatarPath = null,
            typingStatus = null,
            statusSubtitle = "12 members",
            draftText = null,
        )
        assertEquals("Hello", MiligramLogic.chatPreviewText(base))
        assertEquals("Draft: WIP", MiligramLogic.chatPreviewText(base.copy(draftText = "WIP")))
        assertEquals("typing...", MiligramLogic.chatPreviewText(base.copy(draftText = "WIP", typingStatus = "typing...")))
        assertEquals("12 members", MiligramLogic.chatSubtitle(base))

        val msg = MessageItem(
            id = 10L,
            localId = null,
            chatId = 42L,
            topicId = null,
            senderName = "Me",
            isOutgoing = true,
            text = "hi",
            entities = emptyList(),
            timestamp = 1_700_000_000L,
            deliveryState = MessageDeliveryState.Sent,
            isRead = true,
            isEdited = true,
            replyToMessageId = null,
            replyPreview = null,
            mediaKind = MediaKind.NONE,
            mediaFileId = null,
            mediaPath = null,
            mediaWidth = 0u,
            mediaHeight = 0u,
            mediaFileName = null,
            mediaSizeBytes = 0L,
            downloadFileId = null,
            downloadPath = null,
            reactions = emptyList(),
        )
        assertEquals("12:00 (edited) ✓✓", MiligramLogic.messageMetaText(msg, "12:00"))
        assertEquals("12:00 ✓", MiligramLogic.messageMetaText(msg.copy(isRead = false, isEdited = false), "12:00"))
        assertEquals("12:00 (edited)", MiligramLogic.messageMetaText(msg.copy(isOutgoing = false), "12:00"))

        // DiffUtil: minithumbnail arrays compare by content, other fields still matter.
        val photo = msg.copy(mediaMinithumbnail = byteArrayOf(1, 2, 3))
        assertTrue(sameMessageContent(photo, photo.copy(mediaMinithumbnail = byteArrayOf(1, 2, 3))))
        assertFalse(sameMessageContent(photo, photo.copy(mediaMinithumbnail = byteArrayOf(1, 2, 4))))
        assertFalse(sameMessageContent(photo, photo.copy(mediaMinithumbnail = null)))
        assertFalse(sameMessageContent(photo, photo.copy(mediaMinithumbnail = byteArrayOf(1, 2, 3), isRead = false)))
        assertTrue(sameMessageContent(msg, msg.copy()))

        // Pending local sends (id <= 0) never become the history cursor; empty/local-only -> no cursor.
        assertEquals(7L, MiligramLogic.oldestServerMessageId(listOf(msg.copy(id = -3L), msg.copy(id = 7L), msg)))
        assertEquals(null, MiligramLogic.oldestServerMessageId(listOf(msg.copy(id = -1L))))

        val videoMsg = msg.copy(mediaKind = MediaKind.VIDEO, mediaSizeBytes = 10_485_760L)
        assertEquals("▶ Download 10.0 MB", MiligramLogic.mediaDisplayLabel(videoMsg, false, false, "10.0 MB"))
        assertEquals("▶ Play 10.0 MB", MiligramLogic.mediaDisplayLabel(videoMsg, true, false, "10.0 MB"))
        val docMsg = msg.copy(mediaKind = MediaKind.DOCUMENT, mediaFileName = "spec.pdf")
        assertEquals("📄 spec.pdf · 2.4 MB · Download", MiligramLogic.mediaDisplayLabel(docMsg, false, false, "2.4 MB"))
        assertEquals("📄 spec.pdf · 2.4 MB · Open", MiligramLogic.mediaDisplayLabel(docMsg, true, false, "2.4 MB"))
    }

    @Test
    fun utf8ByteOffsetToCharIndexHandlesTurkishAndEmoji() {
        val text = "ğışöçü 🔥 ok"
        // 'ğ','ı','ş','ö','ç','ü' are each 2 UTF-8 bytes (12 bytes total, 6 UTF-16 chars).
        // ' ' is 1 byte (offset 12..13, char 6).
        // '🔥' is 4 UTF-8 bytes (offset 13..17, 2 UTF-16 chars: indices 7..9).
        // ' ' is 1 byte (offset 17..18, char 9).
        // "ok" starts at byte 18, char 10.
        assertEquals(0, MiligramLogic.utf8ByteOffsetToCharIndex(text, 0))
        assertEquals(0, MiligramLogic.utf8ByteOffsetToCharIndex(text, 1)) // mid-char safe clamp
        assertEquals(1, MiligramLogic.utf8ByteOffsetToCharIndex(text, 2))
        assertEquals(6, MiligramLogic.utf8ByteOffsetToCharIndex(text, 12))
        assertEquals(7, MiligramLogic.utf8ByteOffsetToCharIndex(text, 13))
        assertEquals(7, MiligramLogic.utf8ByteOffsetToCharIndex(text, 15)) // mid-emoji safe clamp
        assertEquals(9, MiligramLogic.utf8ByteOffsetToCharIndex(text, 17))
        assertEquals(10, MiligramLogic.utf8ByteOffsetToCharIndex(text, 18))
        assertEquals(text.length, MiligramLogic.utf8ByteOffsetToCharIndex(text, 20))
        assertEquals(text.length, MiligramLogic.utf8ByteOffsetToCharIndex(text, 999))
        assertEquals("ok", text.substring(MiligramLogic.utf8ByteOffsetToCharIndex(text, 18)))
        assertEquals("🔥", text.substring(
            MiligramLogic.utf8ByteOffsetToCharIndex(text, 13),
            MiligramLogic.utf8ByteOffsetToCharIndex(text, 17),
        ))
        assertEquals(0, MiligramLogic.utf8ByteOffsetToCharIndex("", 5))
        assertEquals(0, MiligramLogic.utf8ByteOffsetToCharIndex(text, -3))
    }

    @Test
    fun formatMediaCountsSkipsZeroEntries() {
        val details = ChatDetails(
            chatId = 1L,
            title = "Group",
            subtitle = "5 members",
            description = "",
            bio = "",
            birthday = null,
            username = "",
            phoneNumber = "",
            inviteLink = "",
            memberCount = 5u,
            photoCount = 44u,
            videoCount = 0u,
            fileCount = 6u,
            audioCount = 0u,
            linkCount = 3u,
            pollCount = 0u,
            members = emptyList(),
        )
        assertEquals("44 photos · 6 files · 3 links", MiligramLogic.formatMediaCounts(details))
        assertEquals("", MiligramLogic.formatMediaCounts(details.copy(photoCount = 0u, fileCount = 0u, linkCount = 0u)))
    }

    @Test
    fun adapterHelpersFitMediaTimestampsAndBareUrls() {
        assertEquals(500 to 375, fitMediaBox(0, 0, 500, 500))
        assertEquals(260 to 130, fitMediaBox(1000, 500, 260, 260))
        assertEquals(260 to 130, fitMediaBox(200, 100, 260, 260)) // small thumbnails upscale to fill
        assertEquals(150 to 300, fitMediaBox(500, 1000, 260, 300)) // tall photos are height-capped
        assertEquals(260 to 64, fitMediaBox(5000, 100, 260, 260))

        val utc = java.time.ZoneId.of("UTC")
        val now = java.time.ZonedDateTime.of(2026, 11, 28, 12, 0, 0, 0, utc).toEpochSecond()
        val h = 3600L
        assertEquals(ListTimeStyle.TIME, listTimeStyle(now - h, now, utc))
        assertEquals(ListTimeStyle.WEEKDAY, listTimeStyle(now - 13 * h, now, utc))
        assertEquals(ListTimeStyle.WEEKDAY, listTimeStyle(now - 6 * 24 * h, now, utc))
        assertEquals(ListTimeStyle.DATE, listTimeStyle(now - 30 * 24 * h, now, utc))
        assertEquals(ListTimeStyle.DATE_WITH_YEAR, listTimeStyle(now - 400 * 24 * h, now, utc))
        // Same instant, different zone: 23:30 UTC is already tomorrow in Istanbul.
        val late = now + 11 * h + 1800
        assertEquals(localEpochDay(now, utc), localEpochDay(late, utc))
        assertEquals(localEpochDay(now, utc) + 1, localEpochDay(late, java.time.ZoneId.of("Europe/Istanbul")))

        val text = "see https://a.b/c. and (http://x.y/z) ok"
        assertEquals(listOf("https://a.b/c", "http://x.y/z"), bareUrlRanges(text).map { text.substring(it) })
        assertTrue(bareUrlRanges("no links here").isEmpty())
    }
}
