package com.saravix.halo.ui

import androidx.compose.ui.unit.Density
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.isTraversalGroup
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.min
import androidx.compose.ui.unit.sp
import androidx.compose.ui.zIndex
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.saravix.halo.App
import kotlin.math.PI
import kotlin.math.sin
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.halo_ffi.Choice
import uniffi.halo_ffi.Halo
import uniffi.halo_ffi.Song
import uniffi.halo_ffi.Switch
import uniffi.halo_ffi.Tab

val app: App @Composable get() = LocalContext.current.applicationContext as App

/** A phone held sideways. */
val lowScreen: Boolean @Composable get() = LocalConfiguration.current.run { screenHeightDp < 500 && screenWidthDp >= 560 }

/** How much room the window has: a phone (also sideways), a tablet upright or an unfolded phone, a tablet sideways. */
enum class Space { Phone, Middle, Wide }

val space: Space @Composable get() = LocalConfiguration.current.run {
    if (screenHeightDp < 500 || screenWidthDp < 600) Space.Phone else if (screenWidthDp < 1000) Space.Middle else Space.Wide
}

/** What the page has of it, in dp. */
val LocalPageWidth = compositionLocalOf<Int?> { null }
val pageWidth: Int @Composable get() = LocalPageWidth.current ?: LocalConfiguration.current.screenWidthDp

/** Wider, lines of text and rows with a switch at the end are hard to follow. */
val READABLE = 720.dp

/** Grows with the phone's text size, but only to [most] times: where there is no room for more. */
@Composable
fun capped(size: TextUnit, most: Float): TextUnit = LocalDensity.current.fontScale.let { if (it > most) size * (most / it) else size }

/** What Rust answers, asked again when one of [keys] changes; the old answer stays until then. */
@Composable
fun <T> asked(vararg keys: Any?, ask: (Halo) -> T): T? {
    val app = app
    val halo by app.halo.collectAsStateWithLifecycle()
    val answer by produceState<T?>(null, halo, *keys) {
        val h = halo ?: return@produceState
        withContext(Dispatchers.IO) { runCatching { ask(h) } }
            .onSuccess { value = it }
            .onFailure { app.tell(it.message.orEmpty()) }
    }
    return answer
}

/** So large that a title rarely fits on one line. */
val largeText: Boolean @Composable get() = LocalDensity.current.fontScale > 1.3f

/** [tight]: never more than [lines]; otherwise large text may take a second one. */
@Composable
fun Words(
    text: String, size: TextUnit = 16.sp, weight: FontWeight = FontWeight.Normal, color: Color = paint.onBack,
    modifier: Modifier = Modifier, lines: Int = 1, align: TextAlign? = null, tight: Boolean = false,
) = Text(
    text, modifier, color, fontSize = size, fontWeight = weight, fontFamily = face, letterSpacing = 0.sp, lineHeight = 1.3.em,
    textAlign = align, maxLines = if (lines == 1 && !tight && largeText) 2 else lines, overflow = TextOverflow.Ellipsis,
)

// ── Covers ───────────────────────────────────────────────────────────────────

object Covers {
    val kept = object : LruCache<String, Bitmap>((Runtime.getRuntime().maxMemory() / 6).toInt()) {
        override fun sizeOf(key: String, value: Bitmap) = value.byteCount
    }

    /** No larger than needed for [px]. */
    fun read(path: String, px: Int): Bitmap? {
        val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(path, size)
        var step = 1
        while (minOf(size.outWidth, size.outHeight) / (step * 2) >= px) step *= 2
        return BitmapFactory.decodeFile(path, BitmapFactory.Options().apply { inSampleSize = step })
    }
}

