package com.saravix.halo.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.BlurredEdgeTreatment
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.min
import androidx.compose.ui.unit.sp
import androidx.compose.ui.zIndex
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlin.math.roundToInt
import kotlinx.coroutines.launch
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.Group
import uniffi.halo_ffi.PlayerView
import uniffi.halo_ffi.Playing
import uniffi.halo_ffi.Repeat
import uniffi.halo_ffi.clock

private val PlayerView.at get() = now?.lengthMs?.takeIf { it > 0uL }?.let { (positionMs.toFloat() / it.toFloat()).coerceIn(0f, 1f) } ?: 0f

// ── The bar at the bottom ────────────────────────────────────────────────────

/** Side by side, or one below the other; each part takes the modifier it is given. */
@Composable
private fun Lined(row: Boolean, modifier: Modifier, parts: @Composable (Modifier) -> Unit) {
    if (row) Row(modifier, verticalAlignment = Alignment.CenterVertically) { parts(Modifier.weight(1f)) }
    else Column(modifier) { parts(Modifier) }
}

/** The playing song and the main pages: one floating bar in Modern, Android's own shape in Material 3. */
@Composable
fun Dock(chosen: Int, onPage: (Int) -> Unit, onOpen: () -> Unit, modifier: Modifier) {
    val app = app
    val player by app.player.collectAsStateWithLifecycle()
    val pages = listOf(Ic.Home to "Home", Ic.Library to "Library", Ic.Search to "Search")
    val v = player
    val now = v?.now
    // Sideways there is little height: all in one row.
    val flat = lowScreen
    if (look.material) Lined(flat, modifier.fillMaxWidth().then(if (flat) Modifier.background(paint.card).navigationBarsPadding() else Modifier)) { part ->
        if (now != null) Column(
            part.padding(horizontal = 8.dp).padding(bottom = if (flat) 0.dp else 8.dp).fillMaxWidth().clip(RoundedCornerShape(20.dp)).background(paint.soft).clickable(onClickLabel = "Open now playing", onClick = onOpen),
        ) {
            Row(Modifier.padding(8.dp, 8.dp, 6.dp, 6.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Cover(now.cover, 44.dp, RoundedCornerShape(12.dp))
                Column(Modifier.weight(1f)) {
                    Words(now.title, 15.sp, FontWeight.SemiBold, paint.onSoft)
                    Words(now.artist, 13.sp, color = paint.onSoft)
                }
                PlayButton(v.isPlaying, 48.dp, paint.onSoft, paint.soft) { app.send(Action.Toggle) }
                IconBtn(Ic.Next, "Next", pic = 26.dp, color = paint.onSoft, filled = true) { app.send(Action.Next) }
            }
            Box(Modifier.padding(12.dp, 0.dp, 12.dp, 7.dp).fillMaxWidth().height(4.dp).clip(CircleShape).background(paint.back)) {
                Box(Modifier.fillMaxHeight().fillMaxWidth(v.at).clip(CircleShape).background(paint.main))
            }
        }
        Row(part.fillMaxWidth().background(paint.card).then(if (flat) Modifier else Modifier.navigationBarsPadding()).padding(8.dp, 10.dp)) {
            pages.forEachIndexed { i, (ic, name) ->
                val on = i == chosen
                Column(
                    Modifier.weight(1f).clip(RoundedCornerShape(16.dp)).clickable(role = Role.Tab) { onPage(i) }.semantics { selected = on }.padding(vertical = 2.dp),
                    Arrangement.spacedBy(4.dp), Alignment.CenterHorizontally,
                ) {
                    Box(Modifier.size(64.dp, 32.dp).clip(CircleShape).background(if (on) paint.second else paint.card), Alignment.Center) { Pic(ic, 24.dp, if (on) paint.onSecond else paint.quiet) }
                    Words(name, 12.sp, if (on) FontWeight.Bold else FontWeight.Medium, if (on) paint.onBack else paint.quiet)
                }
            }
        }
    } else Lined(
        flat, modifier.navigationBarsPadding().padding(12.dp, 0.dp, 12.dp, 10.dp).fillMaxWidth()
            .shadow(16.dp, RoundedCornerShape(28.dp)).clip(RoundedCornerShape(28.dp)).background(paint.card),
    ) { part ->
        if (now != null) Row(
            part.clickable(onClickLabel = "Open now playing", onClick = onOpen).padding(10.dp, 8.dp, 6.dp, 6.dp),
            Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
        ) {
            Ring(v.at, 52.dp) { Cover(now.cover, 42.dp, CircleShape) }
            Column(Modifier.weight(1f)) {
                Words(now.title, 15.sp, FontWeight.SemiBold)
                Words(now.artist, 13.sp, color = paint.quiet)
            }
            IconBtn(if (v.isPlaying) Ic.Pause else Ic.Play, if (v.isPlaying) "Pause" else "Play", filled = true) { app.send(Action.Toggle) }
            IconBtn(Ic.Next, "Next", pic = 22.dp, filled = true) { app.send(Action.Next) }
        }
        Row(part.padding(8.dp, if (now == null || flat) 8.dp else 2.dp, 8.dp, 8.dp), Arrangement.spacedBy(4.dp)) {
            pages.forEachIndexed { i, (ic, name) ->
                val on = i == chosen
                val color = if (on) paint.onBack else paint.quiet
                Column(
                    Modifier.weight(1f).heightIn(min = 52.dp).clip(RoundedCornerShape(20.dp)).background(if (on) paint.high else paint.card)
                        .clickable(role = Role.Tab) { onPage(i) }.semantics { selected = on }.padding(vertical = 6.dp),
                    Arrangement.spacedBy(3.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
                ) {
                    Pic(ic, 22.dp, color)
                    Words(name, 12.sp, if (on) FontWeight.SemiBold else FontWeight.Medium, color)
                }
            }
        }
    }
}

// ── Now playing ──────────────────────────────────────────────────────────────

@Composable
fun PlayerPage(onClose: () -> Unit, onMenu: (Long) -> Unit, onUpNext: () -> Unit) {
    val app = app
    val player by app.player.collectAsStateWithLifecycle()
    val v = player ?: return
    val now = v.now ?: return LaunchedEffect(Unit) { onClose() }
    val close by rememberUpdatedState(onClose)
    val material = look.material
    val wave = if (material) null else asked(now.song) { it.wave(now.song, WAVE_BARS.toUInt()) }
    val queue by app.queue.collectAsStateWithLifecycle()
    val next = asked(queue) { it.upNext() }?.songs?.firstOrNull()?.title
    // Pulling the page down closes it.
    val pull = remember {
        object : NestedScrollConnection {
            var far = 0f
            override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset {
                far = if (available.y > 0) far + available.y else 0f
                return Offset.Zero
            }
            override suspend fun onPreFling(available: Velocity): Velocity {
                if (far > 300 || (far > 60 && available.y > 2000)) close()
                far = 0f
                return Velocity.Zero
            }
        }
    }
    Box(Modifier.fillMaxSize().background(paint.back).pointerInput(Unit) {}.nestedScroll(pull)) {
        if (!material && now.cover != null) Cover(
            now.cover, 64.dp, RoundedCornerShape(0.dp),
            Modifier.fillMaxWidth().height(460.dp).graphicsLayer { translationY = -80.dp.toPx() }.blur(70.dp, BlurredEdgeTreatment.Unbounded).alpha(if (look.dark) 0.5f else 0.3f),
        )
        val shape = RoundedCornerShape(if (material) 40.dp else 16.dp)
        BoxWithConstraints(Modifier.fillMaxSize().safeDrawingPadding()) {
            val (wide, high) = maxWidth to maxHeight
            if (wide > high) Row(Modifier.fillMaxSize(), verticalAlignment = Alignment.CenterVertically) {
                val cover = min(high - 48.dp, wide * 0.4f)
                Box(Modifier.padding(start = 24.dp)) { Cover(now.cover, cover, shape) }
                Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).heightIn(min = high), Arrangement.SpaceEvenly, Alignment.CenterHorizontally) {
                    Top(now, onClose, onMenu)
                    Controls(v, now, wave, next, onUpNext)
                }
            } else {
                // The cover takes what the rest leaves.
                val cover = min(wide - 48.dp, high - if (material) 450.dp else 436.dp).coerceIn(120.dp, 480.dp)
                Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).heightIn(min = high), Arrangement.SpaceBetween, Alignment.CenterHorizontally) {
                    Top(now, onClose, onMenu)
                    Cover(now.cover, cover, shape)
                    Controls(v, now, wave, next, onUpNext)
                }
            }
        }
    }
}

