package com.saravix.halo

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.os.storage.StorageManager
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Snackbar
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import androidx.core.content.IntentCompat
import androidx.core.view.WindowCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import com.saravix.halo.ui.AppearancePage
import com.saravix.halo.ui.Books
import com.saravix.halo.ui.DetailsSheet
import com.saravix.halo.ui.CoversPage
import com.saravix.halo.ui.Dock
import com.saravix.halo.ui.Go
import com.saravix.halo.ui.HomePage
import com.saravix.halo.ui.LastfmPage
import com.saravix.halo.ui.LibraryPage
import com.saravix.halo.ui.LibrarySettingsPage
import com.saravix.halo.ui.LibraryTabsPage
import com.saravix.halo.ui.ListPage
import com.saravix.halo.ui.LyricSettingsPage
import com.saravix.halo.ui.LyricsPage
import com.saravix.halo.ui.LocalPicking
import com.saravix.halo.ui.PhotoPage
import com.saravix.halo.ui.PickActions
import com.saravix.halo.ui.Picking
import com.saravix.halo.ui.PlayerPage
import com.saravix.halo.ui.PlaylistSheet
import com.saravix.halo.ui.PlaylistsPage
import com.saravix.halo.ui.RulesPage
import com.saravix.halo.ui.SearchPage
import com.saravix.halo.ui.SettingsPage
import com.saravix.halo.ui.SleepSheet
import com.saravix.halo.ui.SongSheet
import com.saravix.halo.ui.SoundPage
import com.saravix.halo.ui.TagsPage
import com.saravix.halo.ui.Themed
import com.saravix.halo.ui.UpNextPage
import com.saravix.halo.ui.UpdatesPage
import com.saravix.halo.ui.Welcome
import com.saravix.halo.ui.app
import com.saravix.halo.ui.asked
import com.saravix.halo.ui.paint
import com.saravix.halo.ui.say
import com.saravix.halo.ui.space
import com.saravix.halo.ui.sideWidth
import com.saravix.halo.ui.barWidth
import com.saravix.halo.ui.Space
import com.saravix.halo.ui.SidePlayer
import com.saravix.halo.ui.SideBar
import com.saravix.halo.ui.READABLE
import com.saravix.halo.ui.LocalPageWidth
import java.io.File
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.Group
import uniffi.halo_ffi.Halo
import uniffi.halo_ffi.Handed
import uniffi.halo_ffi.MainPage
import uniffi.halo_ffi.TagTarget
import uniffi.halo_ffi.UpdateAction
import uniffi.halo_ffi.openedForPlaying

/** The notification's tap: open what plays. */
const val PLAYING = "com.saravix.halo.playing"

/** Halo: the music. */
class MainActivity : HaloActivity(books = false)

/** Halo Books: the audiobooks, with an icon and a card of their own. */
class BooksActivity : HaloActivity(books = true)

