package com.saravix.halo.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.min
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.saravix.halo.App
import com.saravix.halo.Notes
import kotlinx.coroutines.delay
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.BookAction
import uniffi.halo_ffi.BookNow
import uniffi.halo_ffi.BookTile
import uniffi.halo_ffi.BookTime
import uniffi.halo_ffi.BookView
import uniffi.halo_ffi.TagTarget
import uniffi.halo_ffi.ChapterRow
import uniffi.halo_ffi.Folder
import uniffi.halo_ffi.Halo
import uniffi.halo_ffi.JumpView
import uniffi.halo_ffi.clock
import uniffi.halo_ffi.clockOf
import uniffi.halo_ffi.speedRange
import uniffi.halo_ffi.speedStep
import uniffi.halo_ffi.speedText

private fun App.send(act: BookAction) = send(Action.Book(act))

private const val SHELF = "shelf"
private const val SEARCH = "search"
private const val SETTINGS = "settings"
private const val APPEARANCE = "appearance"
private const val SOUND = "sound"
private const val BOOK = "book:"
private const val TAGS = "tags:"

private val BookNow.at get() = if (lengthMs > 0uL) (ms.toFloat() / lengthMs.toFloat()).coerceIn(0f, 1f) else 0f

/** Halo Books: its pages, one on the other. */
@Composable
fun Books(app: App) {
    var open by rememberSaveable { mutableStateOf(listOf(SHELF)) }
    var sleep by rememberSaveable { mutableStateOf(false) }
    /** The card of the last book is out of sight. */
    var below by remember { mutableStateOf(false) }
    val kept = rememberSaveableStateHolder()
    fun to(page: String) { if (open.last() != page) open = open + page }
    fun back() {
        if (open.size == 1) return
        kept.removeState("${open.size}${open.last()}")
        open = open.dropLast(1)
    }
    val page = open.last()
    val now by app.book.collectAsStateWithLifecycle()
    val shelf by app.shelf.collectAsStateWithLifecycle()
    val books = asked(shelf) { it.books("") }
    // On a tablet, the books and the open one stand side by side.
    val two = space != Space.Phone && !books.isNullOrEmpty() && (page == SHELF || page == SEARCH || page.startsWith(BOOK))
    val lists = open.filter { !it.startsWith(BOOK) }
    val beside = if (!two) null else {
        val picked = open.lastOrNull { it.startsWith(BOOK) }?.removePrefix(BOOK)
        picked?.takeIf { key -> books.any { it.key == key } } ?: now?.key ?: books?.firstOrNull()?.key
    }
    fun book(key: String) { if (two) open = lists + "$BOOK$key" else to("$BOOK$key") }
    BackHandler(if (two) lists.size > 1 else open.size > 1) {
        if (two) { kept.removeState("${lists.size}${lists.last()}"); open = lists.dropLast(1) + open.filter { it.startsWith(BOOK) } } else back()
    }

    var bar by remember { mutableIntStateOf(0) }
    val edge = WindowInsets.systemBars.asPaddingValues()
    val barred = if (two) now != null && now?.key != beside else !page.startsWith(BOOK) && !page.startsWith(TAGS) && (page != SHELF || below)
    val end = if (barred && bar > 0) with(LocalDensity.current) { bar.toDp() } else edge.calculateBottomPadding()
    val room = PaddingValues(top = edge.calculateTopPadding(), bottom = end + 12.dp)

    @Composable
    fun Page(at: Int, page: String, modifier: Modifier) = Box(modifier) {
        kept.SaveableStateProvider("$at$page") {
            when (page) {
                SHELF -> ShelfPage(room, beside, ::book, { open = listOf(SHELF, SEARCH) + open.filter { it.startsWith(BOOK) } }, { to(SETTINGS) }) { below = it }
                SEARCH -> BookSearch(room, beside, { if (two) open = listOf(SHELF) + open.filter { it.startsWith(BOOK) } else back() }, ::book)
                SETTINGS -> BookSettingsPage(room, ::back, { to(APPEARANCE) }) { to(SOUND) }
                APPEARANCE -> AppearancePage(::back, room)
                SOUND -> SoundPage(books = true, ::back, room)
                else -> if (page.startsWith(TAGS)) TagsPage(TagTarget.Book(page.removePrefix(TAGS)), ::back, room)
                else BookPage(page.removePrefix(BOOK), room, if (two) null else ::back, { to("$TAGS${page.removePrefix(BOOK)}") }) { sleep = true }
            }
        }
    }

    Box(Modifier.fillMaxSize().background(paint.back)) {
        val half = if (two) min(420.dp, LocalConfiguration.current.screenWidthDp.dp * 0.42f) else if (space == Space.Phone) Dp.Unspecified else READABLE
        if (two) Row(Modifier.fillMaxSize()) {
            Page(lists.size, lists.last(), Modifier.width(half).fillMaxHeight())
            // (Its own margin keeps it in reach of the eye on a very wide screen.)
            Box(Modifier.weight(1f).fillMaxHeight(), Alignment.TopCenter) {
                beside?.let { key -> key(key) { Page(lists.size + 1, "$BOOK$key", Modifier.widthIn(max = READABLE).fillMaxSize()) } }
            }
        } else Page(open.size, page, Modifier.align(Alignment.TopCenter).widthIn(max = half).fillMaxSize())
        if (barred) BookBar(::book, Modifier.align(if (two) Alignment.BottomStart else Alignment.BottomCenter).widthIn(max = half).onSizeChanged { bar = it.height })
        if (sleep) SleepSheet(book = true) { sleep = false }
        val question by app.question.collectAsStateWithLifecycle()
        question?.let { JumpDialog(it) { app.question.value = null } }
        Notes(Modifier.align(Alignment.BottomCenter).padding(bottom = room.calculateBottomPadding()))
    }
}