/** [size]: how large it is drawn, to load no more than that. */
@Composable
fun Cover(path: String?, size: Dp, shape: Shape, modifier: Modifier = Modifier.size(size), empty: Ic = Ic.Note) {
    val px = with(androidx.compose.ui.platform.LocalDensity.current) { size.roundToPx() }
    val key = "$px $path"
    // A cover that wasn't there may be there now.
    val changes by app.changes.collectAsStateWithLifecycle()
    val image by produceState(path?.let { Covers.kept.get(key) }, key, changes) {
        value = path?.let { p ->
            Covers.kept.get(key) ?: withContext(Dispatchers.IO) { Covers.read(p, px)?.also { Covers.kept.put(key, it) } }
        }
    }
    Box(modifier.clip(shape).background(paint.high), Alignment.Center) {
        val shown = image
        if (shown != null) Image(shown.asImageBitmap(), null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        else Pic(empty, size * 0.4f, paint.quiet)
    }
}

/** Corner of small covers. */
val coverShape: Shape @Composable get() = RoundedCornerShape(if (look.material) 12.dp else 8.dp)
/** Corner of cards and groups. */
val cardShape: Shape @Composable get() = RoundedCornerShape(if (look.material) 28.dp else 16.dp)

// ── Buttons ──────────────────────────────────────────────────────────────────

@Composable
fun IconBtn(
    ic: Ic, label: String, modifier: Modifier = Modifier, size: Dp = 48.dp, pic: Dp = 24.dp,
    back: Color = Color.Transparent, color: Color = paint.onBack, filled: Boolean = false, shape: Shape = CircleShape,
    state: String? = null, onClick: () -> Unit,
) {
    Box(
        modifier.size(size).clip(shape).background(back)
            .clickable(role = Role.Button, onClick = onClick)
            .semantics { contentDescription = label; if (state != null) stateDescription = state },
        Alignment.Center,
    ) { Pic(ic, pic, color, filled) }
}

@Composable
fun Pill(
    text: String, ic: Ic?, modifier: Modifier = Modifier, strong: Boolean = false, height: Dp = 48.dp, on: Boolean = true, onClick: () -> Unit,
) {
    val color = if (strong) paint.onMain else paint.onSecond
    Row(
        // The fade goes first: after the background, switching it left the background undrawn.
        modifier.alpha(if (on) 1f else 0.5f).heightIn(min = height).clip(if (look.material) CircleShape else RoundedCornerShape(12.dp))
            .background(if (strong) paint.main else paint.second)
            .clickable(on, role = Role.Button, onClick = onClick).padding(horizontal = if (largeText) 12.dp else 20.dp, vertical = 4.dp),
        Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), Alignment.CenterVertically,
    ) {
        if (ic != null) Pic(ic, 20.dp, color, ic == Ic.Play)
        Words(text, capped(15.sp, 1.6f), FontWeight.SemiBold, color, lines = 2)
    }
}

@Composable
fun PlayButton(playing: Boolean, size: Dp, back: Color, color: Color, modifier: Modifier = Modifier, onClick: () -> Unit) {
    // Material 3's shape change: rounder while paused.
    val corner by animateDpAsState(if (!look.material || !playing) size / 2 else size * 0.35f, label = "shape")
    IconBtn(
        if (playing) Ic.Pause else Ic.Play, if (playing) say.pause else say.play, modifier, size, size * 0.45f,
        back, color, true, RoundedCornerShape(corner), onClick = onClick,
    )
}

/** A page over another: screen readers say its [name], and don't read what is behind it. */
fun Modifier.page(name: String) = semantics { paneTitle = name; isTraversalGroup = true }

// ── Page parts ───────────────────────────────────────────────────────────────

/** The large title of the main pages. */
@Composable
fun BigTitle(text: String, size: TextUnit = if (look.material) 34.sp else 28.sp, actions: @Composable RowScope.() -> Unit) {
    if (look.material) {
        Column(Modifier.padding(horizontal = 4.dp)) {
            Row(Modifier.fillMaxWidth().height(56.dp), Arrangement.End, Alignment.CenterVertically, actions)
            Words(text, size, FontWeight.SemiBold, modifier = Modifier.padding(12.dp, 4.dp, 12.dp, 14.dp).semantics { heading() })
        }
    } else {
        Row(Modifier.heightIn(min = 72.dp).padding(20.dp, 6.dp, 8.dp, 6.dp), verticalAlignment = Alignment.CenterVertically) {
            Words(text, capped(size, 1.5f), FontWeight.SemiBold, lines = 2, modifier = Modifier.weight(1f).semantics { heading() })
            actions()
        }
    }
}

