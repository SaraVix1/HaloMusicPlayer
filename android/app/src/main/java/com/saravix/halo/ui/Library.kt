package com.saravix.halo.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.util.lerp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlin.math.ceil
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.Group
import uniffi.halo_ffi.Place
import uniffi.halo_ffi.SortView
import uniffi.halo_ffi.Tab

@Composable
fun LibraryPage(go: Go, room: PaddingValues, song: Long?) {
    val app = app
    val changes by app.changes.collectAsStateWithLifecycle()
    val all = asked(changes) { it.libraryTabs() } ?: return
    val tabs = all.tabs.filter { it.shown }
    var at by rememberSaveable { mutableStateOf(all.open) }
    val pager = key(tabs.joinToString { it.tab.name }) { rememberPagerState(tabs.indexOfFirst { it.tab == at }.coerceAtLeast(0)) { tabs.size } }
    LaunchedEffect(pager) {
        snapshotFlow { pager.settledPage }.collect { page ->
            val tab = tabs.getOrNull(page)?.tab ?: return@collect
            if (tab != at) { at = tab; app.send(Action.OpenTab(tab)) }
        }
    }
    val scope = rememberCoroutineScope()

    var searching by rememberSaveable { mutableStateOf(false) }
    var text by rememberSaveable { mutableStateOf("") }
    // Not on every letter.
    var settled by rememberSaveable { mutableStateOf("") }
    LaunchedEffect(text) { if (text.isNotEmpty()) delay(pick.typingPauseMs.toLong()); settled = text }
    BackHandler(searching) { searching = false; text = "" }

    val shrink = rememberSaveable(saver = Shrink.saver) { Shrink(0f) }
    Column(Modifier.padding(top = room.calculateTopPadding())) {
        val picking = picking
        Box {
            if (searching) {
                val asked = remember { FocusRequester() }
                val name = tabs.getOrNull(pager.targetPage)?.search.orEmpty()
                // (Not again when coming back to the page with something typed.)
                LaunchedEffect(Unit) { if (text.isEmpty()) asked.requestFocus() }
                Row(Modifier.padding(4.dp, 4.dp, 16.dp, 4.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
                    IconBtn(Ic.Back, say.closeSearch) { searching = false; text = "" }
                    SearchField(text, name, name, asked, Modifier.weight(1f)) { text = it }
                }
            } else ShrinkingTitle(say.library, shrink) {
                IconBtn(Ic.Search, tabs.getOrNull(pager.targetPage)?.search.orEmpty()) { searching = true }
                if (space == Space.Phone) IconBtn(Ic.Settings, say.settings, onClick = go::settings)
            }
            if (picking.on) PickBar(Modifier.matchParentSize())
        }
        Chips(tabs.map { it.name }, pager.targetPage, end = { IconBtn(Ic.Edit, say.libraryTabs, pic = 20.dp, color = paint.quiet, onClick = go::tabs) }) {
            picking.end()
            scope.launch { pager.animateScrollToPage(it) }
        }
        // Above the bar, or the keyboard.
        val keys = WindowInsets.ime.asPaddingValues().calculateBottomPadding()
        val below = PaddingValues(bottom = maxOf(room.calculateBottomPadding(), keys))
        HorizontalPager(
            pager, Modifier.weight(1f).then(if (searching) Modifier else Modifier.nestedScroll(shrink.scroll)),
            key = { tabs.getOrNull(it)?.tab ?: it }, verticalAlignment = Alignment.Top, userScrollEnabled = !picking.on,
        ) { page ->
            when (val tab = tabs.getOrNull(page)?.tab) {
                null -> {}
                Tab.SONGS -> Songs(settled, go, below, song)
                Tab.GENRES, Tab.YEARS -> Rows(tab, settled, go, below)
                else -> Tiles(tab, settled, go, below)
            }
        }
    }
}

// ── The title ────────────────────────────────────────────────────────────────

/** How much smaller the title is, in pixels: the list's first movement goes into it. */
private class Shrink(start: Float) {
    var far by mutableFloatStateOf(start)
    var most = Float.MAX_VALUE
    val scroll = object : NestedScrollConnection {
        override fun onPreScroll(available: Offset, source: NestedScrollSource) = if (available.y < 0) take(available.y) else Offset.Zero
        override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource) = if (available.y > 0) take(available.y) else Offset.Zero
        private fun take(y: Float): Offset {
            val old = far
            far = (far - y).coerceIn(0f, most)
            return Offset(0f, old - far)
        }
    }

    companion object {
        val saver = Saver<Shrink, Float>({ it.far }, { Shrink(it) })
    }
}

