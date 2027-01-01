package com.saravix.halo.ui

import android.provider.Settings
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.min
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.map
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.BookAction
import uniffi.halo_ffi.FolderAnswer
import uniffi.halo_ffi.FolderQuestion
import uniffi.halo_ffi.Found
import uniffi.halo_ffi.Group
import uniffi.halo_ffi.Hit
import uniffi.halo_ffi.Kind
import uniffi.halo_ffi.LastfmStep
import uniffi.halo_ffi.PlaylistView
import uniffi.halo_ffi.Resume
import uniffi.halo_ffi.Song
import uniffi.halo_ffi.SortView
import uniffi.halo_ffi.Tab
import uniffi.halo_ffi.Task
import uniffi.halo_ffi.Tile

/** Where a page can lead. */
interface Go {
    fun list(group: Group)
    fun settings()
    fun appearance()
    fun updates()
    fun back()
    /** [row]: the song's row in a playlist. */
    fun menu(song: Long, row: Long? = null)
    fun rules(id: Long)
    fun lyricSettings()
    fun sound()
    fun sleep()
    fun lastfm()
    /** The other app. */
    fun books()
    fun details(song: Long)
    fun covers()
    /** Settings, Library. */
    fun library()
    /** To choose another photo. */
    fun photo(composer: String)
    fun tags(song: Long)
    fun albumTags(name: String)
    fun lyrics(song: Long)
    /** To a playlist to pick. */
    fun addTo(song: Long)
}

// ── Home ─────────────────────────────────────────────────────────────────────

@Composable
fun HomePage(go: Go, room: PaddingValues, playing: Boolean, song: Long?) {
    val app = app
    val changes by app.changes.collectAsStateWithLifecycle()
    val scanning by app.scanning.collectAsStateWithLifecycle()
    val home = asked(changes, song) { it.home() } ?: return
    val material = look.material
    val news = updates()
    LazyColumn(Modifier.fillMaxSize(), contentPadding = room) {
        item {
            BigTitle(home.greeting) {
                if (!look.material && home.empty == null) IconBtn(Ic.Shuffle, say.shuffleAllSongs) { app.send(Action.ShuffleList(Group.All)) }
                if (space == Space.Phone) IconBtn(Ic.Settings, say.settings, onClick = go::settings)
            }
        }
        home.empty?.let { none ->
            item { Nothing(none.title, scanning?.count ?: none.about) }
            if (scanning == null) item {
                Box(Modifier.fillMaxWidth().padding(16.dp), Alignment.Center) {
                    if (home.noFolders) Pill(say.addFolder, Ic.Plus, strong = true, onClick = go::library)
                    else Pill(say.lookAgain, Ic.Refresh, strong = true) { app.send(Action.Scan) }
                }
            }
        }
        scanning?.takeIf { home.empty == null }?.let { item { Words(it.text, 13.sp, color = paint.quiet, modifier = Modifier.padding(20.dp, 0.dp, 20.dp, 10.dp)) } }
        news?.new?.let { item { NewsCard(it, news.problem, go::updates) } }
        if (home.offerBooks) item { BooksOffer() }
        home.question?.let { item { AddFolder(it) } }
        home.resume?.let { r -> item { if (look.material || space != Space.Phone) ResumeCard(r, playing) else ResumeHero(r, playing) } }
        if (material && home.empty == null) item {
            Row(Modifier.padding(16.dp, 12.dp, 16.dp, 0.dp), Arrangement.spacedBy(8.dp)) {
                Pill(say.shuffleAll, Ic.Shuffle, Modifier.weight(1f), strong = true) { app.send(Action.ShuffleList(Group.All)) }
                Pill(say.mostPlayed, Ic.Star, Modifier.weight(1f)) { go.list(Group.MostPlayed) }
            }
        }
        items(home.shelves) { shelf ->
            Column(Modifier.padding(top = 10.dp)) {
                Heading(shelf.title) { go.list(shelf.all) }
                val large = look.material
                if (space != Space.Phone) return@Column TileGrid(shelf.tiles, go)
                LazyRow(contentPadding = PaddingValues(horizontal = if (large) 16.dp else 20.dp), horizontalArrangement = Arrangement.spacedBy(if (large) 8.dp else 12.dp)) {
                    items(shelf.tiles) { AlbumTile(it, Modifier.width(if (large) 148.dp else 132.dp)) { go.list(it.list) } }
                }
            }
        }
    }
}