/** The book, on every page but its own. */
@Composable
private fun BookBar(onOpen: (String) -> Unit, modifier: Modifier) {
    val app = app
    val now by app.book.collectAsStateWithLifecycle()
    val b = now ?: return
    val material = look.material
    val shape = RoundedCornerShape(if (material) 20.dp else 28.dp)
    val color = if (material) paint.onSoft else paint.onBack
    Row(
        modifier.navigationBarsPadding().padding(12.dp, 0.dp, 12.dp, 10.dp).fillMaxWidth().then(if (material) Modifier else Modifier.shadow(16.dp, shape))
            .clip(shape).background(if (material) paint.soft else paint.card).clickable(onClickLabel = told.openBook) { onOpen(b.key) }.padding(10.dp, 8.dp, 6.dp, 8.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        if (material) Cover(b.cover, 44.dp, RoundedCornerShape(12.dp), empty = Ic.Book) else Ring(b.at, 52.dp) { Cover(b.cover, 42.dp, CircleShape, empty = Ic.Book) }
        Column(Modifier.weight(1f)) {
            Words(b.title, 15.sp, FontWeight.SemiBold, color, tight = true)
            Words(b.chapterTitle, 13.sp, color = if (material) color else paint.quiet, tight = true)
        }
        SkipBtn(b.key, false, color)
        PlayButton(b.isPlaying, 48.dp, if (material) paint.onSoft else paint.card, if (material) paint.soft else paint.onBack) { app.send(BookAction.Toggle(b.key)) }
    }
}

/** Back or forward by the seconds of the settings, which stand in the arrow. */
@Composable
private fun SkipBtn(key: String, forward: Boolean, color: androidx.compose.ui.graphics.Color = paint.onBack) {
    val app = app
    val shelf by app.shelf.collectAsStateWithLifecycle()
    val keys = asked(shelf, key) { it.bookKeys(key) }
    Box(
        Modifier.size(56.dp).clip(CircleShape).clickable(role = Role.Button) { app.send(BookAction.Skip(key, forward)) }
            .semantics(mergeDescendants = true) { contentDescription = keys?.run { if (forward) this.forward else back }.orEmpty() },
        Alignment.Center,
    ) {
        Box(if (forward) Modifier.graphicsLayer { scaleX = -1f } else Modifier) { Pic(Ic.Rewind, 34.dp, color) }
        // (Inside the arrow: it can't grow with the text.)
        val size = (10.5f / LocalDensity.current.fontScale).sp
        Words(keys?.run { if (forward) forwardS else backS }?.toString().orEmpty(), size, FontWeight.Bold, color, Modifier.padding(top = if (look.material) 3.dp else 0.dp))
    }
}

// ── The first page ───────────────────────────────────────────────────────────

/** [beside]: the book that is open beside it, on a tablet. */
@Composable
private fun ShelfPage(room: PaddingValues, beside: String?, onBook: (String) -> Unit, onSearch: () -> Unit, onSettings: () -> Unit, onBelow: (Boolean) -> Unit) {
    val app = app
    val shelf by app.shelf.collectAsStateWithLifecycle()
    val scanning by app.scanning.collectAsStateWithLifecycle()
    val now by app.book.collectAsStateWithLifecycle()
    val books = asked(shelf) { it.books("") }
    val list = rememberLazyListState()
    val gone by remember { derivedStateOf { list.firstVisibleItemIndex > 1 } }
    LaunchedEffect(gone) { onBelow(gone) }
    LazyColumn(Modifier.fillMaxSize(), list, room) {
        item {
            BigTitle(told.books, if (look.material) (if (beside != null) 28.sp else 34.sp) else if (beside != null) capped(22.sp, 1.1f) else 28.sp) {
                if (!books.isNullOrEmpty()) IconBtn(Ic.Search, told.searchBooks, onClick = onSearch)
                IconBtn(Ic.Settings, told.bookSettings, onClick = onSettings)
            }
        }
        if (books == null) return@LazyColumn
        if (books.isEmpty()) {
            item { Nothing(told.noBooks, scanning?.count ?: told.noBooksAbout, Ic.Book) }
            item { Box(Modifier.fillMaxWidth().padding(16.dp), Alignment.Center) { Pill(told.bookFolders, Ic.Folder, strong = true, onClick = onSettings) } }
            return@LazyColumn
        }
        if (beside == null) now?.let { b -> item { LastBook(b) { onBook(b.key) } } }
        item { Box(Modifier.padding(top = 10.dp)) { Heading(told.yourBooks) } }
        // (What was heard is saved now and then: the one that plays knows better.)
        items(books, key = { it.key }) { b -> BookRow(b, now?.takeIf { it.key == b.key && b.heard != null }?.left ?: b.about, b.key == beside) { onBook(b.key) } }
    }
}

@Composable
private fun LastBook(b: BookNow, onOpen: () -> Unit) {
    val app = app
    val material = look.material
    val color = if (material) paint.onSoft else paint.onBack
    val quiet = if (material) paint.onSoft else paint.quiet
    Column(
        Modifier.padding(horizontal = 16.dp).fillMaxWidth().clip(cardShape).background(if (material) paint.soft else paint.card)
            .clickable(onClickLabel = told.openBook, onClick = onOpen).padding(14.dp),
        Arrangement.spacedBy(12.dp),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
            Cover(b.cover, 104.dp, RoundedCornerShape(if (material) 18.dp else 12.dp), empty = Ic.Book)
            Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
                Words(if (b.isPlaying) say.playingNow else told.continueBook, 13.sp, color = quiet)
                Words(b.title, 19.sp, FontWeight.SemiBold, color, lines = 2)
                Words(b.chapterTitle, 14.sp, color = color, lines = 2)
                Words(b.left, 13.sp, FontWeight.Medium, if (material) color else paint.main)
            }
        }
        Pill(if (b.isPlaying) say.pause else told.resume, if (b.isPlaying) Ic.Pause else Ic.Play, Modifier.fillMaxWidth(), strong = true) { app.send(BookAction.Toggle(b.key)) }
    }
}