@Composable
fun BackBar(title: String, onBack: (() -> Unit)?, actions: @Composable RowScope.() -> Unit = {}) {
    Row(Modifier.heightIn(min = 64.dp).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        if (onBack != null) IconBtn(Ic.Back, say.back, onClick = onBack) else Gap(12.dp)
        Words(title, capped(if (look.material) 22.sp else 20.sp, 1.5f), if (look.material) FontWeight.Medium else FontWeight.SemiBold, modifier = Modifier.weight(1f).padding(start = 4.dp).semantics { heading() })
        actions()
    }
}

@Composable
fun Chips(names: List<String>, chosen: Int, modifier: Modifier = Modifier, end: @Composable () -> Unit = {}, onPick: (Int) -> Unit) {
    val material = look.material
    val scroll = rememberScrollState()
    // The chosen one stays in sight, with its neighbour before it.
    var at by remember { mutableIntStateOf(0) }
    val room = with(LocalDensity.current) { 64.dp.roundToPx() }
    LaunchedEffect(chosen, names.size, at) { if (chosen >= 0) scroll.animateScrollTo((at - room).coerceAtLeast(0)) }
    Row(modifier.horizontalScroll(scroll).padding(horizontal = 16.dp), Arrangement.spacedBy(if (material) 8.dp else 2.dp)) {
        names.forEachIndexed { i, name ->
            val on = i == chosen
            val color = when {
                material -> if (on) paint.onSecond else paint.quiet
                else -> if (on) paint.back else paint.quiet
            }
            Row(
                (if (on) Modifier.onPlaced { at = it.positionInParent().x.toInt() } else Modifier).heightIn(min = 48.dp)
                    .clip(RoundedCornerShape(if (material && on) 24.dp else 12.dp))
                    .background(if (material) if (on) paint.second else paint.card else if (on) paint.onBack else Color.Transparent)
                    .clickable(role = Role.Tab) { onPick(i) }
                    .semantics { selected = on }
                    .padding(horizontal = 14.dp),
                Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
            ) {
                if (material && on) Pic(Ic.Check, 18.dp, color)
                Words(name, 15.sp, if (on) FontWeight.SemiBold else FontWeight.Medium, color, tight = true)
            }
        }
        end()
    }
}

@Composable
fun SongRow(
    title: String, about: String, cover: String?, modifier: Modifier = Modifier, active: Boolean = false,
    number: String? = null, round: Boolean = false, tight: Boolean = false, picked: Boolean? = null, onHold: (() -> Unit)? = null, onClick: () -> Unit,
    end: @Composable RowScope.() -> Unit = {},
) {
    val material = look.material
    val select = say.select
    Row(
        modifier.fillMaxWidth().padding(horizontal = 8.dp)
            .clip(RoundedCornerShape(if (material) 16.dp else 12.dp))
            .background(if (picked == true) paint.soft else if (!active) Color.Transparent else if (material) paint.second else paint.card)
            .combinedClickable(onClick = onClick, onLongClick = onHold, onLongClickLabel = if (onHold != null) select else null)
            .semantics { if (picked != null) { role = Role.Checkbox; toggleableState = ToggleableState(picked) } else selected = active }
            .heightIn(min = if (number != null) 56.dp else 64.dp).padding(start = 12.dp, end = 4.dp),
        Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
    ) {
        if (number != null) Box(Modifier.width(24.dp), Alignment.Center) { Words(number, 15.sp, color = paint.quiet) }
        else Cover(cover, 48.dp, if (round) CircleShape else coverShape, empty = if (round) Ic.Artist else Ic.Note)
        Column(Modifier.weight(1f)) {
            Words(title, 16.sp, FontWeight.Medium, if (active && !material) paint.main else paint.onBack, tight = tight)
            if (about.isNotEmpty()) Words(about, if (material) 14.sp else 13.sp, color = paint.quiet, tight = tight)
        }
        Row(verticalAlignment = Alignment.CenterVertically, content = end)
    }
}

