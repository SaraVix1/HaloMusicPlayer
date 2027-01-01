package com.saravix.halo.ui

import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.BlurredEdgeTreatment
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.min
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.Fact
import uniffi.halo_ffi.Group
import uniffi.halo_ffi.MainPage
import uniffi.halo_ffi.PlayerView
import uniffi.halo_ffi.Playing
import uniffi.halo_ffi.Repeat
import uniffi.halo_ffi.Tab
import uniffi.halo_ffi.clock
import uniffi.halo_ffi.clockOf

private val PlayerView.at get() = now?.lengthMs?.takeIf { it > 0uL }?.let { (positionMs.toFloat() / it.toFloat()).coerceIn(0f, 1f) } ?: 0f

// ── The bar at the bottom ────────────────────────────────────────────────────

/** Side by side, or one below the other; each part takes the modifier it is given. */
@Composable
private fun Lined(row: Boolean, modifier: Modifier, parts: @Composable (Modifier) -> Unit) {
    if (row) Row(modifier, verticalAlignment = Alignment.CenterVertically) { parts(Modifier.weight(1f)) }
    else Column(modifier) { parts(Modifier) }
}

private val MainPage.pic get() = when (this) {
    MainPage.HOME -> Ic.Home
    MainPage.LIBRARY -> Ic.Library
    MainPage.PLAYLISTS -> Ic.Playlists
    MainPage.SEARCH -> Ic.Search
}