abstract class HaloActivity(private val books: Boolean) : ComponentActivity() {
    private val permission =
        if (Build.VERSION.SDK_INT >= 33) Manifest.permission.READ_MEDIA_AUDIO else Manifest.permission.READ_EXTERNAL_STORAGE
    private var allowed by mutableStateOf(false)
    private val ask = registerForActivityResult(ActivityResultContracts.RequestPermission()) {
        allowed = it
        // Refused for good: Android no longer asks, only its settings help.
        if (!it && !shouldShowRequestPermissionRationale(permission)) {
            startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))
        }
    }

    private val writes = registerForActivityResult(ActivityResultContracts.StartIntentSenderForResult()) {
        (application as App).send(Action.MayWrite(it.resultCode == RESULT_OK))
    }

    /** Android's own question, once for all of them. */
    private suspend fun askToWrite(paths: List<String>) {
        val files = withContext(Dispatchers.IO) { paths.mapNotNull(::known) }
        try {
            writes.launch(IntentSenderRequest.Builder(MediaStore.createWriteRequest(contentResolver, files)).build())
        } catch (_: IllegalArgumentException) {
            // Not files Android asks about: Halo says which it can't change.
            (application as App).send(Action.MayWrite(true))
        }
    }

    private fun known(path: String): Uri? {
        val all = MediaStore.Audio.Media.EXTERNAL_CONTENT_URI
        return contentResolver.query(all, arrayOf(MediaStore.MediaColumns._ID), "${MediaStore.MediaColumns.DATA}=?", arrayOf(path), null)
            ?.use { if (it.moveToFirst()) android.content.ContentUris.withAppendedId(all, it.getLong(0)) else null }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null && meansTheOther(intent)) {
            passOn = ::finishAndRemoveTask
            return
        }
        lifecycleScope.launch { repeatOnLifecycle(Lifecycle.State.RESUMED) { for (paths in (application as App).asks) askToWrite(paths) } }
        if (!books) lifecycleScope.launch { repeatOnLifecycle(Lifecycle.State.RESUMED) { for (ask in (application as App).confirms) startActivity(ask) } }
        // Turned off in Halo: its card goes too.
        if (books) lifecycleScope.launch { (application as App).books.first { it == false }; finishAndRemoveTask() }
        if (savedInstanceState == null) take(intent)
        setContent { Root(application as App, books, allowed) { ask.launch(permission) } }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        // (Halo wasn't on the screen: Back shouldn't lead to it.)
        val waited = !seen
        if (meansTheOther(intent)) passOn = { if (waited) moveTaskToBack(true) } else take(intent)
    }

    /** Open the other app, then do this. Only once this one is on the screen: Android blocks it before. */
    private var passOn: (() -> Unit)? = null
    private var seen = false

    /** Android means what plays, but that is the other one of the two apps. */
    private fun meansTheOther(intent: Intent): Boolean {
        if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return false
        // (Home screens say where the icon is.)
        val icon = !books && intent.hasCategory(Intent.CATEGORY_LAUNCHER) && intent.sourceBounds == null
        if (intent.action != PLAYING && !(icon && openedForPlaying(referrer?.host))) return false
        val playing = (application as App).controls.value ?: return false
        return (playing.book != null) != books
    }

    /** "Open with" and "Share". */
    private fun take(intent: Intent) {
        // (From the list of recent apps, Android gives the old one again.)
        if (books || intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
        val files = when (intent.action) {
            Intent.ACTION_VIEW -> listOfNotNull(intent.data)
            Intent.ACTION_SEND -> listOfNotNull(IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java))
            Intent.ACTION_SEND_MULTIPLE -> IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
            else -> emptyList()
        }
        if (files.isNotEmpty()) (application as App).handed.trySend(files)
    }

    override fun onStart() {
        super.onStart()
        // Every time: Android ends the service of an app that waits in the background, and nothing else brings it back.
        startService(Intent(this, PlaybackService::class.java))
    }

    override fun onStop() {
        super.onStop()
        seen = false
    }

    override fun onResume() {
        super.onResume()
        seen = true
        passOn?.let { then ->
            passOn = null
            startActivity(Intent(this, if (books) MainActivity::class.java else BooksActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            then()
        }
        allowed = checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED
    }

    fun barsOn(dark: Boolean) = WindowCompat.getInsetsController(window, window.decorView).run {
        isAppearanceLightStatusBars = !dark
        isAppearanceLightNavigationBars = !dark
    }
}

@Composable
private fun Root(app: App, books: Boolean, allowed: Boolean, ask: () -> Unit) {
    val context = LocalContext.current
    val dark = isSystemInDarkTheme()
    val looks by app.looks.collectAsStateWithLifecycle()
    // (A new wallpaper changes the configuration.)
    val phone = remember(LocalConfiguration.current) { app.phone(dark) }
    val look = asked(looks, phone) { it.look(phone, books) } ?: return
    SideEffect { (context as HaloActivity).barsOn(look.dark) }

    val halo by app.halo.collectAsStateWithLifecycle()
    val getting = say.gettingSong
    LaunchedEffect(halo, allowed) {
        val h = halo ?: return@LaunchedEffect
        if (!allowed) return@LaunchedEffect
        val cards = context.getSystemService(StorageManager::class.java).storageVolumes.filter { !it.isPrimary }.mapNotNull { it.directory?.path }
        h.send(Action.MusicAllowed(Environment.getExternalStorageDirectory().path, cards))
        if (!books) for (files in app.handed) {
            val slow = launch { delay(1000); app.tell(getting) }
            // (Turning the phone must not stop it halfway.)
            withContext(NonCancellable + Dispatchers.IO) {
                runCatching { h.open(files.map { app.handed(it, h) }) }.onFailure { app.tell(it.message.orEmpty()) }
            }
            slow.cancel()
        }
    }
    Themed(look) { if (!allowed) Welcome(ask) else if (books) Books(app) else Pages(app) }
}

/** A song another app gives: its own file, if Android's index of songs has it, else a copy. */
private fun Context.handed(uri: Uri, halo: Halo): Handed {
    var name = uri.lastPathSegment.orEmpty().substringAfterLast('/')
    var size: Long? = null
    runCatching {
        contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use {
            if (it.moveToFirst()) {
                it.getString(0)?.let { n -> name = n }
                if (!it.isNull(1)) size = it.getLong(1)
            }
        }
    }
    val path = if (uri.scheme == "file") uri.path else size?.let { indexed(name, it) }
    val kind = contentResolver.getType(uri).orEmpty()
    if (path != null && File(path).canRead()) return Handed(path, null, name, kind)
    val copy = runCatching {
        halo.copyPlace().also { to -> contentResolver.openInputStream(uri)!!.use { from -> File(to).outputStream().use { from.copyTo(it) } } }
    }.getOrNull()
    return Handed(null, copy, name, kind)
}

private fun Context.indexed(name: String, size: Long): String? = contentResolver.query(
    MediaStore.Audio.Media.EXTERNAL_CONTENT_URI, arrayOf(MediaStore.MediaColumns.DATA),
    listOf(MediaStore.MediaColumns.DISPLAY_NAME, MediaStore.MediaColumns.SIZE).joinToString(" and ") { "$it=?" }, arrayOf(name, "$size"), null,
)?.use { if (it.moveToFirst()) it.getString(0) else null }

/** The main pages, one on the other: each is a word, and what it shows. */
private const val MAIN = "main"
private const val SETTINGS = "settings"
private const val APPEARANCE = "appearance"
private const val LYRICS = "lyrics"
private const val SOUND = "sound"
private const val LASTFM = "lastfm"
private const val COVERS = "covers"
private const val LIBRARY = "library"
private const val TABS = "tabs"
private const val UPDATES = "updates"
private const val RULES = "rules:"
private const val TAGS = "tags:"
private const val PHOTO = "photo:"
/** What the settings lead to. */
private val SET_UP = setOf(SETTINGS, APPEARANCE, LYRICS, SOUND, LASTFM, COVERS, LIBRARY, TABS, UPDATES)

private fun Group.key() = when (this) {
    is Group.Album -> "album:$name"
    is Group.Artist -> "artist:$name"
    is Group.Genre -> "genre:$name"
    is Group.Composer -> "composer:$name"
    is Group.AlbumArtist -> "albumartist:$name"
    is Group.Year -> "year:$year"
    is Group.Folder -> "folder:$path"
    Group.All -> "all:"
    Group.RecentlyPlayed -> "played:"
    Group.MostPlayed -> "most:"
    Group.RecentlyAdded -> "added:"
    is Group.Playlist -> "playlist:$id"
    is Group.Smart -> "smart:$id"
}

private fun group(key: String): Group {
    val name = key.substringAfter(':')
    return when (key.substringBefore(':')) {
        "album" -> Group.Album(name)
        "artist" -> Group.Artist(name)
        "genre" -> Group.Genre(name)
        "composer" -> Group.Composer(name)
        "albumartist" -> Group.AlbumArtist(name)
        "year" -> Group.Year(name.toLong())
        "folder" -> Group.Folder(name)
        "played" -> Group.RecentlyPlayed
        "most" -> Group.MostPlayed
        "added" -> Group.RecentlyAdded
        "playlist" -> Group.Playlist(name.toLong())
        "smart" -> Group.Smart(name.toLong())
        else -> Group.All
    }
}

private fun edited(key: String) =
    if (key.startsWith("song:")) TagTarget.Song(key.substringAfter(':').toLong()) else TagTarget.Album(key.substringAfter(':'))

@Composable
private fun Pages(app: App) {
    var tab by rememberSaveable { mutableStateOf(MainPage.HOME) }
    var open by rememberSaveable { mutableStateOf(listOf(MAIN)) }
    var player by rememberSaveable { mutableStateOf(false) }
    var upNext by rememberSaveable { mutableStateOf(false) }
    var menu by rememberSaveable { mutableStateOf<Pair<Long, Long?>?>(null) }
    var adding by rememberSaveable { mutableStateOf<List<Long>?>(null) }
    val picking = rememberSaveable(saver = Picking.saver) { Picking() }
    var lyrics by rememberSaveable { mutableStateOf(false) }
    /** Whose lyrics; null: the playing song's, whichever that is. */
    var sung by rememberSaveable { mutableStateOf<Long?>(null) }
    /** To search other lyrics (1), or to edit them (2); see LyricsPage. */
    var lyricsPart by rememberSaveable { mutableIntStateOf(0) }
    /** Beside a wide page: "Up next" (0) or the lyrics (1). */
    var beside by rememberSaveable { mutableIntStateOf(0) }
    var sleep by rememberSaveable { mutableStateOf(false) }
    var details by rememberSaveable { mutableStateOf<Long?>(null) }
    val halo by app.halo.collectAsStateWithLifecycle()
    val life = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(halo) { if (BuildConfig.UPDATES) life.repeatOnLifecycle(Lifecycle.State.STARTED) { app.send(Action.Update(UpdateAction.Opened)) } }
    val kept = rememberSaveableStateHolder()
    val context = LocalContext.current
    val go = remember {
        object : Go {
            fun to(page: String) { if (open.last() != page) open = open + page; player = false; upNext = false; lyrics = false }
            override fun list(group: Group) = to(group.key())
            override fun settings() = to(SETTINGS)
            override fun appearance() = to(APPEARANCE)
            override fun updates() = to(UPDATES)
            override fun back() {
                if (open.size == 1) return
                // Opened again, it starts anew.
                kept.removeState("${open.size}${open.last()}")
                open = open.dropLast(1)
            }
            override fun menu(song: Long, row: Long?) { menu = song to row }
            override fun rules(id: Long) = to("$RULES$id")
            override fun lyricSettings() = to(LYRICS)
            override fun sound() = to(SOUND)
            override fun sleep() { sleep = true }
            override fun lastfm() = to(LASTFM)
            override fun covers() = to(COVERS)
            override fun library() = to(LIBRARY)
            override fun tabs() = to(TABS)
            override fun photo(composer: String) = to("$PHOTO$composer")
            override fun tags(song: Long) = to("${TAGS}song:$song")
            override fun albumTags(name: String) = to("${TAGS}album:$name")
            override fun books() = context.startActivity(Intent(context, BooksActivity::class.java))
            override fun details(song: Long) { details = song }
            override fun lyrics(song: Long) { lyricsPart = 0; sung = song.takeIf { it != app.player.value?.now?.song }; lyrics = true }
            override fun addTo(songs: List<Long>) { adding = songs }
        }
    }
    BackHandler(open.size > 1 || tab != MainPage.HOME) { if (open.size > 1) go.back() else tab = MainPage.HOME }
    LaunchedEffect(Unit) {
        for ((list, rules) in app.opens) {
            go.list(list)
            if (rules && list is Group.Smart) go.rules(list.id)
        }
    }

    LaunchedEffect(Unit) {
        for (book in app.shows) if (book) go.books() else {
            menu = null
            upNext = false
            lyrics = false
            player = true
        }
    }

    LaunchedEffect(Unit) { for (m in app.moves) open = open.map { if (it == Group.Album(m.from).key()) Group.Album(m.to).key() else it } }

    val noBrowser = say.noBrowser
    LaunchedEffect(Unit) {
        for (link in app.links) try {
            context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(link)))
        } catch (_: ActivityNotFoundException) {
            app.tell(noBrowser)
        }
    }

    // (Not as often as the position moves.)
    val now by remember { app.player.map { it?.now?.song to (it?.isPlaying == true) }.distinctUntilChanged() }.collectAsStateWithLifecycle(null to false)
    val (song, playing) = now
    val density = LocalDensity.current
    var dock by remember { mutableIntStateOf(0) }
    val edge = WindowInsets.systemBars.asPaddingValues()
    val page = open.last()
    // (In an editor, leaving asks first: nothing else leads away.)
    val editor = page.startsWith(RULES) || page.startsWith(TAGS) || page.startsWith(PHOTO)
    val space = space
    val wide = space == Space.Wide
    LaunchedEffect(page, tab) { picking.at(if (page == MAIN) "$MAIN$tab" else "${open.size}$page") }
    val docked = !editor && !wide || picking.on
    val room = PaddingValues(top = edge.calculateTopPadding(), bottom = maxOf(edge.calculateBottomPadding(), if (docked) with(density) { dock.toDp() } else 0.dp) + 12.dp)
    val start = if (space == Space.Phone || editor) 0.dp else barWidth
    val end = if (wide && !editor && song != null) sideWidth else 0.dp
    // Beside the page there are the lyrics already.
    LaunchedEffect(wide, lyrics, sung) { if (wide && lyrics && sung == null) { beside = 1; lyrics = false } }

    Box(Modifier.fillMaxSize().background(paint.back)) {
        Box(Modifier.padding(start = start, end = end).fillMaxSize()) {
            // (Lists and covers take all the room; what is read does not.)
            val read = space != Space.Phone && (editor || page in SET_UP)
            CompositionLocalProvider(LocalPageWidth provides LocalConfiguration.current.screenWidthDp - (start + end).value.toInt(), LocalPicking provides picking) {
                Box(Modifier.align(Alignment.TopCenter).then(if (read) Modifier.widthIn(max = READABLE) else Modifier).fillMaxSize()) {
                    kept.SaveableStateProvider(if (page == MAIN) "$MAIN$tab" else "${open.size}$page") {
                        when (page) {
                            MAIN -> when (tab) {
                                MainPage.HOME -> HomePage(go, room, playing, song)
                                MainPage.LIBRARY -> LibraryPage(go, room, song)
                                MainPage.PLAYLISTS -> PlaylistsPage(go, room)
                                MainPage.SEARCH -> SearchPage(go, room, song)
                            }
                            SETTINGS -> SettingsPage(go, room)
                            APPEARANCE -> AppearancePage(go::back, room)
                            UPDATES -> UpdatesPage(go::back, room)
                            LYRICS -> LyricSettingsPage(go, room)
                            SOUND -> SoundPage(books = false, go::back, room)
                            LASTFM -> LastfmPage(go, room)
                            COVERS -> CoversPage(go, room)
                            LIBRARY -> LibrarySettingsPage(go, room)
                            TABS -> LibraryTabsPage(go::back, room)
                            else -> when {
                                page.startsWith(RULES) -> RulesPage(page.removePrefix(RULES).toLong(), go, room)
                                page.startsWith(TAGS) -> TagsPage(edited(page.removePrefix(TAGS)), go::back, room)
                                page.startsWith(PHOTO) -> PhotoPage(page.removePrefix(PHOTO), go::back, room)
                                else -> ListPage(group(page), go, room, song)
                            }
                        }
                    }
                }
            }
            if (docked) Box(Modifier.align(Alignment.BottomCenter).onSizeChanged { dock = it.height }) {
                if (picking.on) PickActions(picking, go::addTo, Modifier)
                else Dock(tab, { tab = it; open = listOf(MAIN) }, { player = true }, Modifier, pages = space == Space.Phone)
            }
        }
        if (start > 0.dp) SideBar(tab.takeIf { page !in SET_UP }, { tab = it; open = listOf(MAIN); player = false }, { open = listOf(MAIN, SETTINGS); player = false }, Modifier.align(Alignment.TopStart))
        if (end > 0.dp) SidePlayer(beside, { beside = it }, go, { lyricsPart = it; sung = song; lyrics = true }, Modifier.align(Alignment.TopEnd))
        AnimatedVisibility(player && !wide, enter = slideInVertically { it }, exit = slideOutVertically { it }) {
            BackHandler { player = false }
            PlayerPage({ player = false }, { menu = it to null }, { upNext = true }, { sleep = true }) { sung = null; lyricsPart = 0; lyrics = true }
        }
        AnimatedVisibility(upNext && !wide, enter = slideInVertically { it }, exit = slideOutVertically { it }) {
            BackHandler { upNext = false }
            UpNextPage { upNext = false }
        }
        AnimatedVisibility(lyrics, if (wide) Modifier.padding(start = start, end = end) else Modifier, enter = slideInVertically { it }, exit = slideOutVertically { it }) {
            LyricsPage(sung, go::lyricSettings, lyricsPart) { lyrics = false }
        }
        menu?.let { (song, row) -> SongSheet(song, row, go) { menu = null } }
        if (sleep) SleepSheet { sleep = false }
        details?.let { DetailsSheet(it) { details = null } }
        adding?.let { PlaylistSheet(it, picking::end) { adding = null } }
        Notes(Modifier.align(Alignment.BottomCenter).padding(start = start, end = end, bottom = room.calculateBottomPadding()).widthIn(max = READABLE))
    }
}

/** What there is to tell, in the app that is in front. */
@Composable
fun Notes(modifier: Modifier) {
    val app = app
    val notes = remember { SnackbarHostState() }
    val undoText = say.undo
    val life = LocalLifecycleOwner.current.lifecycle
    LaunchedEffect(Unit) { life.repeatOnLifecycle(Lifecycle.State.RESUMED) { for (note in app.notes) {
        val undo = note.undo
        // (With something to tap, it stays longer.)
        val tapped = notes.showSnackbar(note.text, if (undo != null) undoText else null, duration = if (undo != null || note.text.length > 80) SnackbarDuration.Long else SnackbarDuration.Short)
        if (undo != null && tapped == SnackbarResult.ActionPerformed) app.send(Action.UndoTags(undo))
    } } }
    SnackbarHost(notes, modifier) { Snackbar(it, shape = RoundedCornerShape(16.dp), containerColor = paint.onBack, contentColor = paint.back, actionColor = paint.back) }
}