@Composable
private fun BookRow(b: BookTile, about: String = b.about, chosen: Boolean = false, onOpen: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 8.dp).clip(RoundedCornerShape(16.dp)).then(if (chosen) Modifier.background(paint.card) else Modifier).clickable(onClick = onOpen)
            .semantics { selected = chosen }.padding(12.dp, 8.dp),
        Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
    ) {
        Cover(b.cover, 72.dp, RoundedCornerShape(if (look.material) 14.dp else 10.dp), empty = Ic.Book)
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Words(b.title, 16.sp, FontWeight.Medium, lines = 2)
            if (b.author.isNotEmpty()) Words(b.author, 14.sp, color = paint.quiet)
            Words(about, 13.sp, color = paint.quiet)
            b.heard?.let {
                Box(Modifier.padding(top = 4.dp).fillMaxWidth().height(4.dp).clip(CircleShape).background(paint.track)) {
                    Box(Modifier.fillMaxHeight().fillMaxWidth(it).clip(CircleShape).background(paint.main))
                }
            }
        }
    }
}

@Composable
private fun BookSearch(room: PaddingValues, beside: String?, onBack: () -> Unit, onBook: (String) -> Unit) {
    val app = app
    var text by rememberSaveable { mutableStateOf("") }
    var settled by rememberSaveable { mutableStateOf("") }
    val field = remember { FocusRequester() }
    // (Not on the way back from a book.)
    LaunchedEffect(Unit) { if (text.isEmpty()) field.requestFocus() }
    LaunchedEffect(text) { delay(pick.typingPauseMs.toLong()); settled = text }
    val shelf by app.shelf.collectAsStateWithLifecycle()
    val books = asked(shelf, settled) { it.books(settled) }
    Column(Modifier.padding(top = room.calculateTopPadding())) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            IconBtn(Ic.Back, say.back, Modifier.padding(start = 4.dp), onClick = onBack)
            Box(Modifier.weight(1f)) { SearchField(text, told.searchBooks, told.searchBooksHint, field) { text = it } }
        }
        val keys = WindowInsets.ime.asPaddingValues().calculateBottomPadding()
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = maxOf(room.calculateBottomPadding(), keys))) {
            if (books?.isEmpty() == true) item { Nothing(say.nothingFound, say.nothingFoundAbout, Ic.Book) }
            items(books.orEmpty(), key = { it.key }) { BookRow(it, chosen = it.key == beside) { onBook(it.key) } }
        }
    }
}

