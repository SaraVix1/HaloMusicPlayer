package com.saravix.halo.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitVerticalTouchSlopOrCancellation
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.verticalDrag
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.Band
import uniffi.halo_ffi.Dial
import uniffi.halo_ffi.crossfadeText
import uniffi.halo_ffi.decibels
import uniffi.halo_ffi.widthText

/** [books]: the audiobooks' sound, not the music's. */
@Composable
fun SoundPage(books: Boolean, onBack: () -> Unit, room: PaddingValues) {
    val app = app
    val sounds by app.sounds.collectAsStateWithLifecycle()
    val v = asked(sounds) { it.sound(books) } ?: return
    var naming by rememberSaveable { mutableStateOf(false) }
    var deleting by rememberSaveable { mutableStateOf(false) }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(room), Arrangement.spacedBy(12.dp)) {
        BackBar(say.sound, onBack)
        v.tone?.let { tone ->
            Together(
                { DialRow(say.bass, tone.bass, ::decibels) { app.send(Action.SetBass(it)) } },
                { DialRow(say.treble, tone.treble, ::decibels) { app.send(Action.SetTreble(it)) } },
            )
        }
        v.clarity?.let { clarity ->
            Together({
                Column(Modifier.padding(bottom = 8.dp)) {
                    SettingRow(Ic.Wand, say.clarity, say.clarityAbout)
                    Chips(clarity.names, clarity.chosen.toInt()) { app.send(Action.SetClarity(it.toUInt())) }
                }
            })
        }
        HoldPill(say.compare, say.comparing, v.changed, Modifier.padding(horizontal = 16.dp)) { app.send(Action.Compare(it)) }
        Column {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f)) { Heading(say.equalizer) }
                SwitchBtn(say.equalizer, v.on) { app.send(Action.TurnEqualizer(books, it)) }
            }
            if (v.on) Chips(v.presets.map { it.name }, v.chosen?.toInt() ?: -1) { app.send(Action.PickPreset(books, v.presets[it].preset)) }
        }
        if (v.on) Row(Modifier.padding(horizontal = 16.dp).fillMaxWidth().clip(cardShape).background(paint.card).padding(6.dp, 14.dp)) {
            v.bands.forEachIndexed { i, band -> BandSlider(band, v.maxDb, Modifier.weight(1f)) { app.send(Action.SetBand(books, i.toUInt(), it)) } }
        }
        if (v.on) Row(Modifier.padding(horizontal = 16.dp).height(IntrinsicSize.Min), Arrangement.spacedBy(8.dp)) {
            if (v.own == null) Pill(say.savePreset, Ic.Plus, Modifier.weight(1.4f).fillMaxHeight()) { naming = true }
            else Pill(say.deletePreset, Ic.Delete, Modifier.weight(1.4f).fillMaxHeight()) { deleting = true }
            Pill(say.reset, Ic.Refresh, Modifier.weight(1f).fillMaxHeight(), on = !v.flat) { app.send(Action.ResetBands(books)) }
        }
        val width = @Composable { DialRow(say.stereoWidth, v.width, ::widthText) { app.send(Action.SetWidth(books, it)) } }
        val fade = v.crossfade
        if (fade == null) Together(width) else Together(width, { DialRow(say.crossfade, fade, ::crossfadeText) { app.send(Action.SetCrossfade(it)) } })
        val profile = @Composable { SwitchRow(Ic.Phone, say.outputProfile, v.output, v.profile) { app.send(Action.TurnProfile(books, it)) } }
        // (It only eases the equalizer.)
        if (!v.on) Together(profile) else Together({ SwitchRow(Ic.Sound, say.dynamic, say.dynamicAbout, v.dynamic) { app.send(Action.TurnDynamic(books, it)) } }, profile)
        Gap(4.dp)
    }
    if (naming) NameDialog(say.savePreset, say.save, "", { naming = false }, say.presetName) { app.send(Action.SavePreset(books, it)) }
    if (deleting) v.own?.let { own -> AskDialog(own.question, null, say.delete, say.cancel, { deleting = false }) { app.send(Action.DeletePreset(own.id)) } } ?: run { deleting = false }
}