/** On a tablet: as many as fit in a row, or in two short ones. */
@Composable
private fun TileGrid(tiles: List<Tile>, go: Go) {
    val columns = tileColumns()
    for (line in tiles.take(if (columns < 4) 2 * columns else columns).chunked(columns)) TileLine(line, columns, go)
}

@Composable
private fun tileColumns() = ((pageWidth - 18) / 164).coerceAtLeast(2)

@Composable
private fun TileLine(line: List<Tile>, columns: Int, go: Go) = Row(Modifier.padding(16.dp, 0.dp, 16.dp, 8.dp), Arrangement.spacedBy(14.dp)) {
    for (t in line) AlbumTile(t, Modifier.weight(1f)) { go.list(t.list) }
    repeat(columns - line.size) { Box(Modifier.weight(1f)) }
}

/** Once, when there are audiobooks among the songs. */
@Composable
private fun BooksOffer() {
    val app = app
    Column(Modifier.padding(16.dp, 0.dp, 16.dp, 12.dp).fillMaxWidth().clip(cardShape).background(paint.card).padding(16.dp), Arrangement.spacedBy(12.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            Pic(Ic.Book, 24.dp, paint.main)
            Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
                Words(say.offerBooks, 16.sp, FontWeight.SemiBold, lines = 3)
                Words(say.offerBooksAbout, 14.sp, color = paint.quiet, lines = 6)
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Pill(say.notNow, null, Modifier.weight(1f)) { app.send(Action.Book(BookAction.Decline)) }
            Pill(say.turnOn, null, Modifier.weight(1f), strong = true) { app.send(Action.Book(BookAction.Turn(true))) }
        }
    }
}

/** Songs were played from a folder Halo doesn't know. */
@Composable
private fun AddFolder(q: FolderQuestion) {
    val app = app
    fun answer(a: FolderAnswer) = app.send(Action.AnswerFolder(q.path, a))
    Column(Modifier.padding(16.dp, 0.dp, 16.dp, 12.dp).fillMaxWidth().clip(cardShape).background(paint.card).padding(16.dp), Arrangement.spacedBy(12.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            Pic(Ic.Folder, 24.dp, paint.main)
            Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
                Words(q.title, 16.sp, FontWeight.SemiBold, lines = 4)
                Words(q.about, 14.sp, color = paint.quiet, lines = 6)
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Pill(say.notNow, null, Modifier.weight(1f)) { answer(FolderAnswer.NOT_NOW) }
            Pill(say.add, null, Modifier.weight(1f), strong = true) { answer(FolderAnswer.ADD) }
        }
        Box(Modifier.fillMaxWidth(), Alignment.Center) { TextBtn(say.neverAsk, color = paint.quiet) { answer(FolderAnswer.NEVER) } }
    }
}

@Composable
private fun ResumeHero(r: Resume, playing: Boolean) {
    val app = app
    Box(Modifier.padding(horizontal = 20.dp).fillMaxWidth().heightIn(min = 226.dp).clip(RoundedCornerShape(24.dp)).clickable { app.send(Action.Resume) }) {
        Cover(r.cover, 360.dp, RoundedCornerShape(0.dp), Modifier.matchParentSize())
        Row(
            Modifier.align(Alignment.BottomCenter).fillMaxWidth().background(Color(0xe6101010)).padding(18.dp, 12.dp, 14.dp, 12.dp),
            Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Words(if (playing) say.playingNow else say.resumeMusic, 13.sp, color = Color(0xffc8c8c8))
                Words(r.title, 18.sp, FontWeight.SemiBold, Color(0xfffafafa))
                Words(r.about, 13.sp, color = Color(0xffc8c8c8))
            }
            PlayButton(playing, 52.dp, paint.main, paint.onMain) { app.send(Action.Resume) }
        }
    }
}