// ── A book ───────────────────────────────────────────────────────────────────

@Composable
private fun BookPage(key: String, room: PaddingValues, onBack: (() -> Unit)?, onTags: () -> Unit, onSleep: () -> Unit) {
    val app = app
    val shelf by app.shelf.collectAsStateWithLifecycle()
    val playing by app.book.collectAsStateWithLifecycle()
    val view = asked(shelf, key) { it.book(key) }
    val now = playing?.takeIf { it.key == key } ?: view?.now
    var tab by rememberSaveable { mutableIntStateOf(0) }
    var speed by rememberSaveable { mutableStateOf(false) }
    Column(Modifier.fillMaxSize().padding(top = room.calculateTopPadding())) {
        BackBar(told.audiobook, onBack) {
            if (view != null) {
                IconBtn(Ic.Bookmark, told.addBookmark) { app.send(BookAction.Mark(key)) }
                BookMenu(view, onTags)
            }
        }
        if (view == null || now == null) return@Column
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = room.calculateBottomPadding())) {
            item { About(view, now) }
            item { BookPlayer(now) }
            item {
                Row(Modifier.padding(16.dp, 12.dp), Arrangement.spacedBy(8.dp)) {
                    Pill(now.speedText, Ic.Speed, Modifier.weight(1f)) { speed = true }
                    SleepPill(Modifier.weight(1f), onSleep)
                }
            }
            item { Chips(listOf(told.chapters, told.bookmarks), tab, Modifier.padding(top = 4.dp, bottom = 8.dp)) { tab = it } }
            if (tab == 0) itemsIndexed(view.chapters) { i, c -> Chapter(c, i == now.chapter.toInt()) { app.send(BookAction.PlayChapter(key, i.toUInt())) } }
            else {
                if (view.marks.isEmpty()) item { Nothing(told.noBookmarks, told.noBookmarksAbout, Ic.Bookmark) }
                items(view.marks, key = { it.id }) { m ->
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 8.dp).clip(RoundedCornerShape(12.dp)).clickable(role = Role.Button) { app.send(BookAction.PlayMark(key, m.id)) }
                            .heightIn(min = 56.dp).padding(start = 14.dp, end = 4.dp),
                        Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
                    ) {
                        Pic(Ic.Bookmark, 20.dp, paint.main)
                        Words(m.label, 16.sp, FontWeight.Medium, modifier = Modifier.weight(1f), lines = 2)
                        IconBtn(Ic.Close, m.remove, pic = 20.dp, color = paint.quiet) { app.send(BookAction.Unmark(m.id)) }
                    }
                }
            }
        }
    }
    if (speed && now != null) SpeedSheet(now) { speed = false }
}