/** A song in a list, with its length and menu. Held, it starts picking several ([Picking]). */
@Composable
fun ListSong(s: Song, active: Boolean, onMenu: () -> Unit, modifier: Modifier = Modifier, grip: (@Composable () -> Unit)? = null, onClick: () -> Unit) {
    val picking = picking
    val picked = if (picking.on) s.key in picking.keys else null
    SongRow(
        s.title, if (s.number != null) "" else s.about, s.cover, modifier.alpha(if (s.missing) 0.5f else 1f), active = active, number = s.number, tight = grip != null,
        picked = picked, onHold = { picking.turn(s.key) }, onClick = { if (picking.on) picking.turn(s.key) else onClick() },
    ) {
        if (s.number != null && s.stars > 0u) {
            Row(Modifier.padding(end = 10.dp).semantics { contentDescription = s.starsText }) {
                repeat(s.stars.toInt()) { Pic(Ic.Star, 13.dp, paint.main, true) }
            }
        }
        if (grip == null || picked != null) Words(s.length, 13.sp, color = paint.quiet, tight = true)
        if (picked != null) return@SongRow Tick(picked)
        IconBtn(Ic.More, s.more, pic = 20.dp, color = paint.quiet, onClick = onMenu)
        grip?.invoke()
    }
}

/** Settings rows that belong together. */
@Composable
fun Together(vararg rows: @Composable () -> Unit) {
    if (look.material) {
        Column(Modifier.padding(horizontal = 16.dp), Arrangement.spacedBy(2.dp)) {
            rows.forEachIndexed { i, row ->
                val top = if (i == 0) 20.dp else 4.dp
                val end = if (i == rows.lastIndex) 20.dp else 4.dp
                Box(Modifier.clip(RoundedCornerShape(top, top, end, end)).background(paint.card)) { row() }
            }
        }
    } else {
        Column(Modifier.padding(horizontal = 16.dp).clip(RoundedCornerShape(16.dp)).background(paint.card)) { rows.forEach { it() } }
    }
}

/** [wide]: what stands at its [end] goes below large text, which needs the room. */
@Composable
fun SettingRow(ic: Ic, title: String, about: String?, onClick: (() -> Unit)? = null, wide: Boolean = false, end: @Composable () -> Unit = {}) {
    Row(
        (if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier)
            .fillMaxWidth().heightIn(min = 68.dp).padding(horizontal = 16.dp, vertical = 8.dp),
        Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
    ) {
        Pic(ic, 22.dp, paint.quiet)
        Column(Modifier.weight(1f)) {
            Words(title, 16.sp, FontWeight.Medium, lines = if (largeText) 4 else 2)
            if (about != null) Words(about, if (look.material) 14.sp else 13.sp, color = paint.quiet, lines = if (largeText) 14 else 6)
            if (wide && largeText) { Gap(6.dp); end() }
        }
        if (!wide || !largeText) end()
    }
}

@Composable
fun SwitchRow(ic: Ic, title: String, about: String?, on: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        Modifier.semantics(mergeDescendants = true) { role = Role.Switch; stateDescription = if (on) say.on else say.off }
            .clickable { onChange(!on) },
    ) { SettingRow(ic, title, about) { Toggle(on) } }
}

/** Only the switch, at the top of a page. */
@Composable
fun SwitchBtn(name: String, on: Boolean, onChange: (Boolean) -> Unit) {
    Box(
        Modifier.padding(end = 8.dp).clip(CircleShape).clickable(role = Role.Switch) { onChange(!on) }
            .semantics { contentDescription = name; stateDescription = if (on) say.on else say.off }.padding(4.dp, 10.dp),
    ) { Toggle(on) }
}

@Composable
private fun Toggle(on: Boolean) {
    val material = look.material
    val knob = if (material) if (on) 24.dp else 16.dp else 22.dp
    val room = if (material) if (on) 4.dp else 8.dp else 3.dp
    val at by animateDpAsState(if (on) (if (material) 52.dp else 48.dp) - knob - room else room, label = "switch")
    Box(
        Modifier.size(if (material) 52.dp else 48.dp, if (material) 32.dp else 28.dp).clip(CircleShape)
            .background(if (on) paint.main else paint.track),
        Alignment.CenterStart,
    ) {
        Box(Modifier.padding(start = at).size(knob).clip(CircleShape).background(if (on) paint.onMain else if (material) paint.quiet else paint.onBack), Alignment.Center) {
            if (material && on) Pic(Ic.Check, 16.dp, paint.main)
        }
    }
}

