package com.saravix.halo.ui

import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.min
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.LyricsHits
import uniffi.halo_ffi.LyricsQuery
import uniffi.halo_ffi.LyricsView
import uniffi.halo_ffi.SourceView
import uniffi.halo_ffi.lyricLine

/** [chosen]: whose lyrics; null: of the song that plays, whichever it is. [start]: only to search others (1) or to edit them (2). */
@Composable
fun LyricsPage(chosen: Long?, onSettings: () -> Unit, start: Int = 0, onClose: () -> Unit) {
    val app = app
    val player by app.player.collectAsStateWithLifecycle()
    val song = chosen ?: player?.now?.song ?: return LaunchedEffect(Unit) { onClose() }
    var part by rememberSaveable(song) { mutableIntStateOf(start) }
    fun back() { if (part != start) part = start else onClose() }
    BackHandler { back() }
    Column(Modifier.fillMaxSize().background(paint.back).pointerInput(Unit) {}.page(say.lyrics).systemBarsPadding().imePadding()) {
        when (part) {
            1 -> SearchLyrics(song, ::back)
            2 -> EditLyrics(song, ::back)
            else -> {
                BackBar(say.lyrics, onClose) {
                    IconBtn(Ic.Search, say.searchLyrics) { part = 1 }
                    IconBtn(Ic.Edit, say.editLyrics) { part = 2 }
                }
                Reading(song, onSettings)
            }
        }
    }
}

/** [beside]: in the player on a tablet's right, which shows the song itself. */
@Composable
fun ColumnScope.Reading(song: Long, onSettings: () -> Unit, beside: Boolean = false) {
    val app = app
    val halo by app.halo.collectAsStateWithLifecycle()
    val changes by app.changes.collectAsStateWithLifecycle()
    val player by app.player.collectAsStateWithLifecycle()
    val local = asked(song, changes) { it.lyrics(song) }?.takeIf { it.song == song } ?: return
    // Asked only while this page is open.
    var online by remember(local) { mutableStateOf<LyricsView?>(null) }
    var tries by remember { mutableIntStateOf(0) }
    LaunchedEffect(local, tries) {
        val h = halo
        if (local.looking == null || h == null) return@LaunchedEffect
        online = null
        withContext(Dispatchers.IO) { runCatching { h.findLyrics(song) } }.onSuccess { online = it }.onFailure { app.tell(it.message.orEmpty()) }
    }
    val view = online ?: local
    val v = player
    val now = v?.now?.takeIf { it.song == song }
    if (beside) Unit else if (v != null && now != null) NowStrip(v, now) else Strip(view.cover, view.title, view.about, null) { color ->
        IconBtn(Ic.Play, say.play, color = color, filled = true) { app.send(Action.PlaySong(song)) }
    }
    if (!beside) Gap(8.dp)
    val empty = view.empty
    when {
        empty != null -> {
            Nothing(empty.title, empty.about)
            Box(Modifier.fillMaxWidth().padding(16.dp), Alignment.Center) {
                if (view.again) Pill(say.tryAgain, Ic.Refresh, strong = true) { tries++ }
                if (view.off) Pill(say.lyricSettings, Ic.Settings, strong = true, onClick = onSettings)
            }
        }
        view.looking != null -> Box(Modifier.weight(1f).fillMaxWidth(), Alignment.Center) { Words(view.looking.orEmpty(), 16.sp, color = paint.quiet) }
        else -> Lines(view, if (now != null) v?.positionMs else null, if (beside) 0.75f else 1f)
    }
}

@Composable
private fun ColumnScope.Lines(view: LyricsView, position: ULong?, times: Float) {
    val app = app
    val list = rememberLazyListState()
    val starts = remember(view) { view.lines.map { it.startMs } }
    val at = if (view.synced && position != null) lyricLine(starts, position)?.toInt() else null
    // Scrolling by hand lets go of the song; a tap takes it up again.
    var follow by rememberSaveable(view.song) { mutableStateOf(true) }
    val dragged by list.interactionSource.collectIsDraggedAsState()
    LaunchedEffect(dragged) { if (dragged) follow = false }
    LaunchedEffect(at, follow, view) {
        if (at != null && follow) list.animateScrollToItem(at, -list.layoutInfo.viewportSize.height / 3)
    }
    LazyColumn(Modifier.weight(1f).fillMaxWidth(), list, PaddingValues(12.dp, 24.dp)) {
        itemsIndexed(view.lines) { i, l ->
            if (view.synced) {
                val on = i == at
                Words(
                    l.text, (if (on) 28.sp else 24.sp) * times, if (on) FontWeight.Bold else FontWeight.SemiBold, if (on) paint.main else paint.quiet,
                    Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).clickable { follow = true; app.send(Action.PlayFrom(view.song, l.startMs)) }
                        .semantics { selected = on }.padding(12.dp, 10.dp),
                    lines = 12,
                )
            } else Words(l.text, if (times < 1f) 15.sp else 18.sp, modifier = Modifier.padding(12.dp, 5.dp), lines = 40)
        }
    }
    Row(Modifier.fillMaxWidth().heightIn(min = 60.dp).padding(24.dp, 6.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        Words(view.source, 13.sp, color = paint.quiet, lines = 2, modifier = Modifier.weight(1f))
        view.credit?.let { c ->
            val links = LocalUriHandler.current
            TextBtn(c.name) { links.openUri(c.link) }
        }
        if (view.synced && position != null) Pill(say.synced, if (follow) Ic.Check else null, Modifier.semantics { selected = follow }, height = 44.dp) { follow = !follow }
    }
}