@Composable
private fun BookMenu(view: BookView, onTags: () -> Unit) {
    val app = app
    var open by remember { mutableStateOf(false) }
    var asking by rememberSaveable { mutableStateOf(false) }
    // (Nothing heard: nothing to forget.)
    val names = listOfNotNull(say.editTags, told.markUnplayed.takeIf { view.started })
    Box {
        IconBtn(Ic.More, say.more) { open = true }
        Menu(open, { open = false }, names) { if (it == 0) onTags() else asking = true }
    }
    if (asking) AskDialog(told.unplayedQuestion, told.unplayedWarning, told.markUnplayed, say.cancel, { asking = false }) { app.send(BookAction.Unplayed(view.key)) }
}

@Composable
private fun About(v: BookView, now: BookNow) {
    var all by rememberSaveable { mutableStateOf(false) }
    Column(Modifier.padding(horizontal = 20.dp), Arrangement.spacedBy(12.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.CenterVertically) {
            Cover(v.cover, 132.dp, RoundedCornerShape(if (look.material) 24.dp else 12.dp), empty = Ic.Book)
            Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
                Words(v.title, 23.sp, FontWeight.SemiBold, lines = 4, modifier = Modifier.semantics { heading() })
                if (v.author.isNotEmpty()) Words(v.author, 15.sp, lines = 2)
                v.narrator?.let { Words(it, 13.sp, color = paint.quiet, lines = 2) }
                v.series?.let { Words(it, 13.sp, color = paint.quiet, lines = 2) }
                Words(now.left, 14.sp, FontWeight.SemiBold, paint.main, Modifier.padding(top = 4.dp), lines = 2)
            }
        }
        v.description?.let {
            Words(
                it, 14.sp, color = paint.quiet, lines = if (all) 200 else 2,
                modifier = Modifier.fillMaxWidth().clickable(onClickLabel = if (all) told.showLess else told.showMore) { all = !all }.heightIn(min = 48.dp).padding(vertical = 4.dp),
            )
        }
    }
}