@Composable
private fun Top(now: Playing, onClose: () -> Unit, onMenu: (Long) -> Unit) {
    Row(Modifier.height(56.dp).padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        IconBtn(Ic.Down, "Close now playing", onClick = onClose)
        Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally) {
            if (now.album.isNotEmpty()) {
                Words("Album", 12.sp, color = paint.quiet)
                Words(now.album, 14.sp, FontWeight.SemiBold)
            }
        }
        IconBtn(Ic.More, "More for ${now.title}") { onMenu(now.song) }
    }
}

@Composable
private fun Controls(v: PlayerView, now: Playing, wave: ByteArray?, next: String?, onUpNext: () -> Unit) {
    val app = app
    val material = look.material
    Column(Modifier.padding(horizontal = 24.dp).fillMaxWidth()) {
        Words(now.title, if (material) 26.sp else 28.sp, FontWeight.SemiBold, modifier = Modifier.semantics { heading() })
        Words(now.artist, 16.sp, color = if (material) paint.quiet else paint.onBack)
        Gap(8.dp)
        Position(v, now, wave)
    }
    if (material) WideButtons(v) else RoundButtons(v)
    Stars(now.stars.toInt()) { app.send(Action.Stars(now.song, it.toUByte())) }
    Row(
        Modifier.padding(12.dp, 0.dp, 12.dp, 12.dp).fillMaxWidth().clip(RoundedCornerShape(24.dp)).background(paint.card)
            .clickable(role = Role.Button, onClick = onUpNext).heightIn(min = 60.dp).padding(horizontal = 18.dp),
        Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
    ) {
        Pic(Ic.UpNext, 22.dp)
        Column(Modifier.weight(1f)) {
            Words("Up next", 14.sp, FontWeight.SemiBold)
            Words(next ?: "Nothing", 13.sp, color = paint.quiet)
        }
        Pic(Ic.Right, 20.dp, paint.quiet)
    }
}