/** The playing song and the main pages ([pages]: not beside a [SideBar]): one floating bar in Modern, Android's own shape in Material 3. */
@Composable
fun Dock(chosen: MainPage, onPage: (MainPage) -> Unit, onOpen: () -> Unit, modifier: Modifier, pages: Boolean = true) {
    val app = app
    val player by app.player.collectAsStateWithLifecycle()
    val v = player
    val now = v?.now
    // Sideways there is little height: all in one row.
    val flat = lowScreen
    if (now == null && !pages) return
    if (look.material) Lined(flat, modifier.fillMaxWidth().then(if (flat) Modifier.background(paint.card).navigationBarsPadding() else if (!pages) Modifier.navigationBarsPadding() else Modifier)) { part ->
        if (now != null) Column(
            part.padding(horizontal = 8.dp).padding(bottom = if (flat) 0.dp else 8.dp).fillMaxWidth().clip(RoundedCornerShape(20.dp)).background(paint.soft).clickable(onClickLabel = say.openPlayer, onClick = onOpen),
        ) {
            Row(Modifier.padding(8.dp, 8.dp, 6.dp, 6.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Cover(now.cover, 44.dp, RoundedCornerShape(12.dp))
                Column(Modifier.weight(1f)) {
                    Words(now.title, capped(15.sp, 1.5f), FontWeight.SemiBold, paint.onSoft, tight = true)
                    Words(now.artist, capped(13.sp, 1.5f), color = paint.onSoft, tight = true)
                }
                PlayButton(v.isPlaying, 48.dp, paint.onSoft, paint.soft) { app.send(Action.Toggle) }
                IconBtn(Ic.Next, say.next, pic = 26.dp, color = paint.onSoft, filled = true) { app.send(Action.Next) }
            }
            Box(Modifier.padding(12.dp, 0.dp, 12.dp, 7.dp).fillMaxWidth().height(4.dp).clip(CircleShape).background(paint.back)) {
                Box(Modifier.fillMaxHeight().fillMaxWidth(v.at).clip(CircleShape).background(paint.main))
            }
        }
        if (pages) Row(part.fillMaxWidth().background(paint.card).then(if (flat) Modifier else Modifier.navigationBarsPadding()).padding(8.dp, 10.dp)) {
            pick.pages.forEach { (page, name) -> PageBtn(page.pic, name, page == chosen, Modifier.weight(1f)) { onPage(page) } }
        } else Gap(8.dp)
    } else Lined(
        flat, modifier.navigationBarsPadding().padding(12.dp, 0.dp, 12.dp, 10.dp).fillMaxWidth()
            .shadow(16.dp, RoundedCornerShape(28.dp)).clip(RoundedCornerShape(28.dp)).background(paint.card),
    ) { part ->
        if (now != null) Row(
            part.clickable(onClickLabel = say.openPlayer, onClick = onOpen).padding(10.dp, 8.dp, 6.dp, 6.dp),
            Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
        ) {
            Ring(v.at, 52.dp) { Cover(now.cover, 42.dp, CircleShape) }
            Column(Modifier.weight(1f)) {
                Words(now.title, capped(15.sp, 1.5f), FontWeight.SemiBold, tight = true)
                Words(now.artist, capped(13.sp, 1.5f), color = paint.quiet, tight = true)
            }
            IconBtn(if (v.isPlaying) Ic.Pause else Ic.Play, if (v.isPlaying) say.pause else say.play, filled = true) { app.send(Action.Toggle) }
            IconBtn(Ic.Next, say.next, pic = 22.dp, filled = true) { app.send(Action.Next) }
        }
        if (pages) Row(part.padding(8.dp, if (now == null || flat) 8.dp else 2.dp, 8.dp, 8.dp), Arrangement.spacedBy(4.dp)) {
            pick.pages.forEach { (page, name) -> PageBtn(page.pic, name, page == chosen, Modifier.weight(1f)) { onPage(page) } }
        } else Gap(2.dp)
    }
}

/** A main page's button: its picture above its name. */
@Composable
private fun PageBtn(ic: Ic, name: String, on: Boolean, modifier: Modifier, size: TextUnit = capped(12.sp, 1.3f), onClick: () -> Unit) {
    if (look.material) Column(
        modifier.clip(RoundedCornerShape(16.dp)).clickable(role = Role.Tab, onClick = onClick).semantics { selected = on }.padding(vertical = 2.dp),
        Arrangement.spacedBy(4.dp), Alignment.CenterHorizontally,
    ) {
        Box(Modifier.size(64.dp, 32.dp).clip(CircleShape).background(if (on) paint.second else Color.Transparent), Alignment.Center) { Pic(ic, 24.dp, if (on) paint.onSecond else paint.quiet) }
        Words(name, size, if (on) FontWeight.Bold else FontWeight.Medium, if (on) paint.onBack else paint.quiet, tight = true)
    } else {
        val color = if (on) paint.onBack else paint.quiet
        Column(
            modifier.heightIn(min = 52.dp).clip(RoundedCornerShape(20.dp)).background(if (on) paint.high else paint.card)
                .clickable(role = Role.Tab, onClick = onClick).semantics { selected = on }.padding(vertical = 6.dp),
            Arrangement.spacedBy(3.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
        ) {
            Pic(ic, 22.dp, color)
            Words(name, size, if (on) FontWeight.SemiBold else FontWeight.Medium, color, tight = true)
        }
    }
}

// ── Tablets ──────────────────────────────────────────────────────────────────

/** Room for the names beside the pictures (Modern). */
private val roomy: Boolean @Composable get() = !look.material && LocalConfiguration.current.screenWidthDp >= 1200

/** With the gap around it. */
val barWidth: Dp @Composable get() = if (look.material) 96.dp else if (roomy) 216.dp else 108.dp

/** The main pages and the settings, on a tablet's left. [chosen]: null in the settings. */
@Composable
fun SideBar(chosen: MainPage?, onPage: (MainPage) -> Unit, onSettings: () -> Unit, modifier: Modifier) {
    val items: List<Triple<Ic, String, Pair<Boolean, () -> Unit>>> = pick.pages.map { (page, name) -> Triple(page.pic, name, (page == chosen) to { onPage(page) }) } +
        Triple(Ic.Settings, say.settings, (chosen == null) to onSettings)
    val shaped = if (look.material) Modifier.padding(8.dp, 40.dp, 8.dp, 0.dp)
    else Modifier.padding(16.dp, 16.dp, 0.dp, 16.dp).fillMaxHeight().clip(RoundedCornerShape(24.dp)).background(paint.card)
    Column(
        modifier.systemBarsPadding().width(barWidth).then(shaped).verticalScroll(rememberScrollState()).padding(if (look.material) 0.dp else 12.dp, if (look.material) 0.dp else 16.dp),
        Arrangement.spacedBy(if (look.material) 12.dp else 4.dp),
    ) {
        items.forEach { (ic, name, does) ->
            val (on, open) = does
            if (!roomy) PageBtn(ic, name, on, Modifier.fillMaxWidth(), capped(12.sp, 1.25f), open)
            else Row(
                Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(RoundedCornerShape(12.dp)).background(if (on) paint.high else paint.card)
                    .clickable(role = Role.Tab, onClick = open).semantics { selected = on }.padding(horizontal = 14.dp),
                Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
            ) {
                val color = if (on) paint.onBack else paint.quiet
                Pic(ic, 22.dp, color)
                Words(name, 15.sp, if (on) FontWeight.SemiBold else FontWeight.Medium, color)
            }
        }
    }
}

/** With the gap around it. */
val sideWidth: Dp @Composable get() = if (LocalConfiguration.current.screenWidthDp >= 1200) 364.dp else 332.dp

/** What plays, on a tablet's right: instead of its page, "Up next" and the lyrics. [onLyrics]: to search other lyrics (1) or edit them (2). */
@Composable
fun SidePlayer(tab: Int, onTab: (Int) -> Unit, go: Go, onLyrics: (Int) -> Unit, modifier: Modifier) {
    val app = app
    val player by app.player.collectAsStateWithLifecycle()
    val v = player ?: return
    val now = v.now ?: return
    val material = look.material
    BoxWithConstraints(
        modifier.systemBarsPadding().width(sideWidth).padding(0.dp, 16.dp, 16.dp, 16.dp).fillMaxHeight().clip(RoundedCornerShape(if (material) 28.dp else 24.dp)).background(paint.card),
    ) {
        // The cover takes what the rest leaves, as long as it is worth it; lyrics need it more.
        val side = min(maxWidth - 48.dp, maxHeight - 480.dp)
        val large = side >= 140.dp && (tab == 0 || maxHeight >= 900.dp)
        Column(Modifier.padding(top = if (large) 24.dp else 16.dp).fillMaxSize()) {
            Column(Modifier.padding(horizontal = 24.dp)) {
                if (large) Cover(now.cover, side, RoundedCornerShape(if (material) 28.dp else 12.dp), Modifier.align(Alignment.CenterHorizontally).size(side))
                Row(Modifier.padding(top = if (large) 12.dp else 0.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                    if (!large) Cover(now.cover, 64.dp, coverShape)
                    Column(Modifier.weight(1f)) {
                        Words(now.title, if (large) 22.sp else 18.sp, FontWeight.SemiBold, modifier = Modifier.semantics { heading() })
                        Words(now.artist, 15.sp, color = paint.quiet)
                    }
                    Row { HeartOnly(now.song); IconBtn(Ic.More, now.more) { go.menu(now.song) } }
                }
                Gap(6.dp)
                Position(v, now)
                Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
                    ShuffleBtn(v)
                    IconBtn(Ic.Previous, say.previous, pic = 26.dp, filled = true) { app.send(Action.Previous) }
                    PlayButton(v.isPlaying, 64.dp, if (material) paint.main else paint.onBack, if (material) paint.onMain else paint.back) { app.send(Action.Toggle) }
                    IconBtn(Ic.Next, say.next, pic = 26.dp, filled = true) { app.send(Action.Next) }
                    RepeatBtn(v)
                }
            }
            Row(Modifier.padding(end = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f)) { Chips(listOf(say.upNext, say.lyrics), tab, onPick = onTab) }
                SleepLeft()
                if (tab == 1) {
                    IconBtn(Ic.Search, say.searchLyrics, pic = 20.dp, color = paint.quiet) { onLyrics(1) }
                    IconBtn(Ic.Edit, say.editLyrics, pic = 20.dp, color = paint.quiet) { onLyrics(2) }
                }
            }
            if (tab == 0) UpNext { some, about ->
                Row(Modifier.padding(24.dp, 0.dp, 12.dp, 0.dp).heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                    Words(if (some) about else "", 13.sp, color = paint.quiet, modifier = Modifier.weight(1f))
                    if (some) ClearBtn()
                }
            } else {
                Gap(6.dp)
                Reading(now.song, go::lyricSettings, beside = true)
            }
        }
    }
}

// ── Now playing ──────────────────────────────────────────────────────────────

@Composable
fun PlayerPage(onClose: () -> Unit, onMenu: (Long) -> Unit, onUpNext: () -> Unit, onSleep: () -> Unit, onLyrics: () -> Unit) {
    val app = app
    val player by app.player.collectAsStateWithLifecycle()
    val v = player ?: return
    // (Between two songs there can be none for an instant.)
    val now = v.now ?: return LaunchedEffect(Unit) { delay(700); onClose() }
    val close by rememberUpdatedState(onClose)
    val material = look.material
    val queue by app.queue.collectAsStateWithLifecycle()
    val next = asked(queue) { it.upNext() }?.first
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
    Box(Modifier.fillMaxSize().background(paint.back).pointerInput(Unit) {}.page(say.playingNow).nestedScroll(pull)) {
        // (Text stays readable over the whitest or blackest cover; sideways, grey text is over it too.)
        val glow = if (LocalConfiguration.current.run { screenWidthDp > screenHeightDp }) 0.15f else if (look.dark) 0.4f else 0.3f
        if (!material && now.cover != null) Cover(
            now.cover, 64.dp, RoundedCornerShape(0.dp),
            Modifier.fillMaxWidth().height(460.dp).graphicsLayer { translationY = -80.dp.toPx() }.blur(70.dp, BlurredEdgeTreatment.Unbounded).alpha(glow),
        )
        val shape = RoundedCornerShape(if (material) 40.dp else 16.dp)
        BoxWithConstraints(Modifier.fillMaxSize().safeDrawingPadding()) {
            val (wide, high) = maxWidth to maxHeight
            if (wide > high) Row(Modifier.fillMaxSize(), verticalAlignment = Alignment.CenterVertically) {
                val cover = min(high - 48.dp, wide * 0.4f)
                Box(Modifier.padding(start = 24.dp)) { Cover(now.cover, cover, shape) }
                Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).heightIn(min = high), Arrangement.SpaceEvenly, Alignment.CenterHorizontally) {
                    Top(now, onClose, onMenu)
                    Controls(v, now, next, onUpNext, onSleep, onLyrics)
                }
            } else {
                // The cover takes what the rest leaves.
                val cover = min(wide - 48.dp, high - if (material) 450.dp else 436.dp).coerceIn(120.dp, 480.dp)
                Column(
                    Modifier.align(Alignment.TopCenter).widthIn(max = 600.dp).fillMaxSize().verticalScroll(rememberScrollState()).heightIn(min = high),
                    Arrangement.SpaceBetween, Alignment.CenterHorizontally,
                ) {
                    Top(now, onClose, onMenu)
                    Cover(now.cover, cover, shape)
                    Controls(v, now, next, onUpNext, onSleep, onLyrics)
                }
            }
        }
    }
}