@Composable
fun Stars(stars: Int, onPick: (Int) -> Unit) {
    // (All five fit beside the heart and the clock, on the narrowest phone too.)
    val width = if (LocalConfiguration.current.screenWidthDp < 340) 44.dp else 48.dp
    Row {
        pick.stars.forEachIndexed { i, name ->
            IconBtn(
                if (i < stars) Ic.Star else Ic.NoStar, name, Modifier.width(width), pic = 22.dp,
                color = if (i < stars) paint.main else paint.quiet, filled = i < stars,
                state = if (i + 1 == stars) say.chosen else null,
            ) { onPick(i + 1) }
        }
    }
}

// ── Where the song is ────────────────────────────────────────────────────────

/** Modern: the song's waves, or a [plain] line. Material 3: a wavy line. [at] and [onSeek]: 0 to 1. */
@Composable
fun SeekBar(at: Float, wave: ByteArray?, moving: Boolean, words: String, name: String = say.songPosition, plain: Boolean = false, onDrag: (Float?) -> Unit, onSeek: (Float) -> Unit) {
    val material = look.material
    val (main, track) = paint.main to paint.track
    val knob = paint.onBack
    val seek by rememberUpdatedState(onSeek)
    val drag by rememberUpdatedState(onDrag)
    BoxWithConstraints(Modifier.fillMaxWidth().height(if (material || plain) 48.dp else 56.dp)) {
        val width = constraints.maxWidth.toFloat()
        Canvas(
            Modifier.fillMaxSize()
                .semantics {
                    contentDescription = name
                    stateDescription = words
                    progressBarRangeInfo = ProgressBarRangeInfo(at, 0f..1f)
                    setProgress { seek(it); true }
                }
                .pointerInput(width) { detectTapGestures { seek((it.x / width).coerceIn(0f, 1f)) } }
                .pointerInput(width) {
                    var x = 0f
                    detectHorizontalDragGestures(
                        onDragStart = { x = it.x; drag((x / width).coerceIn(0f, 1f)) },
                        onDragEnd = { seek((x / width).coerceIn(0f, 1f)); drag(null) },
                        onDragCancel = { drag(null) },
                    ) { change, by -> change.consume(); x += by; drag((x / width).coerceIn(0f, 1f)) }
                },
        ) { if (material) wavy(at, moving, main, track) else if (plain) line(at, main, track, knob) else waves(at, wave, main, track) }
    }
}

/** [from]: where the coloured part begins. */
fun DrawScope.line(at: Float, main: Color, track: Color, knob: Color, from: Float = 0f) {
    val (w, r) = 4.dp.toPx() to 9.dp.toPx()
    val y = size.height / 2
    val x = r + (size.width - 2 * r) * at
    drawLine(track, Offset(w / 2, y), Offset(size.width - w / 2, y), w, StrokeCap.Round)
    drawLine(main, Offset(if (from > 0f) r + (size.width - 2 * r) * from else w / 2, y), Offset(x, y), w, StrokeCap.Round)
    drawCircle(knob, r, Offset(x, y))
}

/** In whole pixels, so that all look the same: a bar's width, and from one to the next. */
private fun Density.bar(): Pair<Int, Int> {
    val w = 1.8.dp.roundToPx()
    return w to w + 1.4.dp.roundToPx()
}

/** How many of the song's waves fit into [width] pixels. */
fun Density.waveBars(width: Int): Int = bar().let { (w, step) -> ((width + step - w) / step).coerceAtLeast(1) }

private fun DrawScope.waves(at: Float, wave: ByteArray?, main: Color, track: Color) {
    val n = waveBars(size.width.toInt())
    val (w, step) = bar()
    val left = (size.width.toInt() - (n * step - (step - w))) / 2
    repeat(n) { i ->
        val loud = wave?.takeIf { it.size == n }?.let { (it[i].toInt() and 0xff) / 255f } ?: 0f
        val h = maxOf(w.toFloat(), size.height * loud)
        drawRoundRect(
            if ((i + 0.5f) / n <= at) main else track,
            Offset((left + i * step).toFloat(), (size.height - h) / 2), Size(w.toFloat(), h), CornerRadius(w / 2f),
        )
    }
}