/** A [BigTitle] that becomes one line with its buttons. */
@Composable
private fun ShrinkingTitle(text: String, shrink: Shrink, actions: @Composable RowScope.() -> Unit) {
    val material = look.material
    val scale = if (material) 22f / 34f else 20f / 28f
    Layout({
        Words(text, capped(if (material) 34.sp else 28.sp, 1.5f), FontWeight.SemiBold, modifier = Modifier.semantics { heading() })
        Row(verticalAlignment = Alignment.CenterVertically, content = actions)
    }) { (title, buttons), room ->
        val start = (if (material) 16.dp else 20.dp).roundToPx()
        val end = (if (material) 4.dp else 8.dp).roundToPx()
        val row = buttons.measure(Constraints(maxWidth = room.maxWidth))
        val t = title.measure(Constraints(maxWidth = (room.maxWidth - start - if (material) start else row.width + end).coerceAtLeast(0)))
        val low = maxOf(56.dp.roundToPx(), (t.height * scale).roundToInt())
        val high = if (material) low + t.height + 14.dp.roundToPx() else maxOf(72.dp.roundToPx(), t.height + 12.dp.roundToPx())
        shrink.most = (high - low).toFloat()
        val far = shrink.far.coerceAtMost(shrink.most)
        val at = if (high > low) far / (high - low) else 1f
        val height = high - far.roundToInt()
        layout(room.maxWidth, height) {
            row.placeRelative(room.maxWidth - row.width - end, ((if (material) low else height) - row.height) / 2)
            val y = if (material) lerp(low.toFloat(), (low - t.height) / 2f, at) else (height - t.height) / 2f
            t.placeRelativeWithLayer(start, y.roundToInt()) {
                transformOrigin = TransformOrigin(0f, 0.5f)
                scaleX = lerp(1f, scale, at)
                scaleY = scaleX
            }
        }
    }
}

// ── The lists ────────────────────────────────────────────────────────────────

private const val HEAD = "head"
private const val SORT = "sort"