@Composable
private fun Top(now: Playing, onClose: () -> Unit, onMenu: (Long) -> Unit) {
    Row(Modifier.heightIn(min = 56.dp).padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        IconBtn(Ic.Down, say.closePlayer, onClick = onClose)
        Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally) {
            if (now.album.isNotEmpty()) {
                Words(say.album, 12.sp)
                Words(now.album, 14.sp, FontWeight.SemiBold, align = TextAlign.Center)
            }
        }
        IconBtn(Ic.More, now.more) { onMenu(now.song) }
    }
}

@Composable
private fun Controls(v: PlayerView, now: Playing, next: String?, onUpNext: () -> Unit, onSleep: () -> Unit, onLyrics: () -> Unit) {
    val app = app
    val material = look.material
    Column(Modifier.padding(horizontal = 24.dp).fillMaxWidth()) {
        Words(now.title, if (material) 26.sp else 28.sp, FontWeight.SemiBold, modifier = Modifier.semantics { heading() })
        Words(now.artist, 16.sp, color = if (material) paint.quiet else paint.onBack)
        Gap(8.dp)
        Position(v, now)
    }
    if (material) WideButtons(v) else RoundButtons(v)
    Row(verticalAlignment = Alignment.CenterVertically) {
        HeartBtn(now.song)
        Stars(now.stars.toInt()) { app.send(Action.Stars(now.song, it.toUByte())) }
        SleepBtn(onSleep)
    }
    Row(Modifier.padding(12.dp, 0.dp, 12.dp, 12.dp).fillMaxWidth().height(IntrinsicSize.Min), Arrangement.spacedBy(8.dp)) {
        val part = Modifier.clip(RoundedCornerShape(24.dp)).background(paint.card)
        Row(
            part.clickable(role = Role.Button, onClick = onLyrics).fillMaxHeight().heightIn(min = 60.dp).padding(horizontal = 18.dp),
            Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
        ) {
            Pic(Ic.Lyrics, 22.dp)
            Words(say.lyrics, 14.sp, FontWeight.SemiBold)
        }
        Row(
            part.weight(1f).clickable(role = Role.Button, onClick = onUpNext).heightIn(min = 60.dp).padding(horizontal = 18.dp),
            Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
        ) {
            Pic(Ic.UpNext, 22.dp)
            Column(Modifier.weight(1f)) {
                Words(say.upNext, 14.sp, FontWeight.SemiBold)
                Words(next.orEmpty(), 13.sp, color = paint.quiet)
            }
        }
    }
}