private fun DrawScope.wavy(at: Float, moving: Boolean, main: Color, track: Color) {
    val mid = size.height / 2
    val thick = 4.dp.toPx()
    val x = size.width * at
    val gap = 6.dp.toPx()
    if (x + gap < size.width) drawLine(track, Offset(x + gap, mid), Offset(size.width - thick / 2, mid), thick, StrokeCap.Round)
    if (x - gap > thick) {
        val high = if (moving) 3.dp.toPx() else 0f
        val long = 20.dp.toPx()
        val line = Path().apply {
            moveTo(thick / 2, mid)
            var i = thick / 2
            while (i < x - gap) {
                i = minOf(i + 2f, x - gap)
                lineTo(i, mid + high * sin(i / long * 2 * PI).toFloat())
            }
        }
        drawPath(line, main, style = Stroke(thick, cap = StrokeCap.Round))
    }
    val left = (x - thick / 2).coerceIn(0f, size.width - thick)
    drawRoundRect(main, Offset(left, mid - 10.dp.toPx()), Size(thick, 20.dp.toPx()), CornerRadius(thick / 2))
}

/** The ring round Modern's small cover. */
@Composable
fun Ring(at: Float, size: Dp, inner: @Composable () -> Unit) {
    val (main, track) = paint.main to paint.track
    Box(Modifier.size(size), Alignment.Center) {
        Canvas(Modifier.fillMaxSize()) {
            val w = 3.dp.toPx()
            val box = Size(this.size.width - w, this.size.height - w)
            drawArc(track, 0f, 360f, false, Offset(w / 2, w / 2), box, style = Stroke(w))
            drawArc(main, -90f, 360f * at, false, Offset(w / 2, w / 2), box, style = Stroke(w, cap = StrokeCap.Round))
        }
        inner()
    }
}

@Composable
fun Heading(text: String, onAll: (() -> Unit)? = null) {
    Row(Modifier.fillMaxWidth().padding(start = if (look.material) 16.dp else 20.dp, end = 8.dp).heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
        Words(text, if (look.material) 22.sp else 18.sp, FontWeight.SemiBold, modifier = Modifier.weight(1f).semantics { heading() })
        if (onAll != null) {
            Box(Modifier.clip(CircleShape).clickable(role = Role.Button, onClick = onAll).heightIn(min = 48.dp).padding(horizontal = 12.dp), Alignment.Center) {
                Words(say.seeAll, 14.sp, FontWeight.Medium, if (look.material) paint.main else paint.quiet)
            }
        }
    }
}

@Composable
fun Gap(size: Dp) = Spacer(Modifier.size(size))

// ── Putting something in ─────────────────────────────────────────────────────

/** A line of text to type. [name]: what it is, where no [label] shows it. */
@Composable
fun Field(
    label: String?, text: String, modifier: Modifier = Modifier, hint: String = "", name: String = label.orEmpty(), on: Boolean = true,
    digits: Boolean = false, lines: Int = 1, web: Boolean = false, focus: FocusRequester? = null, onDone: (() -> Unit)? = null, onChange: (String) -> Unit,
) {
    val material = look.material
    val keys = LocalFocusManager.current
    // The cursor starts behind the text, not before it.
    var typed by remember { mutableStateOf(TextFieldValue(text, TextRange(text.length))) }
    Column(modifier.fillMaxWidth(), Arrangement.spacedBy(5.dp)) {
        if (label != null && !material) Words(label, 13.sp, color = paint.quiet)
        BasicTextField(
            if (typed.text == text) typed else TextFieldValue(text, TextRange(text.length)),
            { typed = it; if (it.text != text) onChange(it.text) },
            Modifier.fillMaxWidth().then(if (focus != null) Modifier.focusRequester(focus) else Modifier).semantics { contentDescription = name },
            enabled = on, singleLine = lines == 1, maxLines = lines, textStyle = TextStyle(paint.onBack, 16.sp, FontWeight.Medium, fontFamily = face), cursorBrush = SolidColor(paint.main),
            keyboardOptions = KeyboardOptions(
                // (Names are no words to correct.)
                if (web) KeyboardCapitalization.None else KeyboardCapitalization.Sentences, autoCorrectEnabled = false, keyboardType = if (digits) KeyboardType.Number else if (web) KeyboardType.Uri else KeyboardType.Text,
                imeAction = if (lines > 1) ImeAction.Default else ImeAction.Done,
            ),
            keyboardActions = KeyboardActions { if (onDone != null) onDone() else keys.clearFocus() },
            decorationBox = { field ->
                Column(
                    Modifier.fillMaxWidth().clip(RoundedCornerShape(if (material && label != null) 16.dp else 12.dp)).background(paint.high).heightIn(min = 48.dp).padding(14.dp, 8.dp),
                    Arrangement.Center,
                ) {
                    if (label != null && material) Words(label, 12.sp, color = paint.quiet)
                    Box { if (text.isEmpty()) Words(hint, 16.sp, color = paint.quiet); field() }
                }
            },
        )
    }
}

