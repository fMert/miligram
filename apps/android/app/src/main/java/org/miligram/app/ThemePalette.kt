package org.miligram.app

import android.content.Context
import android.content.res.Configuration
import android.graphics.Color
import android.os.Build
import androidx.core.content.ContextCompat

/**
 * Resolved color tokens supporting Android 12/13+ Material You dynamic colors
 * and a true #000000 AMOLED black override for OLED panels (e.g., Galaxy S9+).
 */
data class ThemePalette(
    val isDark: Boolean,
    val bg: Int,
    val surface: Int,
    val surfaceAlt: Int,
    val textPrimary: Int,
    val textSecondary: Int,
    val accent: Int,
    val accentText: Int,
    val bubbleOut: Int,
    val bubbleIn: Int,
    val divider: Int,
    val errorBg: Int,
    val errorText: Int,
    val badgeBg: Int,
    val badgeText: Int,
) {
    companion object {
        fun resolve(context: Context, amoledBlack: Boolean): ThemePalette {
            val nightMask = context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK
            val isDark = amoledBlack || nightMask == Configuration.UI_MODE_NIGHT_YES
            val dynamic = Build.VERSION.SDK_INT >= Build.VERSION_CODES.S

            val accent = if (dynamic) {
                ContextCompat.getColor(
                    context,
                    if (isDark) android.R.color.system_accent1_200 else android.R.color.system_accent1_600,
                )
            } else {
                if (isDark) 0xFF8AB4F8.toInt() else 0xFF1A73E8.toInt()
            }

            val accentText = if (dynamic) {
                ContextCompat.getColor(
                    context,
                    if (isDark) android.R.color.system_accent1_900 else android.R.color.system_neutral1_0,
                )
            } else {
                if (isDark) 0xFF0A192F.toInt() else Color.WHITE
            }

            return if (isDark) {
                val baseBg = when {
                    amoledBlack -> Color.BLACK
                    dynamic -> ContextCompat.getColor(context, android.R.color.system_neutral1_900)
                    else -> 0xFF121212.toInt()
                }
                val surface = when {
                    amoledBlack -> 0xFF0A0A0A.toInt()
                    dynamic -> ContextCompat.getColor(context, android.R.color.system_neutral1_800)
                    else -> 0xFF1E1E1E.toInt()
                }
                val surfaceAlt = if (amoledBlack) 0xFF141414.toInt() else 0xFF282828.toInt()
                val bubbleOut = if (dynamic) {
                    ContextCompat.getColor(context, android.R.color.system_accent1_800)
                } else {
                    0xFF1E3A5F.toInt()
                }
                ThemePalette(
                    isDark = true,
                    bg = baseBg,
                    surface = surface,
                    surfaceAlt = surfaceAlt,
                    textPrimary = 0xFFF2F4F7.toInt(),
                    textSecondary = 0xFFA0A8B0.toInt(),
                    accent = accent,
                    accentText = accentText,
                    bubbleOut = bubbleOut,
                    bubbleIn = surfaceAlt,
                    divider = if (amoledBlack) 0xFF1C1C1C.toInt() else 0xFF2C2C2C.toInt(),
                    errorBg = 0xFF441616.toInt(),
                    errorText = 0xFFFFB4AB.toInt(),
                    badgeBg = accent,
                    badgeText = accentText,
                )
            } else {
                val baseBg = if (dynamic) {
                    ContextCompat.getColor(context, android.R.color.system_neutral1_10)
                } else {
                    0xFFFAFAFA.toInt()
                }
                val surface = if (dynamic) {
                    ContextCompat.getColor(context, android.R.color.system_neutral1_50)
                } else {
                    Color.WHITE
                }
                val bubbleOut = if (dynamic) {
                    ContextCompat.getColor(context, android.R.color.system_accent1_100)
                } else {
                    0xFFDCEBFF.toInt()
                }
                ThemePalette(
                    isDark = false,
                    bg = baseBg,
                    surface = surface,
                    surfaceAlt = 0xFFEDEDED.toInt(),
                    textPrimary = 0xFF111315.toInt(),
                    textSecondary = 0xFF5F6368.toInt(),
                    accent = accent,
                    accentText = accentText,
                    bubbleOut = bubbleOut,
                    bubbleIn = 0xFFEAECEF.toInt(),
                    divider = 0xFFE0E0E0.toInt(),
                    errorBg = 0xFFFFDAD6.toInt(),
                    errorText = 0xFF690005.toInt(),
                    badgeBg = accent,
                    badgeText = accentText,
                )
            }
        }
    }
}

/**
 * Single spacing + corner-radius scale (dp) for every programmatic view. Use these instead of
 * ad-hoc numbers so paddings and roundings stay consistent across screens.
 */
object Ui {
    // Spacing scale (4dp grid).
    const val XS = 4
    const val S = 8
    const val M = 12
    const val L = 16
    const val XL = 24

    /** Horizontal gutter for screen edges, top bars, list rows and the composer. */
    const val GUTTER = M

    // Corner radii.
    /** Small inner elements: reply bar, media inside a bubble, file/voice buttons, text inputs. */
    const val R_SM = 8
    /** Controls and cards: buttons, banners, pinned bar, dialogs' inner boxes. */
    const val R_MD = 12
    /** Message bubbles. */
    const val R_LG = 18
    /** Fully rounded: folder tabs, badges, reaction chips, date headers. */
    const val R_PILL = 999
}