@Composable
private fun Position(v: PlayerView, now: Playing, wave: ByteArray?) {
    val app = app
    var dragged by remember(now.song) { mutableStateOf<Float?>(null) }
    val length = now.lengthMs.toLong()
    val shown = dragged?.let { (it * length).toLong().toULong() } ?: v.positionMs
    SeekBar(dragged ?: v.at, wave, v.isPlaying, "${clock(shown)} of ${clock(now.lengthMs)}", { dragged = it }) {
        app.send(Action.Seek((it * length).toLong().toULong()))
    }
    Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
        Words(clock(shown), 13.sp, color = paint.quiet)
        Words(now.format, 13.sp, color = paint.quiet)
        Words(clock(now.lengthMs), 13.sp, color = paint.quiet)
    }
}

@Composable
private fun ShuffleBtn(v: PlayerView) {
    val app = app
    IconBtn(Ic.Shuffle, "Shuffle", pic = 22.dp, color = if (v.shuffle) paint.main else paint.quiet, state = if (v.shuffle) "On" else "Off") { app.send(Action.ToggleShuffle) }
}

@Composable
private fun RepeatBtn(v: PlayerView) {
    val app = app
    val state = when (v.repeat) { Repeat.OFF -> "Off"; Repeat.ALL -> "All"; Repeat.ONE -> "This song" }
    IconBtn(if (v.repeat == Repeat.ONE) Ic.RepeatOne else Ic.Repeat, "Repeat", pic = 22.dp, color = if (v.repeat == Repeat.OFF) paint.quiet else paint.main, state = state) { app.send(Action.NextRepeat) }
}

@Composable
private fun RoundButtons(v: PlayerView) {
    val app = app
    Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
        ShuffleBtn(v)
        IconBtn(Ic.Previous, "Previous", size = 56.dp, pic = 28.dp, filled = true) { app.send(Action.Previous) }
        PlayButton(v.isPlaying, 76.dp, paint.onBack, paint.back) { app.send(Action.Toggle) }
        IconBtn(Ic.Next, "Next", size = 56.dp, pic = 28.dp, filled = true) { app.send(Action.Next) }
        RepeatBtn(v)
    }
}