@Composable
private fun Position(v: PlayerView, now: Playing) {
    val app = app
    val density = LocalDensity.current
    var bars by remember { mutableIntStateOf(0) }
    val wave = if (look.material || bars == 0) null else asked(now.song, bars) { it.wave(now.song, bars.toUInt()) }
    var dragged by remember(now.song) { mutableStateOf<Float?>(null) }
    val length = now.lengthMs.toLong()
    val shown = dragged?.let { (it * length).toLong().toULong() } ?: v.positionMs
    Box(Modifier.onSizeChanged { bars = density.waveBars(it.width) }) {
        SeekBar(dragged ?: v.at, wave, v.isPlaying, clockOf(shown, now.lengthMs), onDrag = { dragged = it }) {
            app.send(Action.Seek((it * length).toLong().toULong()))
        }
    }
    // Both times as wide as the longest can get: what is between them stands still while the seconds run.
    val all = clock(now.lengthMs)
    val widest = rememberTextMeasurer().measure(all.replace(Regex("\\d"), "0"), TextStyle(fontSize = 13.sp, fontFamily = face, letterSpacing = 0.sp)).size.width
    val side = Modifier.width(with(density) { widest.toDp() } + 2.dp)
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        Words(clock(shown), 13.sp, color = paint.quiet, modifier = side, tight = true)
        Words(now.format, capped(11.sp, 1.3f), color = paint.quiet, modifier = Modifier.weight(1f), align = TextAlign.Center)
        Words(all, 13.sp, color = paint.quiet, modifier = side, align = TextAlign.End, tight = true)
    }
}

