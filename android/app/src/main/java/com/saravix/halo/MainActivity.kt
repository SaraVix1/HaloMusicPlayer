package com.saravix.halo

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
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
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Snackbar
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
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
import androidx.core.view.WindowCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.saravix.halo.ui.AppearancePage
import com.saravix.halo.ui.DetailsSheet
import com.saravix.halo.ui.Dock
import com.saravix.halo.ui.Go
import com.saravix.halo.ui.HomePage
import com.saravix.halo.ui.LastfmPage
import com.saravix.halo.ui.LibraryPage
import com.saravix.halo.ui.ListPage
import com.saravix.halo.ui.LyricSettingsPage
import com.saravix.halo.ui.LyricsPage
import com.saravix.halo.ui.PlayerPage
import com.saravix.halo.ui.PlaylistSheet
import com.saravix.halo.ui.PlaylistsPage
import com.saravix.halo.ui.RulesPage
import com.saravix.halo.ui.SearchPage
import com.saravix.halo.ui.SettingsPage
import com.saravix.halo.ui.SleepSheet
import com.saravix.halo.ui.SongSheet
import com.saravix.halo.ui.SoundPage
import com.saravix.halo.ui.Themed
import com.saravix.halo.ui.UpNextPage
import com.saravix.halo.ui.Welcome
import com.saravix.halo.ui.asked
import com.saravix.halo.ui.paint
import com.saravix.halo.ui.say
import kotlinx.coroutines.launch
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.Group
import uniffi.halo_ffi.MainPage
import uniffi.halo_ffi.Phone

class MainActivity : ComponentActivity() {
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

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        setContent { Root(application as App, allowed) { ask.launch(permission) } }
    }

    override fun onStart() {
        super.onStart()
        // Every time: Android ends the service of an app that waits in the background, and nothing else brings it back.
        startService(Intent(this, PlaybackService::class.java))
    }

    override fun onResume() {
        super.onResume()
        allowed = checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED
    }

    fun barsOn(dark: Boolean) = WindowCompat.getInsetsController(window, window.decorView).run {
        isAppearanceLightStatusBars = !dark
        isAppearanceLightNavigationBars = !dark
    }
}

@Composable
private fun Root(app: App, allowed: Boolean, ask: () -> Unit) {
    val context = LocalContext.current
    val dark = isSystemInDarkTheme()
    val looks by app.looks.collectAsStateWithLifecycle()
    // (A new wallpaper changes the configuration.)
    val phone = remember(LocalConfiguration.current) {
        Phone(Build.MANUFACTURER, dark, context.getColor(android.R.color.system_accent1_500).toUInt())
    }
    val look = asked(looks, phone) { it.look(phone) } ?: return
    SideEffect { (context as MainActivity).barsOn(look.dark) }

    val halo by app.halo.collectAsStateWithLifecycle()
    LaunchedEffect(halo, allowed) {
        if (allowed) halo?.send(Action.MusicAllowed(Environment.getExternalStorageDirectory().path))
    }
    Themed(look) { if (allowed) Pages(app) else Welcome(ask) }
}

/** The main pages, one on the other: each is a word, and what it shows. */
private const val MAIN = "main"
private const val SETTINGS = "settings"
private const val APPEARANCE = "appearance"
private const val LYRICS = "lyrics"
private const val SOUND = "sound"
private const val LASTFM = "lastfm"
private const val RULES = "rules:"

private fun Group.key() = when (this) {
    is Group.Album -> "album:$name"
    is Group.Artist -> "artist:$name"
    is Group.Genre -> "genre:$name"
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
        "played" -> Group.RecentlyPlayed
        "most" -> Group.MostPlayed
        "added" -> Group.RecentlyAdded
        "playlist" -> Group.Playlist(name.toLong())
        "smart" -> Group.Smart(name.toLong())
        else -> Group.All
    }
}