@Composable
private fun ResumeCard(r: Resume, playing: Boolean) {
    val app = app
    val material = look.material
    val color = if (material) paint.onSoft else paint.onBack
    Row(
        Modifier.padding(horizontal = 16.dp).fillMaxWidth().clip(cardShape).background(if (material) paint.soft else paint.card).clickable { app.send(Action.Resume) }.padding(14.dp),
        Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
    ) {
        Cover(r.cover, 84.dp, if (material) RoundedCornerShape(18.dp) else coverShape)
        Column(Modifier.weight(1f)) {
            Words(if (playing) say.playingNow else say.resumeMusic, 13.sp, color = color)
            Words(r.title, 18.sp, FontWeight.SemiBold, color, lines = 2)
            Words(r.about, 14.sp, color = color)
        }
        PlayButton(playing, 56.dp, if (material) paint.onSoft else paint.main, if (material) paint.soft else paint.onMain) { app.send(Action.Resume) }
    }
}

/** Shown with a round picture. */
val Group.isPerson get() = this is Group.Artist || this is Group.AlbumArtist || this is Group.Composer

@Composable
fun AlbumTile(t: Tile, modifier: Modifier, onClick: () -> Unit) {
    val round = t.list.isPerson
    val shape = if (round) CircleShape else RoundedCornerShape(if (look.material) 24.dp else 12.dp)
    val list = t.list
    Column(modifier.clip(RoundedCornerShape(if (look.material) 24.dp else 12.dp)).clickable(onClick = onClick)) {
        val fill = Modifier.fillMaxWidth().aspectRatio(1f)
        if (list is Group.Composer) Photo(list.name, t.cover, 180.dp, fill)
        else Cover(t.cover, 180.dp, shape, fill, if (round) Ic.Artist else if (list is Group.Folder) Ic.Folder else Ic.Album)
        Column(Modifier.fillMaxWidth().padding(4.dp, 8.dp, 4.dp, 6.dp), horizontalAlignment = if (round) Alignment.CenterHorizontally else Alignment.Start) {
            Words(t.title, 15.sp, FontWeight.Medium)
            Words(t.about, 13.sp, color = paint.quiet)
        }
    }
}

@Composable
fun Nothing(title: String, about: String, ic: Ic = Ic.Note) {
    Column(Modifier.fillMaxWidth().padding(32.dp, 48.dp, 32.dp, 8.dp), Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally) {
        Pic(ic, 40.dp, paint.quiet)
        Words(title, 20.sp, FontWeight.SemiBold, lines = 3, align = TextAlign.Center)
        Words(about, 15.sp, color = paint.quiet, lines = 8, align = TextAlign.Center)
    }
}

// ── Library ──────────────────────────────────────────────────────────────────

@Composable
fun LibraryPage(go: Go, room: PaddingValues, song: Long?) {
    val app = app
    var at by rememberSaveable { mutableIntStateOf(0) }
    val tab = pick.library[at].tab
    Box(Modifier.fillMaxSize()) {
        Column(Modifier.padding(top = room.calculateTopPadding())) {
            BigTitle(say.library) {
                if (!look.material) IconBtn(Ic.Shuffle, say.shuffleAllSongs) { app.send(Action.ShuffleList(Group.All)) }
                if (space == Space.Phone) IconBtn(Ic.Settings, say.settings, onClick = go::settings)
            }
            Chips(pick.library.map { it.name }, at) { at = it }
            val below = PaddingValues(bottom = room.calculateBottomPadding() + if (look.material) 72.dp else 0.dp)
            when (tab) {
                Tab.SONGS -> Songs(go, below, song)
                Tab.GENRES, Tab.YEARS -> key(tab) { Rows(tab, go, below) }
                // (Keyed: albums must not show under Artists while those load.)
                else -> key(tab) { Tiles(tab, go, below) }
            }
        }
        if (look.material && tab == Tab.SONGS) {
            Row(
                Modifier.align(Alignment.BottomEnd).padding(end = 16.dp, bottom = room.calculateBottomPadding() + 8.dp)
                    .clip(RoundedCornerShape(16.dp)).background(paint.main)
                    .clickable(role = Role.Button) { app.send(Action.ShuffleList(Group.All)) }.heightIn(min = 56.dp).padding(horizontal = 18.dp),
                Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
            ) {
                Pic(Ic.Shuffle, 24.dp, paint.onMain)
                Words(say.shuffle, 16.sp, FontWeight.SemiBold, paint.onMain)
            }
        }
    }
}