@Composable
private fun ShuffleBtn(v: PlayerView) {
    val app = app
    IconBtn(Ic.Shuffle, say.shuffle, pic = 22.dp, color = if (v.shuffle) paint.main else paint.quiet, state = if (v.shuffle) say.on else say.off) { app.send(Action.ToggleShuffle) }
}

@Composable
private fun RepeatBtn(v: PlayerView) {
    val app = app
    IconBtn(if (v.repeat == Repeat.ONE) Ic.RepeatOne else Ic.Repeat, say.repeat, pic = 22.dp, color = if (v.repeat == Repeat.OFF) paint.quiet else paint.main, state = v.repeatText) { app.send(Action.NextRepeat) }
}

@Composable
private fun RoundButtons(v: PlayerView) {
    val app = app
    Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
        ShuffleBtn(v)
        IconBtn(Ic.Previous, say.previous, size = 56.dp, pic = 28.dp, filled = true) { app.send(Action.Previous) }
        PlayButton(v.isPlaying, 76.dp, paint.onBack, paint.back) { app.send(Action.Toggle) }
        IconBtn(Ic.Next, say.next, size = 56.dp, pic = 28.dp, filled = true) { app.send(Action.Next) }
        RepeatBtn(v)
    }
}

@Composable
private fun WideButtons(v: PlayerView) {
    val app = app
    val side = RoundedCornerShape(28.dp)
    Column(Modifier.padding(horizontal = 24.dp)) {
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
            IconBtn(Ic.Previous, say.previous, size = 80.dp, pic = 32.dp, back = paint.second, color = paint.onSecond, shape = side) { app.send(Action.Previous) }
            val corner = if (v.isPlaying) 28.dp else 40.dp
            Box(
                Modifier.weight(1f).height(80.dp).clip(RoundedCornerShape(corner)).background(paint.main)
                    .clickable(role = Role.Button) { app.send(Action.Toggle) }.semantics { contentDescription = if (v.isPlaying) say.pause else say.play },
                Alignment.Center,
            ) { Pic(if (v.isPlaying) Ic.Pause else Ic.Play, 40.dp, paint.onMain) }
            IconBtn(Ic.Next, say.next, size = 80.dp, pic = 32.dp, back = paint.second, color = paint.onSecond, shape = side) { app.send(Action.Next) }
        }
        Row(Modifier.fillMaxWidth().padding(top = 4.dp), Arrangement.SpaceBetween) { ShuffleBtn(v); RepeatBtn(v) }
    }
}