@Composable
private fun Pages(app: App) {
    var tab by rememberSaveable { mutableStateOf(MainPage.HOME) }
    var open by rememberSaveable { mutableStateOf(listOf(MAIN)) }
    var player by rememberSaveable { mutableStateOf(false) }
    var upNext by rememberSaveable { mutableStateOf(false) }
    var menu by rememberSaveable { mutableStateOf<Pair<Long, Long?>?>(null) }
    var adding by rememberSaveable { mutableStateOf<Long?>(null) }
    var lyrics by rememberSaveable { mutableStateOf(false) }
    /** Whose lyrics; null: the playing song's, whichever that is. */
    var sung by rememberSaveable { mutableStateOf<Long?>(null) }
    var sleep by rememberSaveable { mutableStateOf(false) }
    var details by rememberSaveable { mutableStateOf<Long?>(null) }
    val kept = rememberSaveableStateHolder()
    val go = remember {
        object : Go {
            fun to(page: String) { if (open.last() != page) open = open + page; player = false; upNext = false; lyrics = false }
            override fun list(group: Group) = to(group.key())
            override fun settings() = to(SETTINGS)
            override fun appearance() = to(APPEARANCE)
            override fun back() { if (open.size > 1) open = open.dropLast(1) }
            override fun menu(song: Long, row: Long?) { menu = song to row }
            override fun rules(id: Long) = to("$RULES$id")
            override fun lyricSettings() = to(LYRICS)
            override fun sound() = to(SOUND)
            override fun sleep() { sleep = true }
            override fun lastfm() = to(LASTFM)
            override fun details(song: Long) { details = song }
            override fun lyrics(song: Long) { sung = song.takeIf { it != app.player.value?.now?.song }; lyrics = true }
            override fun addTo(song: Long) { adding = song }
        }
    }
    BackHandler(open.size > 1 || tab != MainPage.HOME) { if (open.size > 1) go.back() else tab = MainPage.HOME }
    LaunchedEffect(Unit) {
        for ((list, rules) in app.opens) {
            go.list(list)
            if (rules && list is Group.Smart) go.rules(list.id)
        }
    }

    val context = LocalContext.current
    val noBrowser = say.noBrowser
    LaunchedEffect(Unit) {
        for (link in app.links) try {
            context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(link)))
        } catch (_: ActivityNotFoundException) {
            app.notes.trySend(noBrowser)
        }
    }

    val controls by app.controls.collectAsStateWithLifecycle()
    val song = controls?.now?.song
    val playing = controls?.isPlaying == true
    val density = LocalDensity.current
    var dock by remember { mutableIntStateOf(0) }
    val bars = WindowInsets.systemBars.asPaddingValues()
    val room = PaddingValues(top = bars.calculateTopPadding(), bottom = with(density) { dock.toDp() } + 12.dp)
    val notes = remember { SnackbarHostState() }
    LaunchedEffect(Unit) { for (note in app.notes) notes.showSnackbar(note) }

    Box(Modifier.fillMaxSize().background(paint.back)) {
        val page = open.last()
        kept.SaveableStateProvider(if (page == MAIN) "$MAIN$tab" else "${open.size}$page") {
            when (page) {
                MAIN -> when (tab) {
                    MainPage.HOME -> HomePage(go, room, playing, song)
                    MainPage.LIBRARY -> LibraryPage(go, room, song)
                    MainPage.PLAYLISTS -> PlaylistsPage(go, room)
                    MainPage.SEARCH -> SearchPage(go, room, song)
                }
                SETTINGS -> SettingsPage(go, room)
                APPEARANCE -> AppearancePage(go, room)
                LYRICS -> LyricSettingsPage(go, room)
                SOUND -> SoundPage(go, room)
                LASTFM -> LastfmPage(go, room)
                else -> if (page.startsWith(RULES)) RulesPage(page.removePrefix(RULES).toLong(), go, room) else ListPage(group(page), go, room, song)
            }
        }
        Dock(tab, { tab = it; open = listOf(MAIN) }, { player = true }, Modifier.align(Alignment.BottomCenter).onSizeChanged { dock = it.height })
        AnimatedVisibility(player, enter = slideInVertically { it }, exit = slideOutVertically { it }) {
            BackHandler { player = false }
            PlayerPage({ player = false }, { menu = it to null }, { upNext = true }, { sleep = true }) { sung = null; lyrics = true }
        }
        AnimatedVisibility(upNext, enter = slideInVertically { it }, exit = slideOutVertically { it }) {
            BackHandler { upNext = false }
            UpNextPage { upNext = false }
        }
        AnimatedVisibility(lyrics, enter = slideInVertically { it }, exit = slideOutVertically { it }) {
            LyricsPage(sung, go::lyricSettings) { lyrics = false }
        }
        menu?.let { (song, row) -> SongSheet(song, row, go) { menu = null } }
        if (sleep) SleepSheet { sleep = false }
        details?.let { DetailsSheet(it) { details = null } }
        adding?.let { PlaylistSheet(it) { adding = null } }
        SnackbarHost(notes, Modifier.align(Alignment.BottomCenter).padding(bottom = room.calculateBottomPadding())) {
            Snackbar(it, shape = RoundedCornerShape(16.dp), containerColor = paint.onBack, contentColor = paint.back)
        }
    }
}