@Composable
private fun Songs(go: Go, room: PaddingValues, song: Long?) {
    val app = app
    val changes by app.changes.collectAsStateWithLifecycle()
    val list = asked(changes) { it.songs(Group.All) } ?: return
    if (list.songs.isEmpty()) return Nothing(list.empty.title, list.empty.about)
    SortLine(list.about, list.sort, Tab.SONGS)
    LazyColumn(Modifier.fillMaxSize(), contentPadding = room) {
        items(list.songs, key = { it.id }) { s ->
            ListSong(s, s.id == song, { go.menu(s.id) }) { app.send(Action.PlayList(Group.All, s.key)) }
        }
    }
}

@Composable
private fun Tiles(tab: Tab, go: Go, room: PaddingValues) {
    val changes by app.changes.collectAsStateWithLifecycle()
    val all = asked(changes) { it.tiles(tab) } ?: return
    if (all.tiles.isEmpty()) return Nothing(all.empty.title, all.empty.about)
    SortLine(all.about, all.sort, tab)
    LazyVerticalGrid(
        GridCells.Adaptive(150.dp), Modifier.fillMaxSize(),
        contentPadding = PaddingValues(16.dp, 0.dp, 16.dp, room.calculateBottomPadding()),
        horizontalArrangement = Arrangement.spacedBy(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp),
    ) { items(all.tiles) { AlbumTile(it, Modifier) { go.list(it.list) } } }
}