@Composable
private fun WideButtons(v: PlayerView) {
    val app = app
    val side = RoundedCornerShape(28.dp)
    Column(Modifier.padding(horizontal = 24.dp)) {
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
            IconBtn(Ic.Previous, "Previous", size = 80.dp, pic = 32.dp, back = paint.second, color = paint.onSecond, shape = side) { app.send(Action.Previous) }
            val corner = if (v.isPlaying) 28.dp else 40.dp
            Box(
                Modifier.weight(1f).height(80.dp).clip(RoundedCornerShape(corner)).background(paint.main)
                    .clickable(role = Role.Button) { app.send(Action.Toggle) }.semantics { contentDescription = if (v.isPlaying) "Pause" else "Play" },
                Alignment.Center,
            ) { Pic(if (v.isPlaying) Ic.Pause else Ic.Play, 40.dp, paint.onMain) }
            IconBtn(Ic.Next, "Next", size = 80.dp, pic = 32.dp, back = paint.second, color = paint.onSecond, shape = side) { app.send(Action.Next) }
        }
        Row(Modifier.fillMaxWidth().padding(top = 4.dp), Arrangement.SpaceBetween) { ShuffleBtn(v); RepeatBtn(v) }
    }
}

// ── Up next ──────────────────────────────────────────────────────────────────

@Composable
fun UpNextPage(onBack: () -> Unit) {
    val app = app
    val queue by app.queue.collectAsStateWithLifecycle()
    val player by app.player.collectAsStateWithLifecycle()
    val answer = asked(queue) { it.upNext() }
    // A moved song stays where it was dropped until Rust has the new order.
    var songs by remember { mutableStateOf(answer?.songs.orEmpty()) }
    LaunchedEffect(answer) { answer?.let { songs = it.songs } }
    var held by remember { mutableIntStateOf(-1) }
    var far by remember { mutableFloatStateOf(0f) }
    val row = with(LocalDensity.current) { 64.dp.toPx() }
    val goal = if (held < 0) -1 else (held + (far / row).roundToInt()).coerceIn(0, songs.lastIndex)
    fun move(from: Int, to: Int) {
        if (from == to || from !in songs.indices || to !in songs.indices) return
        songs = songs.toMutableList().apply { add(to, removeAt(from)) }
        app.send(Action.MoveUpNext(from.toUInt(), to.toUInt()))
    }
    Column(Modifier.fillMaxSize().background(paint.back).pointerInput(Unit) {}.systemBarsPadding()) {
        BackBar("Up next", onBack) {
            if (songs.isNotEmpty()) Box(Modifier.clip(CircleShape).clickable(role = Role.Button) { app.send(Action.ClearUpNext) }.heightIn(min = 48.dp).padding(horizontal = 16.dp), Alignment.Center) {
                Words("Clear", 15.sp, FontWeight.SemiBold, paint.main)
            }
        }
        val v = player
        v?.now?.let { now ->
            val back = if (look.material) paint.soft else paint.card
            val color = if (look.material) paint.onSoft else paint.onBack
            Row(
                Modifier.padding(horizontal = 12.dp).fillMaxWidth().clip(RoundedCornerShape(24.dp)).background(back).padding(8.dp),
                Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
            ) {
                if (look.material) Cover(now.cover, 48.dp, coverShape) else Ring(v.at, 56.dp) { Cover(now.cover, 46.dp, CircleShape) }
                Column(Modifier.weight(1f)) {
                    Words(now.title, 16.sp, FontWeight.SemiBold, color)
                    Words(now.artist, 13.sp, color = color)
                }
                IconBtn(if (v.isPlaying) Ic.Pause else Ic.Play, if (v.isPlaying) "Pause" else "Play", color = color, filled = true) { app.send(Action.Toggle) }
                IconBtn(Ic.Next, "Next", color = color, filled = true) { app.send(Action.Next) }
            }
        }
        if (answer != null && songs.isEmpty()) Nothing("Nothing up next", "Add songs from their menu, with Play next or Add to queue.")
        else Words(answer?.about.orEmpty(), 14.sp, color = paint.quiet, modifier = Modifier.padding(20.dp, 16.dp, 20.dp, 6.dp))
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 16.dp)) {
            itemsIndexed(songs, key = { _, s -> s.entry }) { i, s ->
                val at by rememberUpdatedState(i)
                val shift = when {
                    held < 0 -> 0f
                    i == held -> far
                    i in (held + 1)..goal -> -row
                    i in goal until held -> row
                    else -> 0f
                }
                val moves = Modifier.semantics {
                    customActions = listOf(
                        CustomAccessibilityAction("Move up") { move(at, at - 1); true },
                        CustomAccessibilityAction("Move down") { move(at, at + 1); true },
                    )
                }
                SongRow(
                    s.title, s.about, s.cover,
                    moves.zIndex(if (i == held) 1f else 0f).graphicsLayer { translationY = shift }.height(64.dp), active = i == held, onClick = {},
                ) {
                    IconBtn(Ic.Close, "Remove ${s.title}", pic = 20.dp, color = paint.quiet) { app.send(Action.Unqueue(s.entry)) }
                    Box(
                        Modifier.size(48.dp).pointerInput(s.entry) {
                            detectDragGestures(
                                onDragStart = { held = at; far = 0f },
                                onDragEnd = { val (from, to) = held to (held + (far / row).roundToInt()).coerceIn(0, songs.lastIndex); held = -1; far = 0f; move(from, to) },
                                onDragCancel = { held = -1; far = 0f },
                            ) { change, by -> change.consume(); far += by.y }
                        }.semantics { contentDescription = "Drag to move ${s.title}" },
                        Alignment.Center,
                    ) { Pic(Ic.Grip, 20.dp, paint.quiet) }
                }
            }
        }
    }
}

