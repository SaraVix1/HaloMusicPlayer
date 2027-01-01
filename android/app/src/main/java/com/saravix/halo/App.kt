package com.saravix.halo

import android.app.Application
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import java.io.File
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.BookNow
import uniffi.halo_ffi.Group
import uniffi.halo_ffi.Halo
import uniffi.halo_ffi.JumpView
import uniffi.halo_ffi.Listener
import uniffi.halo_ffi.Moved
import uniffi.halo_ffi.Phone
import uniffi.halo_ffi.Places
import uniffi.halo_ffi.PlayerView
import uniffi.halo_ffi.Scanning
import uniffi.halo_ffi.Written

/** [undo]: the save that a button beside it takes back. */
class Note(val text: String, val undo: Long? = null)

/** Holds what Rust reports, for the screens and Android's controls. No decisions here. */
class App : Application(), Listener {
    /** Null until the library is open. */
    val halo = MutableStateFlow<Halo?>(null)
    val player = MutableStateFlow<PlayerView?>(null)
    val controls = MutableStateFlow<PlayerView?>(null)
    /** Halo Books: the book that plays or was last heard. */
    val book = MutableStateFlow<BookNow?>(null)
    /** Counts up when a book, its progress or a setting about books changed. */
    val shelf = MutableStateFlow(0)
    /** Halo Books is there; null until Rust says. */
    val books = MutableStateFlow<Boolean?>(null)
    /** How to play another file of a book; null: nothing to ask. */
    val question = MutableStateFlow<JumpView?>(null)
    /** Counts up when the library changed. */
    val changes = MutableStateFlow(0)
    /** Counts up when "Up next" changed. */
    val queue = MutableStateFlow(0)
    /** Counts up when the look or its colours changed. */
    val looks = MutableStateFlow(0)
    /** Counts up when the equalizer or the output changed. */
    val sounds = MutableStateFlow(0)
    /** Counts up when the sleep timer started or ended. */
    val sleeps = MutableStateFlow(0)
    /** Counts up when something changed at Last.fm. */
    val hearts = MutableStateFlow(0)
    val scanning = MutableStateFlow<Scanning?>(null)
    /** New playlists to show; true: with the rule editor. */
    val opens = Channel<Pair<Group, Boolean>>(Channel.BUFFERED)
    /** For the browser. */
    val links = Channel<String>(Channel.BUFFERED)
    /** To tell the user, once each. */
    val notes = Channel<Note>(Channel.BUFFERED)
    /** Files Halo wants to change: Android asks the user. */
    val asks = Channel<List<String>>(Channel.BUFFERED)
    /** What to show while files are read or changed. */
    val writing = MutableStateFlow<String?>(null)
    /** Counts up when all that was typed in the tag editor is saved. */
    val saves = MutableStateFlow(0)
    /** Counts up when a composer's photo came or changed. */
    val photos = MutableStateFlow(0)
    /** Counts up when something about a newer version changed. */
    val news = MutableStateFlow(0)
    /** Android's question whether to install it. */
    val confirms = Channel<Intent>(Channel.CONFLATED)
    /** Songs another app handed over. */
    val handed = Channel<List<Uri>>(Channel.BUFFERED)
    /** Show what plays; true: in Halo Books. */
    val shows = Channel<Boolean>(Channel.BUFFERED)
    /** Albums that have another name now. */
    val moves = Channel<Moved>(Channel.BUFFERED)

    override fun onCreate() {
        super.onCreate()
        scope.launch { for (x in draws) Widgets.draw(this@App, ring = !drawAll.getAndSet(false)) }
        val sound = Sound(this)
        thread(name = "halo-start") {
            Native.init(this)
            try {
                halo.value = Halo(Places(filesDir.path, cacheDir.path), sound.output(), this)
            } catch (e: Exception) {
                tell(e.message.orEmpty())
            }
        }
        sound.follow()
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    /** What Rust picks the look from. */
    fun phone(dark: Boolean) = Phone(Build.MANUFACTURER, dark, getColor(android.R.color.system_accent1_500).toUInt())

    /** The second icon in the phone's list of apps, and its widget. */
    private fun icon(on: Boolean) = listOf(BooksActivity::class.java, BooksWidget::class.java).forEach { part ->
        val it = ComponentName(this, part)
        val now = packageManager.getComponentEnabledSetting(it) == PackageManager.COMPONENT_ENABLED_STATE_ENABLED
        if (now == on) return@forEach
        val state = if (on) PackageManager.COMPONENT_ENABLED_STATE_ENABLED else PackageManager.COMPONENT_ENABLED_STATE_DEFAULT
        packageManager.setComponentEnabledSetting(it, state, PackageManager.DONT_KILL_APP)
    }

    fun tell(text: String, undo: Long? = null) { notes.trySend(Note(text, undo)) }
    fun send(action: Action) { halo.value?.send(action) }

    override fun player(view: PlayerView) { player.value = view }
    override fun controls(view: PlayerView) { controls.value = view }
    override fun book(view: BookNow?) { book.value = view }
    override fun books(on: Boolean) {
        icon(on)
        books.value = on
        shelf.update { it + 1 }
    }
    override fun ask(question: JumpView) { this.question.value = question }
    override fun library() { changes.update { it + 1 } }
    override fun photo() { photos.update { it + 1 } }
    override fun showPlayer(book: Boolean) { shows.trySend(book) }
    override fun scanning(now: Scanning?) { scanning.value = now }
    override fun look() { looks.update { it + 1 } }
    override fun queue() { queue.update { it + 1 } }
    override fun sound() { sounds.update { it + 1 } }
    override fun sleep() { sleeps.update { it + 1 } }
    override fun lastfm() { hearts.update { it + 1 } }
    override fun browse(link: String) { links.trySend(link) }
    override fun mayWrite(paths: List<String>) { asks.trySend(paths) }
    override fun writing(now: String?) { writing.value = now }
    override fun written(what: Written) {
        what.moved?.let { moves.trySend(it) }
        if (what.saved) saves.update { it + 1 }
        tell(what.text, what.undo)
    }
    override fun done(text: String) { tell(text) }
    override fun open(list: Group, rules: Boolean) { opens.trySend(list to rules) }
    override fun problem(text: String) { tell(text) }
    override fun updates() { news.update { it + 1 } }
    override fun install(file: String) { scope.launch(Dispatchers.IO) { Updates.install(this@App, File(file)) } }
    // While one drawing is on its way, those after it become one.
    private val draws = Channel<Unit>(Channel.CONFLATED)
    private val drawAll = AtomicBoolean()
    override fun widgets(ring: Boolean) {
        if (!ring) drawAll.set(true)
        draws.trySend(Unit)
    }
}
