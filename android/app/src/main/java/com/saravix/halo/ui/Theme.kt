package com.saravix.halo.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import uniffi.halo_ffi.Choices
import uniffi.halo_ffi.Colors
import uniffi.halo_ffi.Look
import uniffi.halo_ffi.Texts
import uniffi.halo_ffi.choices
import uniffi.halo_ffi.texts
import uniffi.halo_ffi.BookTexts
import uniffi.halo_ffi.bookTexts

/** Rust's colours, as Compose draws them. */
class Paint(
    val back: Color, val onBack: Color, val quiet: Color, val card: Color, val high: Color,
    val main: Color, val onMain: Color, val soft: Color, val onSoft: Color,
    val second: Color, val onSecond: Color, val third: Color, val onThird: Color,
    val track: Color, val line: Color, val error: Color, val onError: Color,
) {
    constructor(c: Colors) : this(
        c.back.color(), c.onBack.color(), c.quiet.color(), c.card.color(), c.high.color(),
        c.main.color(), c.onMain.color(), c.soft.color(), c.onSoft.color(),
        c.second.color(), c.onSecond.color(), c.third.color(), c.onThird.color(),
        c.track.color(), c.line.color(), c.error.color(), c.onError.color(),
    )

    /** On the way to [to]. */
    fun towards(to: Paint, at: Float) = if (at >= 1f) to else Paint(
        lerp(back, to.back, at), lerp(onBack, to.onBack, at), lerp(quiet, to.quiet, at), lerp(card, to.card, at), lerp(high, to.high, at),
        lerp(main, to.main, at), lerp(onMain, to.onMain, at), lerp(soft, to.soft, at), lerp(onSoft, to.onSoft, at),
        lerp(second, to.second, at), lerp(onSecond, to.onSecond, at), lerp(third, to.third, at), lerp(onThird, to.onThird, at),
        lerp(track, to.track, at), lerp(line, to.line, at), lerp(error, to.error, at), lerp(onError, to.onError, at),
    )
}

private fun UInt.color() = Color(toInt())

private val LocalLook = staticCompositionLocalOf<Look> { error("") }
private val LocalPaint = staticCompositionLocalOf<Paint> { error("") }
private val LocalFont = staticCompositionLocalOf<FontFamily> { FontFamily.Default }

val look: Look @Composable @ReadOnlyComposable get() = LocalLook.current
val paint: Paint @Composable @ReadOnlyComposable get() = LocalPaint.current
/** Rust's fixed texts and choices. */
private val fixed by lazy { texts() }
val pick: Choices by lazy { choices() }
val say: Texts get() = fixed
/** Those about audiobooks. */
val told: BookTexts by lazy { bookTexts() }

val face: FontFamily @Composable @ReadOnlyComposable get() = LocalFont.current

@Composable
fun Themed(look: Look, content: @Composable () -> Unit) {
    val assets = LocalContext.current.assets
    val geist = remember {
        FontFamily(
            Font("Geist-Regular.ttf", assets, FontWeight.Normal),
            Font("Geist-Medium.ttf", assets, FontWeight.Medium),
            Font("Geist-SemiBold.ttf", assets, FontWeight.SemiBold),
        )
    }
    val paint = gliding(look)
    val scheme = (if (look.dark) darkColorScheme() else lightColorScheme()).copy(
        primary = paint.main, onPrimary = paint.onMain,
        primaryContainer = paint.soft, onPrimaryContainer = paint.onSoft,
        secondaryContainer = paint.second, onSecondaryContainer = paint.onSecond,
        tertiaryContainer = paint.third, onTertiaryContainer = paint.onThird,
        background = paint.back, onBackground = paint.onBack,
        surface = paint.back, onSurface = paint.onBack, onSurfaceVariant = paint.quiet,
        surfaceContainerLow = paint.card, surfaceContainer = paint.card, surfaceContainerHigh = paint.high,
        outline = paint.quiet, outlineVariant = paint.line, error = paint.error, onError = paint.onError,
    )
    MaterialTheme(scheme) {
        CompositionLocalProvider(
            LocalLook provides look,
            LocalPaint provides paint,
            LocalFont provides if (look.material) FontFamily.Default else geist,
            content = content,
        )
    }
}

/** New colours fade in: a song change shouldn't flash. */
@Composable
private fun gliding(look: Look): Paint {
    val goal = remember(look.colors) { Paint(look.colors) }
    var from by remember { mutableStateOf(goal) }
    var to by remember { mutableStateOf(goal) }
    var round by remember { mutableIntStateOf(0) }
    val at by animateFloatAsState(round.toFloat(), tween(400), label = "colours")
    val now = from.towards(to, (at - (round - 1)).coerceIn(0f, 1f))
    LaunchedEffect(goal) {
        if (goal !== to) {
            from = now
            to = goal
            round++
        }
    }
    return now
}