@Composable
private fun BookPlayer(b: BookNow) {
    val app = app
    Column(Modifier.padding(top = 14.dp)) {
        Column(Modifier.padding(horizontal = 20.dp)) {
            Words(b.chapterTitle, 16.sp, FontWeight.SemiBold, lines = 2)
            var dragged by remember(b.key, b.chapter) { mutableStateOf<Float?>(null) }
            val length = b.lengthMs.toLong()
            val shown = dragged?.let { (it * length).toLong().toULong() } ?: b.ms
            SeekBar(dragged ?: b.at, null, b.isPlaying, clockOf(shown, b.lengthMs), told.chapterPosition, plain = true, { dragged = it }) {
                app.send(BookAction.Seek(b.key, (it * length).toLong().toULong()))
            }
            Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
                Words(clock(shown), 13.sp, color = paint.quiet)
                Words(clock(b.lengthMs), 13.sp, color = paint.quiet)
            }
        }
        Row(Modifier.fillMaxWidth().padding(12.dp, 10.dp, 12.dp, 0.dp), Arrangement.SpaceEvenly, Alignment.CenterVertically) {
            IconBtn(Ic.Previous, told.previousChapter, size = 52.dp, pic = 26.dp, filled = true) { app.send(BookAction.Step(b.key, false)) }
            SkipBtn(b.key, false)
            PlayButton(b.isPlaying, 76.dp, paint.main, paint.onMain) { app.send(BookAction.Toggle(b.key)) }
            SkipBtn(b.key, true)
            IconBtn(Ic.Next, told.nextChapter, size = 52.dp, pic = 26.dp, filled = true) { app.send(BookAction.Step(b.key, true)) }
        }
        b.back?.let { Pill(it, Ic.Back, Modifier.padding(16.dp, 12.dp, 16.dp, 0.dp).fillMaxWidth(), strong = true) { app.send(BookAction.BackToPlace(b.key)) } }
    }
}

@Composable
private fun Chapter(c: ChapterRow, active: Boolean, onPlay: () -> Unit) {
    val material = look.material
    val color = if (active && !material) paint.main else paint.onBack
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 8.dp).clip(RoundedCornerShape(if (material) 16.dp else 12.dp))
            .then(if (active) Modifier.background(if (material) paint.second else paint.card) else Modifier)
            .clickable(role = Role.Button, onClick = onPlay)
            .semantics(mergeDescendants = true) { selected = active; if (c.done) stateDescription = told.done }.heightIn(min = 52.dp).padding(12.dp, 6.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        Box(Modifier.width(32.dp), Alignment.Center) {
            if (c.done && !active) Pic(Ic.Check, 20.dp, paint.main) else Words(c.number, 15.sp, color = if (active) color else paint.quiet)
        }
        Words(c.title, 16.sp, FontWeight.Medium, color, Modifier.weight(1f), lines = 2)
        Words(c.length, 13.sp, color = paint.quiet)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SpeedSheet(b: BookNow, onClose: () -> Unit) {
    val app = app
    fun set(speed: Float) = app.send(BookAction.SetSpeed(b.key, speed))
    val dial = remember(b.speed) { speedRange(b.speed) }
    ModalBottomSheet(onClose, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = paint.card, contentColor = paint.onBack) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 20.dp)) {
            Words(told.speed, 22.sp, FontWeight.SemiBold, modifier = Modifier.padding(20.dp, 0.dp, 20.dp, 12.dp).semantics { heading() })
            Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
                IconBtn(Ic.Minus, told.slower, size = 60.dp, back = paint.second, color = paint.onSecond) { set(speedStep(b.speed, false)) }
                Box(
                    Modifier.weight(1f).padding(horizontal = 12.dp).clip(RoundedCornerShape(16.dp)).clickable(onClickLabel = told.normalSpeed, role = Role.Button) { set(1f) }.heightIn(min = 60.dp),
                    Alignment.Center,
                ) { Words(speedText(b.speed), 34.sp, FontWeight.SemiBold, align = TextAlign.Center) }
                IconBtn(Ic.Plus, told.faster, size = 60.dp, back = paint.second, color = paint.onSecond) { set(speedStep(b.speed, true)) }
            }
            DialRow(told.speed, dial, ::speedText, titled = false, ::set)
        }
    }
}