@Composable
private fun SearchLyrics(song: Long, onClose: () -> Unit) {
    val app = app
    val halo by app.halo.collectAsStateWithLifecycle()
    val focus = LocalFocusManager.current
    val scope = rememberCoroutineScope()
    val start = asked(song) { it.lyricsQuery(song) } ?: return
    var title by rememberSaveable { mutableStateOf(start.title) }
    var artist by rememberSaveable { mutableStateOf(start.artist) }
    var album by rememberSaveable { mutableStateOf(start.album) }
    var busy by remember { mutableStateOf(false) }
    var found by remember { mutableStateOf<LyricsHits?>(null) }
    fun search() {
        val h = halo ?: return
        focus.clearFocus()
        busy = true
        scope.launch {
            withContext(Dispatchers.IO) { runCatching { h.searchLyrics(song, LyricsQuery(title, artist, album)) } }
                .onSuccess { found = it }.onFailure { app.tell(it.message.orEmpty()) }
            busy = false
        }
    }
    BackBar(say.searchLyrics, onClose)
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp, 8.dp, 16.dp, 16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item { Field(say.songTitle, title, onDone = ::search) { title = it } }
        item { Field(say.songArtist, artist, onDone = ::search) { artist = it } }
        item { Field(say.songAlbum, album, onDone = ::search) { album = it } }
        item { Pill(say.search, Ic.Search, Modifier.fillMaxWidth(), strong = true, on = !busy, onClick = ::search) }
        found?.empty?.let { e -> item { Nothing(e.title, e.about) } }
        items(found?.hits.orEmpty()) { hit ->
            Column(Modifier.fillMaxWidth().clip(cardShape).background(paint.card).padding(16.dp), Arrangement.spacedBy(6.dp)) {
                Words(hit.title, 16.sp, FontWeight.SemiBold, lines = 2)
                Words(hit.about, 13.sp, color = paint.quiet, lines = 2)
                Words(hit.start, 15.sp, lines = 4)
                Pill(say.useThis, null, Modifier.padding(top = 6.dp)) { app.send(Action.SaveLyrics(song, hit.text)); onClose() }
            }
        }
    }
}

@Composable
private fun ColumnScope.EditLyrics(song: Long, onClose: () -> Unit) {
    val app = app
    val start = asked(song) { it.lyricsText(song) } ?: return
    var text by rememberSaveable { mutableStateOf(start) }
    var leaving by rememberSaveable { mutableStateOf(false) }
    fun leave() { if (text != start) leaving = true else onClose() }
    BackHandler { leave() }
    BackBar(say.editLyrics, ::leave) {
        Pill(say.save, null, strong = true, height = 44.dp, on = text != start) { app.send(Action.SaveLyrics(song, text)); onClose() }
        Gap(12.dp)
    }
    val name = say.editLyrics
    BasicTextField(
        text, { text = it },
        Modifier.weight(1f).fillMaxWidth().padding(16.dp).clip(cardShape).background(paint.card).padding(16.dp).semantics { contentDescription = name },
        textStyle = TextStyle(paint.onBack, 17.sp, fontFamily = face, lineHeight = 1.5.em), cursorBrush = SolidColor(paint.main),
        decorationBox = { field -> Box { if (text.isEmpty()) Words(say.editLyricsHint, 16.sp, color = paint.quiet, lines = 8); field() } },
    )
    if (leaving) AskDialog(say.discardQuestion, null, say.discard, say.keepEditing, { leaving = false }, onYes = onClose)
}

// ── Settings, Lyrics ─────────────────────────────────────────────────────────

@Composable
fun LyricSettingsPage(go: Go, room: PaddingValues) {
    val app = app
    val changes by app.changes.collectAsStateWithLifecycle()
    val sources = asked(changes) { it.lyricSources() }.orEmpty()
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(room)) {
        BackBar(say.lyrics, go::back)
        Gap(8.dp)
        val rows = sources.map<SourceView, @Composable () -> Unit> { s ->
            {
                if (s.available) SwitchRow(Ic.Lyrics, s.name, s.about, s.on) { app.send(Action.TurnLyrics(s.id, it)) }
                else SettingRow(Ic.Lyrics, s.name, s.about)
            }
        }
        Together(*rows.toTypedArray())
        Words(say.whatIsSent, 16.sp, FontWeight.SemiBold, modifier = Modifier.padding(20.dp, 24.dp, 20.dp, 4.dp).semantics { heading() })
        Words(say.whatIsSentAbout, 14.sp, color = paint.quiet, lines = 12, modifier = Modifier.padding(horizontal = 20.dp))
    }
}