/** Works for as long as it is held; for a screen reader it is a switch. */
@Composable
private fun HoldPill(text: String, held: String, on: Boolean, modifier: Modifier, onHold: (Boolean) -> Unit) {
    var down by remember { mutableStateOf(false) }
    val hold by rememberUpdatedState { now: Boolean -> if (now != down) { down = now; onHold(now) } }
    DisposableEffect(Unit) { onDispose { hold(false) } }
    LifecycleEventEffect(Lifecycle.Event.ON_PAUSE) { hold(false) }
    LaunchedEffect(on) { if (!on) hold(false) }
    Row(
        modifier.alpha(if (on) 1f else 0.5f).fillMaxWidth().heightIn(min = 48.dp).clip(if (look.material) CircleShape else RoundedCornerShape(12.dp))
            .background(if (down) paint.main else paint.second)
            .semantics(mergeDescendants = true) {
                role = Role.Switch
                stateDescription = if (down) say.on else say.off
                if (on) onClick { hold(!down); true } else disabled()
            }
            .pointerInput(on) {
                if (on) awaitEachGesture {
                    awaitFirstDown()
                    hold(true)
                    waitForUpOrCancellation()
                    hold(false)
                }
            }
            .padding(horizontal = 20.dp, vertical = 4.dp),
        Arrangement.Center, Alignment.CenterVertically,
    ) { Words(if (down) held else text, 15.sp, FontWeight.SemiBold, if (down) paint.onMain else paint.onSecond, lines = 2, align = TextAlign.Center) }
}

/** What a slider shows: Rust's value, or the finger's until Rust has it too. */
private class Held(private val step: Float, private val range: ClosedFloatingPointRange<Float>) {
    var value by mutableStateOf<Float?>(null)
    var finger by mutableStateOf(false)
    private var raw = 0f

    fun start(from: Float) { raw = from; finger = true }
    private fun near(x: Float) = ((x / step).roundToInt() * step).coerceIn(range)
    /** The new value, if it is another one. */
    fun by(d: Float) = near((raw + d).coerceIn(range).also { raw = it }).takeIf { it != value }?.also { value = it }
    fun to(x: Float) = near(x).also { value = it }
}

@Composable
private fun held(at: Float, step: Float, range: ClosedFloatingPointRange<Float>): Held {
    val held = remember(step, range) { Held(step, range) }
    LaunchedEffect(at, held.finger, held.value) {
        val mine = held.value
        if (held.finger || mine == null) return@LaunchedEffect
        if (abs(mine - at) > 0.01f) delay(1000)
        held.value = null
    }
    return held
}

@Composable
private fun BandSlider(band: Band, max: Float, modifier: Modifier, onSet: (Float) -> Unit) {
    val held = held(band.db, 1f, -max..max)
    val at = held.value ?: band.db
    val set by rememberUpdatedState(onSet)
    val now by rememberUpdatedState(at)
    val material = look.material
    val (main, track, knob) = Triple(paint.main, paint.track, paint.onBack)
    // Ten side by side: there is no room for larger text.
    val size = (12f / LocalDensity.current.fontScale.coerceAtLeast(1f) * LocalDensity.current.fontScale.coerceIn(1f, 1.15f)).sp
    val words = decibels(at)
    Column(modifier, Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally) {
        Words(words, size)
        Canvas(
            Modifier.fillMaxWidth().height(190.dp)
                .semantics {
                    contentDescription = band.name
                    stateDescription = words
                    progressBarRangeInfo = ProgressBarRangeInfo(at, -max..max, (max * 2).toInt() - 1)
                    setProgress { set(held.to(it)); true }
                }
                .pointerInput(max) { detectTapGestures { set(held.to(max - it.y / this.size.height * max * 2)) } }
                .pointerInput(max) {
                    // Only from the knob: elsewhere the finger scrolls the page.
                    awaitEachGesture {
                        val down = awaitFirstDown(requireUnconsumed = false)
                        val pad = 10.dp.toPx()
                        val knobAt = pad + (this.size.height - 2 * pad) * (1 - (now + max) / (2 * max))
                        if (abs(down.position.y - knobAt) > 24.dp.toPx()) return@awaitEachGesture
                        fun move(by: Float) { held.by(-by / (this.size.height - 2 * pad) * max * 2)?.let(set) }
                        val first = awaitVerticalTouchSlopOrCancellation(down.id) { change, over -> change.consume(); held.start(now); move(over) }
                        if (first != null) verticalDrag(first.id) { move(it.positionChange().y); it.consume() }
                        held.finger = false
                    }
                },
        ) {
            val x = this.size.width / 2
            val pad = 10.dp.toPx()
            val y = pad + (this.size.height - 2 * pad) * (1 - (at + max) / (2 * max))
            if (material) {
                val w = minOf(14.dp.toPx(), this.size.width * 0.5f)
                bar(track, x, 0f, y - 6.dp.toPx(), w)
                bar(main, x, y + 6.dp.toPx(), this.size.height, w)
                drawLine(main, Offset(x - w * 0.85f, y), Offset(x + w * 0.85f, y), 4.dp.toPx(), StrokeCap.Round)
            } else {
                val w = 4.dp.toPx()
                drawLine(track, Offset(x, w / 2), Offset(x, this.size.height - w / 2), w, StrokeCap.Round)
                drawLine(main, Offset(x, this.size.height / 2), Offset(x, y), w)
                drawCircle(knob, 9.dp.toPx(), Offset(x, y))
            }
        }
        Words(band.label, size, color = paint.quiet)
    }
}