@Composable
private fun Songs(text: String, go: Go, room: PaddingValues, song: Long?) {
    val app = app
    val changes by app.changes.collectAsStateWithLifecycle()
    val list = asked(changes, text) { it.librarySongs(text) } ?: return
    val state = rememberLazyListState()
    FromTheTop(text, list.sort) { state.requestScrollToItem(0) }
    if (list.songs.isEmpty()) return Nothing(list.empty.title, list.empty.about)
    Offer(list.songs, false)
    val before = 2
    WithStrip(list.places, list.songs.size * 64, before, { state.firstVisibleItemIndex }, room, { state.requestScrollToItem(it) }) { side ->
        LazyColumn(Modifier.fillMaxSize(), state, room) {
            item(HEAD) {
                if (text.isBlank()) Row(Modifier.fillMaxWidth().padding(if (look.material) 16.dp else 20.dp, 12.dp, side + if (look.material) 16.dp else 20.dp, 4.dp), Arrangement.spacedBy(8.dp)) {
                    Pill(say.play, Ic.Play, Modifier.weight(1f), strong = true, on = !picking.on) { app.send(Action.PlayList(Group.All, null)) }
                    Pill(say.shuffle, Ic.Shuffle, Modifier.weight(1f), on = !picking.on) { app.send(Action.ShuffleList(Group.All)) }
                }
            }
            item(SORT) { SortLine(list.about, list.sort, Tab.SONGS, Modifier.padding(start = if (look.material) 16.dp else 20.dp, end = side + 8.dp)) }
            items(list.songs, key = { it.id }) { s ->
                ListSong(s, s.id == song, { go.menu(s.id) }, Modifier.padding(end = side)) { app.send(Action.PlayList(Group.All, s.key)) }
            }
        }
        val playing = remember(list, song) { list.songs.indexOfFirst { it.id == song } }
        val away by remember(playing) {
            derivedStateOf {
                val info = state.layoutInfo
                playing >= 0 && info.visibleItemsInfo.none { it.index == playing + before && it.offset < info.viewportEndOffset - info.afterContentPadding }
            }
        }
        val scope = rememberCoroutineScope()
        AnimatedVisibility(away, Modifier.align(Alignment.BottomEnd).padding(end = side + 16.dp, bottom = room.calculateBottomPadding() + 4.dp), enter = fadeIn(), exit = fadeOut()) {
            val name = say.showPlaying
            Row(
                // (With its neighbours above it.)
                Modifier.shadow(4.dp, CircleShape).background(paint.soft)
                    .clickable(role = Role.Button) { scope.launch { state.animateScrollToItem((playing + before - 2).coerceAtLeast(0)) } }
                    .semantics { contentDescription = name }.heightIn(min = 48.dp).padding(horizontal = 16.dp),
                Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
            ) {
                Pic(Ic.Note, 18.dp, paint.onSoft)
                Words(say.nowPlaying, capped(14.sp, 1.5f), FontWeight.SemiBold, paint.onSoft)
            }
        }
    }
}