// ── Up next ──────────────────────────────────────────────────────────────────

@Composable
fun UpNextPage(onBack: () -> Unit) {
    val app = app
    val player by app.player.collectAsStateWithLifecycle()
    Column(Modifier.fillMaxSize().background(paint.back).pointerInput(Unit) {}.page(say.upNext).systemBarsPadding()) {
        UpNext { some, about ->
            BackBar(say.upNext, onBack) { if (some) ClearBtn() }
            val v = player
            v?.now?.let { NowStrip(v, it) }
            if (some) Words(about, 14.sp, color = paint.quiet, modifier = Modifier.padding(20.dp, 16.dp, 20.dp, 6.dp))
        }
    }
}

@Composable
private fun ClearBtn() {
    val app = app
    Box(Modifier.clip(CircleShape).clickable(role = Role.Button) { app.send(Action.ClearUpNext) }.heightIn(min = 48.dp).padding(horizontal = 16.dp), Alignment.Center) {
        Words(say.clear, 15.sp, FontWeight.SemiBold, paint.main)
    }
}

/** [top]: what stands above the songs; it is told whether there are some, and how many. */
@Composable
private fun UpNext(top: @Composable (Boolean, String) -> Unit) {
    val app = app
    val queue by app.queue.collectAsStateWithLifecycle()
    val answer = asked(queue) { it.upNext() }
    val moving = moving(answer?.songs) { it.entry }
    val songs = moving.rows
    fun move(from: Int, to: Int) = app.send(Action.MoveUpNext(from.toUInt(), to.toUInt()))
    top(songs.isNotEmpty(), answer?.about.orEmpty())
    if (answer != null && songs.isEmpty()) return Nothing(say.noUpNext, say.noUpNextAbout)
    LazyColumn(Modifier.fillMaxSize(), moving.list, PaddingValues(bottom = 16.dp)) {
        itemsIndexed(songs, key = { _, s -> s.entry }) { i, s ->
            SongRow(s.title, s.about, s.cover, movable(moving, i, ::move), active = i == moving.held, onClick = {}) {
                IconBtn(Ic.Close, s.remove, pic = 20.dp, color = paint.quiet) { app.send(Action.Unqueue(s.entry)) }
                Grip(moving, i, s.drag, ::move)
            }
        }
    }
}

/** The playing song, on the pages about it. */
@Composable
fun NowStrip(v: PlayerView, now: Playing) {
    val app = app
    Strip(now.cover, now.title, now.artist, v.at) { color ->
        IconBtn(if (v.isPlaying) Ic.Pause else Ic.Play, if (v.isPlaying) say.pause else say.play, color = color, filled = true) { app.send(Action.Toggle) }
        IconBtn(Ic.Next, say.next, color = color, filled = true) { app.send(Action.Next) }
    }
}