private fun DrawScope.bar(color: Color, x: Float, top: Float, end: Float, w: Float) {
    // (No crumb below the knob at the very end.)
    if (end - top > w / 2) drawRoundRect(color, Offset(x - w / 2, top), Size(w, end - top), CornerRadius(minOf(w, end - top) / 2))
}

@Composable
fun DialRow(name: String, dial: Dial, text: (Float) -> String, titled: Boolean = true, onSet: (Float) -> Unit) {
    val held = held(dial.at, dial.step, dial.min..dial.max)
    val at = held.value ?: dial.at
    val set by rememberUpdatedState(onSet)
    val now by rememberUpdatedState(at)
    val material = look.material
    val (main, track, knob) = Triple(paint.main, paint.track, paint.onBack)
    val words = text(at)
    Column(Modifier.padding(20.dp, 14.dp, 20.dp, 8.dp)) {
        if (titled) Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
            Words(name, 16.sp, FontWeight.Medium, modifier = Modifier.weight(1f))
            Words(words, 16.sp, FontWeight.Medium, paint.main)
        }
        Canvas(
            Modifier.fillMaxWidth().height(48.dp)
                .semantics {
                    contentDescription = name
                    stateDescription = words
                    progressBarRangeInfo = ProgressBarRangeInfo(at, dial.min..dial.max, ((dial.max - dial.min) / dial.step).roundToInt() - 1)
                    setProgress { set(held.to(it)); true }
                }
                .pointerInput(dial.max) { detectTapGestures { set(held.to(dial.min + it.x / size.width * (dial.max - dial.min))) } }
                .pointerInput(dial.max) {
                    detectHorizontalDragGestures(
                        onDragStart = { held.start(now) }, onDragEnd = { held.finger = false }, onDragCancel = { held.finger = false },
                    ) { change, by -> change.consume(); held.by(by / size.width * (dial.max - dial.min))?.let(set) }
                },
        ) {
            val y = size.height / 2
            fun part(of: Float) = (of - dial.min) / (dial.max - dial.min)
            val part = part(at)
            // Both ways: the colour begins in the middle.
            val zero = if (dial.min < 0f) part(0f) else 0f
            if (material) {
                val pad = 2.dp.toPx()
                val x = pad + (size.width - 2 * pad) * part
                val h = 16.dp.toPx()
                val gap = 8.dp.toPx()
                fun bar(color: Color, from: Float, to: Float) {
                    if (to - from > 1f) drawRoundRect(color, Offset(from, y - h / 2), Size(to - from, h), CornerRadius(minOf(h, to - from) / 2))
                }
                val from = size.width * zero
                bar(track, 0f, minOf(from, x - gap))
                bar(main, from, x - gap)
                bar(main, x + gap, from)
                bar(track, maxOf(from, x + gap), size.width)
                drawLine(main, Offset(x, y - 18.dp.toPx()), Offset(x, y + 18.dp.toPx()), 4.dp.toPx(), StrokeCap.Round)
            } else line(part, main, track, knob, zero)
        }
    }
}