@Composable
private fun Rows(tab: Tab, go: Go, room: PaddingValues) {
    val changes by app.changes.collectAsStateWithLifecycle()
    val all = asked(changes) { it.tiles(tab) } ?: return
    if (all.tiles.isEmpty()) return Nothing(all.empty.title, all.empty.about)
    SortLine(all.about, all.sort, tab)
    LazyColumn(Modifier.fillMaxSize(), contentPadding = room) {
        items(all.tiles) { t ->
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 8.dp).clip(RoundedCornerShape(16.dp)).clickable { go.list(t.list) }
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

@Composable
private fun SortLine(about: String, sort: SortView?, tab: Tab) {
    val app = app
    var open by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(start = if (look.material) 16.dp else 20.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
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

// ── An album, an artist, a genre … ───────────────────────────────────────────

@Composable
fun ListPage(group: Group, go: Go, room: PaddingValues, song: Long?) {
    val app = app
    val changes by app.changes.collectAsStateWithLifecycle()
    val list = asked(changes, group) { it.songs(group) } ?: return
    val playlist = list.playlist
    val rich = group is Group.Album || group.isPerson || group is Group.Genre || group is Group.Year || playlist != null
    val moving = moving(list.songs) { it.key }
    fun move(from: Int, to: Int) = app.send(Action.MoveInPlaylist(moving.rows[to].key, to.toUInt()))
    val hero = group is Group.Album && !look.material && list.cover != null && space == Space.Phone && LocalConfiguration.current.screenHeightDp >= 500
    val columns = tileColumns()
    val buttons: @Composable () -> Unit = {
        if (list.songs.isNotEmpty() || list.folders.isNotEmpty()) Row(Modifier.fillMaxWidth().padding(if (look.material) 16.dp else 20.dp, 16.dp, if (look.material) 16.dp else 20.dp, 10.dp), Arrangement.spacedBy(8.dp)) {
            Pill(say.play, Ic.Play, Modifier.weight(1f), strong = true) { app.send(Action.PlayList(group, null)) }
            Pill(say.shuffle, Ic.Shuffle, Modifier.weight(1f)) { app.send(Action.ShuffleList(group)) }
        }
    }
    Box(Modifier.fillMaxSize()) {
        LazyColumn(Modifier.fillMaxSize(), moving.list, PaddingValues(bottom = room.calculateBottomPadding())) {
            item {
                if (hero) {
                    Box {
                        Cover(list.cover, 400.dp, RoundedCornerShape(0.dp), Modifier.fillMaxWidth().height(330.dp))
                        Column(
                            Modifier.padding(top = 290.dp).fillMaxWidth().clip(RoundedCornerShape(28.dp, 28.dp, 0.dp, 0.dp)).background(paint.back)
                                .padding(20.dp, 22.dp, 20.dp, 0.dp),
                        ) {
                            Words(list.title, 28.sp, FontWeight.SemiBold, lines = 3, modifier = Modifier.semantics { heading() })
                            Words(list.about, 14.sp, color = paint.quiet, lines = 2, modifier = Modifier.padding(top = 4.dp))
                            list.composers?.let { Composers(it, go) }
                        }
                    }
                } else Column(Modifier.statusBarsPadding()) {
                    if (rich) {
                        Gap(64.dp)
                        Row(Modifier.padding(horizontal = 16.dp), Arrangement.spacedBy(16.dp), Alignment.Bottom) {
                            val round = group.isPerson
                            if (playlist != null) Mosaic(playlist.covers, playlist.mark, 148.dp, cardShape)
                            else if (group is Group.Composer) Photo(group.name, list.cover, 148.dp)
                            else Cover(list.cover, 148.dp, if (round) CircleShape else cardShape, empty = if (round) Ic.Artist else Ic.Album)
                            Column(Modifier.padding(bottom = 4.dp)) {
                                Words(list.title, 26.sp, FontWeight.SemiBold, lines = 4, modifier = Modifier.semantics { heading() })
                                Words(list.about, 14.sp, color = paint.quiet, lines = 3, modifier = Modifier.padding(top = 6.dp))
                            }
                        }
                        list.composers?.let { Composers(it, go, Modifier.padding(16.dp, 8.dp, 16.dp, 0.dp)) }
                    } else {
                        BackBar(list.title, go::back)
                        Words(list.about, 14.sp, color = paint.quiet, modifier = Modifier.padding(horizontal = 20.dp))
                    }
                }
            }
            item { buttons() }
            items(list.folders.chunked(columns)) { TileLine(it, columns, go) }
            if (list.folders.isNotEmpty() && list.songs.isNotEmpty()) item { Heading(say.songsInFolder) }
            if (list.songs.isEmpty() && list.folders.isEmpty()) item { Nothing(list.empty.title, list.empty.about) }
            val sortable = playlist?.sortable == true
            itemsIndexed(moving.rows, key = { _, s -> s.key }) { i, s ->
                ListSong(
                    s, s.id == song || i == moving.held, { go.menu(s.id, s.key.takeIf { sortable }) }, if (sortable) movable(moving, i, ::move) else Modifier,
                    if (sortable) ({ Grip(moving, i, s.drag, ::move) }) else null,
                ) { app.send(Action.PlayList(group, s.key)) }
            }
        }
        if (rich) IconBtn(
            Ic.Back, say.back, Modifier.statusBarsPadding().padding(if (hero) 12.dp else 4.dp, 8.dp),
            back = if (hero) Color(0xbf0a0a0a) else Color.Transparent, color = if (hero) Color.White else paint.onBack, onClick = go::back,
        )
        if (group is Group.Album || group is Group.Composer) Box(Modifier.align(Alignment.TopEnd).statusBarsPadding().padding(if (hero) 12.dp else 4.dp, 8.dp)) {
            var open by remember { mutableStateOf(false) }
            IconBtn(Ic.More, say.more, back = if (hero) Color(0xbf0a0a0a) else Color.Transparent, color = if (hero) Color.White else paint.onBack) { open = true }
            if (group is Group.Composer) Menu(open, { open = false }, listOf(say.changePhoto)) { go.photo(group.name) }
            if (group is Group.Album) Menu(open, { open = false }, listOf(say.editTags)) { go.albumTags(group.name) }
        }
        if (playlist != null) Tasks(list.title, group, playlist, go, Modifier.align(Alignment.TopEnd).statusBarsPadding().padding(4.dp, 8.dp))
    }
}

/** What can be done with a playlist, behind its ⋮. */
@Composable
private fun Tasks(title: String, group: Group, p: PlaylistView, go: Go, modifier: Modifier) {
    val app = app
    var open by remember { mutableStateOf(false) }
    var doing by rememberSaveable { mutableStateOf<Task?>(null) }
    Box(modifier) {
        IconBtn(Ic.More, say.more) { open = true }
        Menu(open, { open = false }, p.tasks.map { it.name }) {
            when (val task = p.tasks[it].task) {
                Task.RULES -> go.rules(p.id)
                else -> doing = task
            }
        }
    }
    when (doing) {
        Task.RENAME -> NameDialog(say.renamePlaylist, say.save, title, { doing = null }) { app.send(Action.RenamePlaylist(p.id, it)) }
        Task.DELETE -> AskDialog(p.question, p.questionAbout, say.delete, say.cancel, { doing = null }) { go.back(); app.send(Action.DeletePlaylist(group)) }
        else -> {}
    }
}

// ── Search ───────────────────────────────────────────────────────────────────

@Composable
fun SearchPage(go: Go, room: PaddingValues, song: Long?) {
    val app = app
    val focus = LocalFocusManager.current
    var text by rememberSaveable { mutableStateOf("") }
    var only by rememberSaveable { mutableIntStateOf(0) }
    // Not on every letter.
    var settled by rememberSaveable { mutableStateOf("") }
    LaunchedEffect(text) { delay(pick.typingPauseMs.toLong()); settled = text }
    fun use(hit: Hit) {
        focus.clearFocus()
        app.send(Action.Searched(text))
        when (val f = hit.found) {
            is Found.Song -> app.send(Action.PlaySong(f.id))
            is Found.Songs -> go.list(f.list)
        }
    }
    Column(Modifier.padding(top = room.calculateTopPadding())) {
        SearchField(text, say.searchLabel, say.searchHint) { text = it }
        // Above the bar, or the keyboard.
        val keys = WindowInsets.ime.asPaddingValues().calculateBottomPadding()
        val below = PaddingValues(bottom = maxOf(room.calculateBottomPadding(), keys))
        if (settled.isBlank()) Recent(below) { text = it }
        else {
            Chips(pick.search.map { it.name }, only) { only = it }
            Results(settled, pick.search[only].only, below, song, ::use) { focus.clearFocus(); go.menu(it) }
        }
    }
}

@Composable
fun SearchField(text: String, name: String, hint: String, asked: FocusRequester? = null, onText: (String) -> Unit) {
    val focus = LocalFocusManager.current
    Row(
        Modifier.padding(16.dp, 12.dp).fillMaxWidth().heightIn(min = 56.dp).clip(if (look.material) CircleShape else RoundedCornerShape(16.dp))
            .background(if (look.material) paint.high else paint.card).padding(start = 18.dp, end = 4.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        Pic(Ic.Search, 22.dp, paint.quiet)
        BasicTextField(
            text, onText, Modifier.weight(1f).then(if (asked != null) Modifier.focusRequester(asked) else Modifier).semantics { contentDescription = name },
            textStyle = TextStyle(paint.onBack, 17.sp, FontWeight.Medium, fontFamily = face), singleLine = true,
            cursorBrush = SolidColor(paint.main), keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
            keyboardActions = KeyboardActions(onSearch = { focus.clearFocus() }),
            decorationBox = { field -> Box { if (text.isEmpty()) Words(hint, 17.sp, color = paint.quiet); field() } },
        )
        if (text.isNotEmpty()) IconBtn(Ic.Close, say.clear, pic = 20.dp, color = paint.quiet) { onText("") }
    }
}

@Composable
private fun Recent(room: PaddingValues, onPick: (String) -> Unit) {
    val recent = asked { it.recentSearches() }.orEmpty()
    LazyColumn(Modifier.fillMaxSize(), contentPadding = room) {
        if (recent.isNotEmpty()) item { Label(say.recentSearches) }
        items(recent) { r ->
            Row(
                Modifier.fillMaxWidth().clickable { onPick(r) }.heightIn(min = 52.dp).padding(horizontal = 20.dp),
                Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
            ) { Pic(Ic.Recent, 20.dp, paint.quiet); Words(r) }
        }
    }
}

@Composable
private fun Results(text: String, only: Kind?, room: PaddingValues, song: Long?, onUse: (Hit) -> Unit, onMenu: (Long) -> Unit) {
    val changes by app.changes.collectAsStateWithLifecycle()
    val found = asked(text, only, changes) { it.find(text, only) } ?: return
    LazyColumn(Modifier.fillMaxSize(), contentPadding = room) {
        val top = found.top
        if (top == null && found.more.isEmpty()) item { Nothing(say.nothingFound, say.nothingFoundAbout) }
        if (top != null) {
            item { Label(say.topResult) }
            item { TopHit(top) { onUse(top) } }
        }
        if (found.more.isNotEmpty()) item { Label(found.moreTitle) }
        items(found.more) { hit ->
            val id = (hit.found as? Found.Song)?.id
            val artist = (hit.found as? Found.Songs)?.list?.isPerson == true
            SongRow(hit.title, hit.about, hit.cover, active = id != null && id == song, round = artist, onHold = id?.let { { onMenu(it) } }, onClick = { onUse(hit) }) {
                if (id != null) IconBtn(Ic.More, hit.more, pic = 20.dp, color = paint.quiet) { onMenu(id) }
                else Box(Modifier.size(48.dp), Alignment.Center) { Pic(Ic.Right, 20.dp, paint.quiet) }
            }
        }
    }
}

@Composable
private fun Label(text: String) =
    Words(text, 14.sp, FontWeight.SemiBold, paint.quiet, Modifier.padding(20.dp, 18.dp, 20.dp, 8.dp).semantics { heading() })

@Composable
private fun TopHit(hit: Hit, onUse: () -> Unit) {
    val app = app
    val back = if (look.material) paint.soft else paint.card
    val color = if (look.material) paint.onSoft else paint.onBack
    Row(
        Modifier.padding(horizontal = 16.dp).fillMaxWidth().clip(cardShape).background(back).clickable(onClick = onUse).padding(14.dp),
        Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
    ) {
        Cover(hit.cover, 84.dp, RoundedCornerShape(if (look.material) 18.dp else 10.dp))
        Column(Modifier.weight(1f)) {
            Words(hit.title, 19.sp, FontWeight.SemiBold, color, lines = 2)
            Words(hit.about, 14.sp, color = color, lines = 2)
        }
        IconBtn(
            Ic.Play, hit.play, size = 52.dp, back = paint.main, color = paint.onMain, filled = true,
            shape = if (look.material) RoundedCornerShape(18.dp) else CircleShape,
        ) {
            when (val f = hit.found) {
                is Found.Song -> onUse()
                is Found.Songs -> app.send(Action.PlayList(f.list, null))
            }
        }
    }
}

// ── Settings ─────────────────────────────────────────────────────────────────

@Composable
fun SettingsPage(go: Go, room: PaddingValues) {
    val app = app
    val hearts by app.hearts.collectAsStateWithLifecycle()
    val lastfm = asked(hearts) { it.lastfm() }
    var resetting by rememberSaveable { mutableStateOf(false) }
    val more: @Composable () -> Unit = { Pic(Ic.Right, 20.dp, paint.quiet) }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(room)) {
        BackBar(say.settings, go::back)
        Gap(8.dp)
        val rows = listOfNotNull<@Composable () -> Unit>(
            { SettingRow(Ic.Palette, say.appearance, say.appearanceAbout, go::appearance, end = more) },
            { SettingRow(Ic.Library, say.library, say.libraryAbout, go::library, end = more) },
            { SettingRow(Ic.Sound, say.sound, say.soundAbout, go::sound, end = more) },
            { SettingRow(Ic.Lyrics, say.lyrics, say.lyricsAbout, go::lyricSettings, end = more) },
            { SettingRow(Ic.Image, say.covers, say.coversAbout, go::covers, end = more) },
            if (lastfm?.available == true) ({ SettingRow(Ic.Lastfm, say.lastfm, if (lastfm.step == LastfmStep.CONNECTED) lastfm.title else say.lastfmAbout, go::lastfm, end = more) }) else null,
        )
        Together(*rows.toTypedArray())
        Gap(12.dp)
        val books = app.books.collectAsStateWithLifecycle().value == true
        val switch: @Composable () -> Unit = {
            SwitchRow(Ic.Book, say.books, if (books) say.booksOnAbout else say.booksAbout, books) { app.send(Action.Book(BookAction.Turn(it))) }
        }
        if (books) Together(switch, { SettingRow(Ic.Right, say.openBooks, null, go::books) }) else Together(switch)
        Gap(12.dp)
        val news = updates()
        val reset: @Composable () -> Unit = { SettingRow(Ic.Stats, say.resetStats, say.resetStatsAbout, { resetting = true }) }
        if (news != null) Together({ SettingRow(Ic.Refresh, say.updates, news.said, go::updates, end = more) }, reset) else Together(reset)
        if (resetting) AskDialog(say.resetStatsQuestion, say.resetStatsWarning, say.resetStats, say.cancel, { resetting = false }) { app.send(Action.ResetStats) }
        Words(say.version, 13.sp, color = paint.quiet, modifier = Modifier.padding(20.dp, 20.dp))
    }
}