@Composable
fun Menu(open: Boolean, onClose: () -> Unit, names: List<String>, chosen: Int = -1, onPick: (Int) -> Unit) {
    DropdownMenu(open, onClose, containerColor = paint.high, shape = RoundedCornerShape(16.dp)) {
        names.forEachIndexed { i, name ->
            val on = i == chosen
            DropdownMenuItem(
                { Words(name, 15.sp, if (on) FontWeight.SemiBold else FontWeight.Normal) }, { onClose(); onPick(i) },
                trailingIcon = if (on) ({ Pic(Ic.Check, 18.dp) }) else null,
            )
        }
    }
}

/** One of several. */
@Composable
fun Select(name: String, choice: Choice, modifier: Modifier = Modifier, on: Boolean = true, onPick: (UInt) -> Unit) {
    var open by remember { mutableStateOf(false) }
    val chosen = choice.chosen.toInt()
    val value = choice.options.getOrElse(chosen) { "" }
    Box(modifier) {
        Row(
            // (As wide as asked for, or as its text.)
            Modifier.then(if (modifier == Modifier) Modifier else Modifier.fillMaxWidth()).heightIn(min = 48.dp).clip(RoundedCornerShape(12.dp)).background(paint.high)
                .clickable(on, role = Role.DropdownList) { open = true }.semantics { contentDescription = name; stateDescription = value }.padding(start = 14.dp, end = 10.dp),
            Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
        ) {
            Words(value, 15.sp, FontWeight.Medium, modifier = Modifier.weight(1f, fill = modifier != Modifier), lines = 2)
            if (on) Pic(Ic.Down, 18.dp, paint.quiet)
        }
        Menu(open, { open = false }, choice.options, chosen) { onPick(it.toUInt()) }
    }
}

// ── Asking ───────────────────────────────────────────────────────────────────

@Composable
fun TextBtn(text: String, on: Boolean = true, color: Color = paint.main, onClick: () -> Unit) {
    Box(
        Modifier.clip(CircleShape).clickable(on, role = Role.Button, onClick = onClick).heightIn(min = 48.dp).padding(horizontal = 14.dp).alpha(if (on) 1f else 0.5f),
        Alignment.Center,
    ) { Words(text, 15.sp, FontWeight.SemiBold, color) }
}

@Composable
fun AskDialog(question: String, about: String?, yes: String, no: String, onClose: () -> Unit, calm: Boolean = false, onYes: () -> Unit) {
    AlertDialog(
        onClose, { TextBtn(yes, color = if (calm) paint.main else paint.error) { onClose(); onYes() } }, dismissButton = { TextBtn(no, onClick = onClose) },
        title = { Words(question, 20.sp, FontWeight.SemiBold, lines = 4) }, text = about?.let { { Words(it, 15.sp, color = paint.quiet, lines = 6) } }, containerColor = paint.card,
    )
}

@Composable
fun NameDialog(
    title: String, yes: String, start: String, onClose: () -> Unit, label: String = say.playlistName, about: String? = null, mayBeEmpty: Boolean = false,
    onName: (String) -> Unit,
) {
    var name by rememberSaveable { mutableStateOf(start) }
    val focus = remember { FocusRequester() }
    fun done() {
        val typed = name
        if (typed.isBlank() && !mayBeEmpty) return
        // The page may go this instant, and would come back with the old name typed.
        name = start
        onClose()
        onName(typed)
    }
    AlertDialog(
        onClose, { TextBtn(yes, mayBeEmpty || name.isNotBlank()) { done() } }, dismissButton = { TextBtn(say.cancel, onClick = onClose) },
        title = { Words(title, 20.sp, FontWeight.SemiBold, lines = 2) }, containerColor = paint.card,
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), Arrangement.spacedBy(14.dp)) {
                if (about != null) Words(about, 15.sp, color = paint.quiet, lines = 8)
                Field(label, name, focus = focus, onDone = ::done) { name = it }
            }
        },
    )
    LaunchedEffect(Unit) { focus.requestFocus() }
}

