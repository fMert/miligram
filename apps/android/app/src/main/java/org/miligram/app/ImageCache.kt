package org.miligram.app

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.PorterDuff
import android.graphics.PorterDuffXfermode
import android.graphics.Rect
import android.util.LruCache
import android.widget.ImageView
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import java.io.File
import kotlin.math.min

/**
 * Lightweight off-main-thread bitmap decoder + LruCache so RecyclerView stays locked at 60Hz.
 */
object ImageCache {
    private val maxKb = (Runtime.getRuntime().maxMemory() / 1024L / 6L)
        .toInt()
        .coerceIn(4 * 1024, 24 * 1024)

    private val decodeDispatcher = Dispatchers.IO.limitedParallelism(4)

    // Main-thread only (loadInto is always called from the UI thread).
    private val inFlight = HashMap<String, Deferred<Bitmap?>>()

    private val cache = object : LruCache<String, Bitmap>(maxKb) {
        override fun sizeOf(key: String, value: Bitmap): Int = (value.allocationByteCount / 1024).coerceAtLeast(1)
    }

    fun loadInto(
        view: ImageView,
        path: String?,
        maxSizePx: Int,
        circular: Boolean = false,
        placeholder: Bitmap? = null,
        onResult: ((Boolean) -> Unit)? = null,
    ) {
        if (path.isNullOrBlank()) {
            view.tag = null
            view.setPlaceholder(placeholder)
            onResult?.invoke(false)
            return
        }
        val targetPx = maxSizePx.coerceAtLeast(32)
        val key = "$path|${if (circular) "c" else "r"}|$targetPx"
        view.tag = key

        cache.get(key)?.let { hit ->
            view.setImageBitmap(hit)
            onResult?.invoke(true)
            return
        }

        // Replace any recycled holder bitmap (with the placeholder, if any) before background decode finishes.
        view.setPlaceholder(placeholder)
        onResult?.invoke(false)

        // ponytail: queued decodes for views scrolled away still run (no cancel); add per-view Job cancel if flings stall.
        val pending = inFlight.getOrPut(key) {
            MiligramSession.scope.async(decodeDispatcher) {
                decodeBitmap(path, targetPx, circular)?.also { cache.put(key, it) }
            }
        }
        MiligramSession.scope.launch(Dispatchers.Main) {
            val decoded = pending.await()
            inFlight.remove(key, pending)
            if (view.tag == key) {
                if (decoded != null) view.setImageBitmap(decoded)
                onResult?.invoke(decoded != null)
            }
        }
    }

    private fun ImageView.setPlaceholder(bm: Bitmap?) = if (bm != null) setImageBitmap(bm) else setImageDrawable(null)

    fun clear() {
        cache.evictAll()
    }

    fun evictPath(path: String) {
        val prefix = "$path|"
        cache.snapshot().keys.forEach { k ->
            if (k.startsWith(prefix)) cache.remove(k)
        }
    }

    private fun decodeBitmap(path: String, maxSizePx: Int, circular: Boolean): Bitmap? {
        val file = File(path)
        if (!file.isFile || file.length() <= 0L) return null
        return runCatching {
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeFile(path, bounds)
            if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null

            var sample = 1
            val halfW = bounds.outWidth / 2
            val halfH = bounds.outHeight / 2
            while (halfW / sample >= maxSizePx && halfH / sample >= maxSizePx) {
                sample *= 2
            }

            // Alpha only matters for circular avatars and stickers/PNGs; everything else halves memory as RGB_565.
            val needsAlpha = circular || path.endsWith(".webp", true) || path.endsWith(".png", true)
            val opts = BitmapFactory.Options().apply {
                inSampleSize = sample
                if (!needsAlpha) inPreferredConfig = Bitmap.Config.RGB_565
            }
            val raw = BitmapFactory.decodeFile(path, opts) ?: return null
            if (!circular) return raw

            val size = min(raw.width, raw.height).coerceAtMost(maxSizePx)
            val out = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
            val canvas = Canvas(out)
            val paint = Paint(Paint.ANTI_ALIAS_FLAG)
            val radius = size / 2f
            canvas.drawCircle(radius, radius, radius, paint)
            paint.xfermode = PorterDuffXfermode(PorterDuff.Mode.SRC_IN)
            val srcSize = min(raw.width, raw.height)
            val left = (raw.width - srcSize) / 2
            val top = (raw.height - srcSize) / 2
            canvas.drawBitmap(raw, Rect(left, top, left + srcSize, top + srcSize), Rect(0, 0, size, size), paint)
            if (raw !== out) raw.recycle()
            out
        }.getOrNull()
    }
}