// ── A song's menu ────────────────────────────────────────────────────────────

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SongSheet(song: Long, onList: (Group) -> Unit, onClose: () -> Unit) {
    val app = app
    val changes by app.changes.collectAsStateWithLifecycle()
    val menu = asked(song, changes) { it.menu(song) } ?: return
    val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    fun close(then: () -> Unit = {}) { scope.launch { sheet.hide(); onClose(); then() } }
    ModalBottomSheet(onClose, sheetState = sheet, containerColor = paint.card, contentColor = paint.onBack) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 12.dp)) {
            Row(Modifier.padding(horizontal = 20.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                Cover(menu.cover, 56.dp, coverShape)
                Column(Modifier.weight(1f)) {
                    Words(menu.title, 18.sp, FontWeight.SemiBold, lines = 2)
                    Words(menu.about, 14.sp, color = paint.quiet)
                }
            }
            Box(Modifier.fillMaxWidth().padding(vertical = 6.dp), Alignment.Center) { Stars(menu.stars.toInt()) { app.send(Action.Stars(menu.id, it.toUByte())) } }
            Row(Modifier.padding(horizontal = 16.dp), Arrangement.spacedBy(8.dp)) {
                Quick(Ic.Play, "Play now", Modifier.weight(1f)) { close { app.send(Action.PlaySong(menu.id)) } }
                Quick(Ic.UpNext, "Play next", Modifier.weight(1f)) { close { app.send(Action.PlayNext(menu.id)) } }
                Quick(Ic.Queue, "Add to queue", Modifier.weight(1f)) { close { app.send(Action.AddToQueue(menu.id)) } }
            }
            Gap(8.dp)
            menu.album?.let { a -> Line(Ic.Album, "Go to album", a) { close { onList(Group.Album(a)) } } }
            menu.artists.forEach { a -> Line(Ic.Artist, "Go to artist", a) { close { onList(Group.Artist(a)) } } }
        }
    }
}

@Composable
private fun Quick(ic: Ic, text: String, modifier: Modifier, onClick: () -> Unit) {
    Column(
        modifier.heightIn(min = 72.dp).clip(RoundedCornerShape(if (look.material) 20.dp else 16.dp)).background(paint.second)
            .clickable(role = Role.Button, onClick = onClick).padding(4.dp, 10.dp),
        Arrangement.spacedBy(6.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
    ) {
        Pic(ic, 22.dp, paint.onSecond)
        Words(text, 13.sp, FontWeight.Medium, paint.onSecond)
    }
}

@Composable
private fun Line(ic: Ic, text: String, about: String, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onClick).heightIn(min = 56.dp).padding(horizontal = 20.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
        Pic(ic, 22.dp, paint.quiet)
        Words(text, 16.sp, FontWeight.Medium)
        Words(about, 14.sp, color = paint.quiet, modifier = Modifier.weight(1f))
    }
}