// ── Rows that can be dragged to another place ────────────────────────────────

class Moving<T>(val list: LazyListState, private val row: Float, private val key: (T) -> Any) {
    var rows by mutableStateOf(emptyList<T>())
    var held by mutableIntStateOf(-1)
        private set
    var far by mutableFloatStateOf(0f)
        private set
    private var from = -1

    fun start(at: Int) { held = at; from = at; far = 0f }

    fun by(y: Float) {
        if (held < 0) return
        far += y
        while (far > row / 2 && held < rows.lastIndex) step(1)
        while (far < -row / 2 && held > 0) step(-1)
    }

    private fun step(by: Int) {
        // (Or the list would follow the row at its top.)
        list.requestScrollToItem(list.firstVisibleItemIndex, list.firstVisibleItemScrollOffset)
        rows = rows.toMutableList().apply { add(held + by, removeAt(held)) }
        held += by
        far -= by * row
    }

    /** Where it came from and went to. */
    fun end() = (from to held).also { held = -1; far = 0f }

    /** One place up or down, without dragging. */
    fun move(at: Int, by: Int) = (at + by in rows.indices).also { if (it) rows = rows.toMutableList().apply { add(at + by, removeAt(at)) } }

    /** At the edges the list moves on under the finger. */
    suspend fun scroll() {
        while (held >= 0) {
            withFrameNanos {}
            val info = list.layoutInfo
            val me = rows.getOrNull(held)?.let { r -> info.visibleItemsInfo.find { it.key == key(r) } } ?: continue
            val top = me.offset + far
            val by = when {
                top < info.viewportStartOffset + row / 2 -> -row / 6
                top + row * 1.5f > info.viewportEndOffset - info.afterContentPadding -> row / 6
                else -> 0f
            }
            if (by != 0f) by(list.scrollBy(by))
        }
    }
}

/** The rows shown stay as they were dropped until Rust has the new order. */
@Composable
fun <T> moving(rows: List<T>?, key: (T) -> Any): Moving<T> {
    val list = rememberLazyListState()
    val row = with(LocalDensity.current) { rowHeight.toPx() }
    val moving = remember { Moving(list, row, key) }
    remember(rows) { if (rows != null && moving.held < 0) moving.rows = rows; rows }
    LaunchedEffect(moving.held >= 0) { moving.scroll() }
    return moving
}

/** Two lines, however large the text. */
val rowHeight: Dp @Composable get() = 64.dp * (LocalDensity.current.fontScale * 0.7f).coerceAtLeast(1f)

@Composable
fun <T> LazyItemScope.movable(moving: Moving<T>, at: Int, onMove: (Int, Int) -> Unit): Modifier {
    val place by rememberUpdatedState(at)
    val (up, down) = say.moveUp to say.moveDown
    fun step(by: Int) = moving.move(place, by).also { if (it) onMove(place, place + by) }
    return (if (at == moving.held) Modifier.zIndex(1f).graphicsLayer { translationY = moving.far } else Modifier.animateItem(null, fadeOutSpec = null))
        .height(rowHeight).semantics { customActions = listOf(CustomAccessibilityAction(up) { step(-1) }, CustomAccessibilityAction(down) { step(1) }) }
}

@Composable
fun <T> Grip(moving: Moving<T>, at: Int, name: String, onMove: (Int, Int) -> Unit) {
    val place by rememberUpdatedState(at)
    val move by rememberUpdatedState(onMove)
    Box(
        Modifier.size(48.dp).pointerInput(moving) {
            detectDragGestures(
                onDragStart = { moving.start(place) },
                onDragEnd = { val (from, to) = moving.end(); if (from != to) move(from, to) },
                onDragCancel = { val (from, to) = moving.end(); if (from != to) move(from, to) },
            ) { change, by -> change.consume(); moving.by(by.y) }
        }.semantics { contentDescription = name },
        Alignment.Center,
    ) { Pic(Ic.Grip, 20.dp, paint.quiet) }
}