@Composable
fun Strip(cover: String?, title: String, about: String, at: Float?, end: @Composable RowScope.(Color) -> Unit) {
    val color = if (look.material) paint.onSoft else paint.onBack
    Row(
        Modifier.padding(horizontal = 12.dp).fillMaxWidth().clip(RoundedCornerShape(24.dp)).background(if (look.material) paint.soft else paint.card).padding(8.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        if (look.material || at == null) Cover(cover, 48.dp, coverShape) else Ring(at, 56.dp) { Cover(cover, 46.dp, CircleShape) }
        Column(Modifier.weight(1f)) {
            Words(title, capped(16.sp, 1.5f), FontWeight.SemiBold, color)
            Words(about, capped(13.sp, 1.5f), color = color)
        }
        end(color)
    }
}

// ── A song's menu ────────────────────────────────────────────────────────────

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SongSheet(song: Long, row: Long?, go: Go, onClose: () -> Unit) {
    val app = app
    val changes by app.changes.collectAsStateWithLifecycle()
    val player by app.player.collectAsStateWithLifecycle()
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
                Quick(Ic.UpNext, say.playNext, Modifier.weight(1f)) { close { app.send(Action.PlayNext(menu.id)) } }
                Quick(Ic.Queue, say.addToQueue, Modifier.weight(1f)) { close { app.send(Action.AddToQueue(menu.id)) } }
                Quick(Ic.Plus, say.playlist, Modifier.weight(1f)) { close { go.addTo(listOf(menu.id)) } }
            }
            Gap(8.dp)
            Line(Ic.Play, say.playNow, "") { close { app.send(Action.PlaySong(menu.id)) } }
            Line(Ic.Lyrics, say.lyrics, "") { close { go.lyrics(menu.id) } }
            menu.album?.let { a -> Line(Ic.Album, say.goToAlbum, a) { close { go.list(Group.Album(a)) } } }
            menu.artists.forEach { a -> Line(Ic.Artist, say.goToArtist, a) { close { go.list(Group.Artist(a)) } } }
            // About all that plays, but looked for here.
            if (player?.now?.song == menu.id) {
                Line(Ic.Sound, say.sound, "") { close { go.sound() } }
                Line(Ic.Moon, say.sleepTimer, "") { close { go.sleep() } }
            }
            if (menu.editable) Line(Ic.Edit, say.editTags, "") { close { go.tags(menu.id) } }
            Line(Ic.Info, say.details, "") { close { go.details(menu.id) } }
            if (row != null) Line(Ic.Close, say.removeFromPlaylist, "") { close { app.send(Action.RemoveFromPlaylist(listOf(row))) } }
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
        Words(text, capped(13.sp, 1.5f), FontWeight.Medium, paint.onSecond, align = TextAlign.Center)
    }
}

@Composable
fun Line(ic: Ic, text: String, about: String, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onClick).heightIn(min = 56.dp).padding(horizontal = 20.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
        Pic(ic, 22.dp, paint.quiet)
        if (largeText) Column(Modifier.weight(1f).padding(vertical = 6.dp)) {
            Words(text, 16.sp, FontWeight.Medium)
            if (about.isNotEmpty()) Words(about, 14.sp, color = paint.quiet)
        } else {
            Words(text, 16.sp, FontWeight.Medium)
            Words(about, 14.sp, color = paint.quiet, modifier = Modifier.weight(1f))
        }
    }
}

/** What Halo knows about a song and its file. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DetailsSheet(song: Long, onClose: () -> Unit) {
    val d = asked(song) { it.details(song) } ?: return
    ModalBottomSheet(onClose, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = paint.card, contentColor = paint.onBack) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(20.dp, 0.dp, 20.dp, 20.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
                Cover(d.cover, 56.dp, coverShape)
                Column(Modifier.weight(1f)) {
                    Words(d.title, 18.sp, FontWeight.SemiBold, lines = 2)
                    Words(d.about, 14.sp, color = paint.quiet)
                }
            }
            SelectionContainer {
                Column {
                    Facts(say.detailsTags, d.tags)
                    d.problem?.let { Words(it, 14.sp, color = paint.error, lines = 4) }
                    Facts(say.detailsFile, d.file)
                }
            }
        }
    }
}

@Composable
private fun Facts(title: String, facts: List<Fact>) {
    if (facts.isEmpty()) return
    Words(title, 16.sp, FontWeight.SemiBold, modifier = Modifier.padding(top = 20.dp, bottom = 6.dp).semantics { heading() })
    facts.forEach { (name, value) ->
        Row(Modifier.fillMaxWidth().padding(vertical = 5.dp).semantics(mergeDescendants = true) {}, Arrangement.spacedBy(12.dp)) {
            Words(name, 14.sp, color = paint.quiet, modifier = Modifier.weight(0.36f), lines = 2)
            Words(value, 14.sp, modifier = Modifier.weight(0.64f), lines = 20)
        }
    }
}