/** Another file far from the place: only for now, or for good? */
@Composable
private fun JumpDialog(q: JumpView, onClose: () -> Unit) {
    val app = app
    AlertDialog(
        onClose, {}, dismissButton = { TextBtn(say.cancel, onClick = onClose) }, containerColor = paint.card,
        title = { Words(q.title, 20.sp, FontWeight.SemiBold, lines = 3) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
                Words(q.text, 15.sp, color = paint.quiet, lines = 4, modifier = Modifier.padding(bottom = 4.dp))
                listOf(Triple(false, q.temporary, q.temporaryAbout), Triple(true, q.regular, q.regularAbout)).forEach { (regular, name, about) ->
                    Column(
                        Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(paint.high)
                            .clickable(role = Role.Button) { onClose(); app.send(BookAction.Jump(q, regular)) }.padding(16.dp, 12.dp),
                    ) {
                        Words(name, 16.sp, FontWeight.SemiBold, lines = 2)
                        Words(about, 14.sp, color = paint.quiet, lines = 3)
                    }
                }
            }
        },
    )
}

// ── Settings ─────────────────────────────────────────────────────────────────

@Composable
private fun BookSettingsPage(room: PaddingValues, onBack: () -> Unit, onAppearance: () -> Unit, onSound: () -> Unit) {
    val app = app
    val shelf by app.shelf.collectAsStateWithLifecycle()
    val scanning by app.scanning.collectAsStateWithLifecycle()
    val s = asked(shelf) { it.bookSettings() }
    var adding by rememberSaveable { mutableStateOf(false) }
    val more: @Composable () -> Unit = { Pic(Ic.Right, 20.dp, paint.quiet) }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(room), Arrangement.spacedBy(12.dp)) {
        BackBar(say.settings, onBack)
        if (s == null) return@Column
        Column {
            Heading(told.bookFolders)
            Words(scanning?.text ?: told.bookFoldersAbout, 14.sp, color = paint.quiet, lines = 6, modifier = Modifier.padding(20.dp, 0.dp, 20.dp, 12.dp))
            val folders: List<@Composable () -> Unit> = s.folders.map { f ->
                { SettingRow(Ic.Folder, f.name, null) { IconBtn(Ic.Close, f.remove, pic = 20.dp, color = paint.quiet) { app.send(BookAction.RemoveFolder(f.path)) } } }
            }
            Together(*folders.toTypedArray(), { SettingRow(Ic.Plus, told.addFolder, null, { adding = true }) })
        }
        Together(
            { SettingRow(Ic.Rewind, told.skipBack, null, wide = true) { Select(told.skipBack, s.back) { app.send(BookAction.SetTime(BookTime.BACK, it)) } } },
            { SettingRow(Ic.Refresh, told.skipForward, null, wide = true) { Select(told.skipForward, s.forward) { app.send(BookAction.SetTime(BookTime.FORWARD, it)) } } },
            { SettingRow(Ic.Recent, told.rewind, null, wide = true) { Select(told.rewind, s.rewind) { app.send(BookAction.SetTime(BookTime.REWIND, it)) } } },
            { DialRow(told.firstSpeed, s.speed, ::speedText) { app.send(BookAction.SetFirstSpeed(it)) } },
        )
        Together(
            { SettingRow(Ic.Palette, say.appearance, say.appearanceAbout, onAppearance, end = more) },
            { SettingRow(Ic.Sound, say.sound, say.bookSoundAbout, onSound, end = more) },
        )
    }
    if (adding) FolderSheet({ it.otherBookFolders() }, { adding = false }) { app.send(BookAction.AddFolder(it)) }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FolderSheet(find: (Halo) -> List<Folder>, onClose: () -> Unit, onPick: (String) -> Unit) {
    val folders = asked(ask = find)
    ModalBottomSheet(onClose, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = paint.card, contentColor = paint.onBack) {
        LazyColumn(contentPadding = PaddingValues(bottom = 16.dp)) {
            item { Words(told.chooseFolder, 22.sp, FontWeight.SemiBold, modifier = Modifier.padding(20.dp, 0.dp, 20.dp, 8.dp).semantics { heading() }) }
            if (folders?.isEmpty() == true) item { Words(told.noFolders, 15.sp, color = paint.quiet, lines = 3, modifier = Modifier.padding(20.dp, 8.dp)) }
            items(folders.orEmpty()) { f -> SettingRow(Ic.Folder, f.name, null, { onClose(); onPick(f.path) }) }
        }
    }
}