@Composable
private fun Tiles(tab: Tab, text: String, go: Go, room: PaddingValues) {
    val changes by app.changes.collectAsStateWithLifecycle()
    val all = asked(changes, text) { it.tiles(tab, text) } ?: return
    val state = rememberLazyGridState()
    FromTheTop(text, all.sort) { state.requestScrollToItem(0) }
    if (all.tiles.isEmpty()) return Nothing(all.empty.title, all.empty.about)
    WithStrip(all.places, all.tiles.size / tileColumns() * 200, 1, { state.firstVisibleItemIndex }, room, { state.requestScrollToItem(it) }) { side ->
        LazyVerticalGrid(
            GridCells.Fixed(tileColumns()), Modifier.fillMaxSize(), state,
            PaddingValues(16.dp, 0.dp, 16.dp + side, room.calculateBottomPadding()),
            horizontalArrangement = Arrangement.spacedBy(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            item(SORT, { GridItemSpan(maxLineSpan) }) { SortLine(all.about, all.sort, tab, Modifier.padding(start = if (look.material) 0.dp else 4.dp)) }
            items(all.tiles) { AlbumTile(it, Modifier) { go.list(it.list) } }
        }
    }
}

@Composable
private fun Rows(tab: Tab, text: String, go: Go, room: PaddingValues) {
    val changes by app.changes.collectAsStateWithLifecycle()
    val all = asked(changes, text) { it.tiles(tab, text) } ?: return
    val state = rememberLazyListState()
    FromTheTop(text, all.sort) { state.requestScrollToItem(0) }
    if (all.tiles.isEmpty()) return Nothing(all.empty.title, all.empty.about)
    WithStrip(all.places, all.tiles.size * 64, 1, { state.firstVisibleItemIndex }, room, { state.requestScrollToItem(it) }) { side ->
        LazyColumn(Modifier.fillMaxSize(), state, room) {
            item(SORT) { SortLine(all.about, all.sort, tab, Modifier.padding(start = if (look.material) 16.dp else 20.dp, end = side + 8.dp)) }
            items(all.tiles) { t ->
                Row(
                    Modifier.fillMaxWidth().padding(start = 8.dp, end = 8.dp + side).clip(RoundedCornerShape(16.dp)).clickable { go.list(t.list) }
                        .heightIn(min = 64.dp).padding(horizontal = 12.dp),
                    Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
                ) {
                    Box(Modifier.size(48.dp).clip(coverShape).background(paint.soft), Alignment.Center) { Pic(if (tab == Tab.YEARS) Ic.Calendar else Ic.Note, 22.dp, paint.onSoft) }
                    Column(Modifier.weight(1f)) {
                        Words(t.title, 16.sp, FontWeight.Medium)
                        Words(t.about, 13.sp, color = paint.quiet)
                    }
                    Pic(Ic.Right, 20.dp, paint.quiet)
                }
            }
        }
    }
}

/** In another order, or with something else typed, the old place means nothing. */
@Composable
private fun FromTheTop(text: String, sort: SortView?, go: () -> Unit) {
    val now = "$text/${sort?.chosen}/${sort?.descending}"
    var seen by rememberSaveable { mutableStateOf(now) }
    LaunchedEffect(now) { if (seen != now) { seen = now; go() } }
}

@Composable
private fun SortLine(about: String, sort: SortView?, tab: Tab, modifier: Modifier) {
    val app = app
    var open by remember { mutableStateOf(false) }
    Row(modifier.fillMaxWidth().heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
        Words(about, 14.sp, color = paint.quiet, modifier = Modifier.weight(1f))
        if (sort != null) Box {
            Row(
                Modifier.heightIn(min = 48.dp).clip(CircleShape).clickable(role = Role.Button) { open = true }.padding(horizontal = 12.dp),
                Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
            ) {
                Pic(Ic.Sort, 18.dp, label = say.sortBy)
                Words(sort.options.getOrElse(sort.chosen.toInt()) { "" }, 14.sp, FontWeight.Medium)
            }
            DropdownMenu(open, { open = false }, containerColor = paint.high, shape = RoundedCornerShape(16.dp)) {
                sort.options.forEachIndexed { i, name ->
                    val on = i == sort.chosen.toInt()
                    DropdownMenuItem(
                        { Words(name, 15.sp, if (on) FontWeight.SemiBold else FontWeight.Normal) },
                        { app.send(Action.SortBy(tab, i.toUInt())); open = false },
                        trailingIcon = { if (on) Pic(if (sort.descending) Ic.ArrowDown else Ic.Up, 18.dp, label = sort.direction) },
                    )
                }
            }
        }
    }
}

// ── The strip ────────────────────────────────────────────────────────────────

/**
 * A list with a strip on the right that leads to its [places], when it is long: about [tall] dp.
 * [before]: what stands above the first row. [list] gets the room the strip needs beside the rows.
 */
@Composable
private fun WithStrip(
    places: List<Place>, tall: Int, before: Int, first: () -> Int, room: PaddingValues, onJump: (Int) -> Unit, list: @Composable BoxScope.(Dp) -> Unit,
) = Box(Modifier.fillMaxSize()) {
    val shown = places.size > 1 && tall > LocalConfiguration.current.screenHeightDp
    val wide = places.any { it.short.length > 2 }
    list(if (!shown) 0.dp else if (wide) 26.dp else 16.dp)
    if (shown) Strip(places, before, first, if (wide) 38 else 28, onJump, Modifier.align(Alignment.TopEnd).padding(top = 4.dp, bottom = room.calculateBottomPadding()))
}

@Composable
private fun Strip(places: List<Place>, before: Int, first: () -> Int, width: Int, onJump: (Int) -> Unit, modifier: Modifier) {
    val here by remember(places) { derivedStateOf { places.indexOfLast { it.at.toInt() <= first() - before }.coerceAtLeast(0) } }
    /** The finger's height, and the place it is at. */
    var held by remember { mutableStateOf<Pair<Float, Int>?>(null) }
    var height by remember { mutableFloatStateOf(1f) }
    val feel = LocalHapticFeedback.current
    val jump by rememberUpdatedState(onJump)
    fun to(place: Int, part: Float = 0f) {
        val at = places[place].at.toInt()
        val next = places.getOrNull(place + 1)?.at?.toInt() ?: at
        // (The very top also shows what is above the rows.)
        val row = at + (part * (next - at)).toInt()
        jump(if (row == 0) 0 else row + before)
    }
    val few = with(LocalDensity.current) { 40.dp.toPx() }
    fun touch(y: Float) {
        val exact = (y / height * places.size).coerceIn(0f, places.size - 0.001f)
        val place = exact.toInt()
        if (held?.second != place) feel.performHapticFeedback(HapticFeedbackType.SegmentFrequentTick)
        held = y.coerceIn(0f, height) to place
        // Where a place has much room on the strip, the finger also moves within it.
        to(place, if (height / places.size > few) exact - place else 0f)
    }
    val pen = rememberTextMeasurer()
    val name = say.jump
    val (quiet, main, font) = Triple(paint.quiet, paint.main, face)
    // (A fixed size: larger letters would leave no room for all of them.)
    val size = with(LocalDensity.current) { 11.dp.toSp() }
    Box(modifier.fillMaxHeight()) {
        Canvas(
            Modifier.align(Alignment.CenterEnd).fillMaxHeight().width(width.dp).onSizeChanged { height = it.height.toFloat() }
                .pointerInput(places) {
                    awaitEachGesture {
                        // (At once, or the page would turn to the next tab.)
                        val down = awaitFirstDown()
                        down.consume()
                        touch(down.position.y)
                        try {
                            while (true) {
                                val finger = awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                                finger.consume()
                                if (!finger.pressed) break
                                touch(finger.position.y)
                            }
                        } finally { held = null }
                    }
                }
                .semantics {
                    contentDescription = name
                    stateDescription = places[here].name
                    progressBarRangeInfo = ProgressBarRangeInfo(here.toFloat(), 0f..places.lastIndex.toFloat(), (places.size - 2).coerceAtLeast(0))
                    setProgress { to(it.roundToInt().coerceIn(places.indices)); true }
                },
        ) {
            val one = this.size.height / places.size
            // As many as fit, evenly.
            val every = ceil(16.dp.toPx() / one).toInt().coerceAtLeast(1)
            val now = held?.second ?: here
            places.forEachIndexed { i, p ->
                val lit = i == now / every * every
                if (i % every == 0) {
                    val word = pen.measure(p.short, TextStyle(if (lit) main else quiet, size, if (lit) FontWeight.Bold else FontWeight.Medium, fontFamily = font), softWrap = false)
                    drawText(word, topLeft = Offset((this.size.width - word.size.width) / 2, (i + every.coerceAtMost(places.size - i) / 2f) * one - word.size.height / 2))
                }
            }
        }
        held?.let { (y, place) ->
            val p = places.getOrNull(place) ?: return@let
            val half = with(LocalDensity.current) { 32.dp.toPx() }
            val large = p.name.length <= 2
            Box(
                Modifier.align(Alignment.TopEnd).padding(end = (width + 16).dp).offset { IntOffset(0, (y - half).coerceAtLeast(0f).roundToInt()) }
                    .clip(if (large) CircleShape else RoundedCornerShape(20.dp)).background(main).heightIn(min = 64.dp).widthIn(min = 64.dp).padding(horizontal = if (large) 0.dp else 20.dp),
                Alignment.Center,
            ) { Words(p.name, capped(if (large) 30.sp else 20.sp, 1.2f), FontWeight.SemiBold, paint.onMain, tight = true) }
        }
    }
}
