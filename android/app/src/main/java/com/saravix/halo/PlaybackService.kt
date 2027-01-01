package com.saravix.halo

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.Uri
import android.os.Handler
import android.os.Looper
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackParameters
import androidx.media3.common.Player
import androidx.media3.common.SimpleBasePlayer
import androidx.media3.common.util.UnstableApi
import androidx.media3.session.CommandButton
import androidx.media3.session.DefaultMediaNotificationProvider
import androidx.media3.session.MediaSession
import androidx.media3.session.MediaSessionService
import com.google.common.util.concurrent.ListenableFuture
import com.google.common.util.concurrent.SettableFuture
import java.io.File
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.BookKeys
import uniffi.halo_ffi.PlayerView
import uniffi.halo_ffi.Repeat

/** Android's notification, lock screen and headset buttons, on the player in Rust. */
@OptIn(UnstableApi::class)
class PlaybackService : MediaSessionService() {
    private val scope = MainScope()
    private var session: MediaSession? = null

    override fun onCreate() {
        super.onCreate()
        val app = application as App
        val player = Remote(app)
        fun open(books: Boolean) = Intent(this, if (books) BooksActivity::class.java else MainActivity::class.java).setAction(PLAYING)
            .let { PendingIntent.getActivity(this, if (books) 1 else 0, it, PendingIntent.FLAG_IMMUTABLE) }
        setMediaNotificationProvider(DefaultMediaNotificationProvider(this).apply { setSmallIcon(R.drawable.ic_playing) })
        val session = MediaSession.Builder(this, player).setSessionActivity(open(false)).build().also(::addSession)
        this.session = session
        scope.launch { app.controls.filterNotNull().collect(player::show) }
        // A tap opens the app that plays; a book has buttons for its seconds.
        scope.launch {
            app.controls.filterNotNull().map { it.book }.distinctUntilChanged().collect { book ->
                session.setSessionActivity(open(book != null))
                session.setMediaButtonPreferences(book?.let(::seconds).orEmpty())
            }
        }
    }

    /** A widget's button. Android wants a notification at once; Halo's own takes its place when the music plays. */
    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val press = pressOf(intent) ?: return super.onStartCommand(intent, flags, startId)
        val channel = DefaultMediaNotificationProvider.DEFAULT_CHANNEL_ID
        getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel(channel, getString(DefaultMediaNotificationProvider.DEFAULT_CHANNEL_NAME_RESOURCE_ID), NotificationManager.IMPORTANCE_LOW),
        )
        startForeground(
            DefaultMediaNotificationProvider.DEFAULT_NOTIFICATION_ID,
            Notification.Builder(this, channel).setSmallIcon(R.drawable.ic_playing).build(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK,
        )
        val app = application as App
        scope.launch {
            withTimeoutOrNull(START) {
                app.halo.filterNotNull().first()
                app.send(Action.Widget(press))
                // (Also when it played before: this notification has replaced the good one.)
                delay(300)
                app.controls.first { it?.isPlaying == true }
            }
            if (app.controls.value?.isPlaying == true) triggerNotificationUpdate() else stopForeground(STOP_FOREGROUND_REMOVE)
        }
        return super.onStartCommand(intent, flags, startId)
    }

    private fun seconds(book: BookKeys) = listOf(
        CommandButton.Builder(
            when (book.backS) { 5u -> CommandButton.ICON_SKIP_BACK_5; 10u -> CommandButton.ICON_SKIP_BACK_10; 15u -> CommandButton.ICON_SKIP_BACK_15; 30u -> CommandButton.ICON_SKIP_BACK_30; else -> CommandButton.ICON_SKIP_BACK },
        ).setDisplayName(book.back).setPlayerCommand(Player.COMMAND_SEEK_BACK).setSlots(CommandButton.SLOT_BACK_SECONDARY, CommandButton.SLOT_OVERFLOW).build(),
        CommandButton.Builder(
            when (book.forwardS) { 5u -> CommandButton.ICON_SKIP_FORWARD_5; 10u -> CommandButton.ICON_SKIP_FORWARD_10; 15u -> CommandButton.ICON_SKIP_FORWARD_15; 30u -> CommandButton.ICON_SKIP_FORWARD_30; else -> CommandButton.ICON_SKIP_FORWARD },
        ).setDisplayName(book.forward).setPlayerCommand(Player.COMMAND_SEEK_FORWARD).setSlots(CommandButton.SLOT_FORWARD_SECONDARY, CommandButton.SLOT_OVERFLOW).build(),
    )

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo) = session

    override fun onDestroy() {
        scope.cancel()
        session?.run { player.release(); release() }
        session = null
        super.onDestroy()
    }
}

/** So long the music may take to start. */
private const val START = 8000L

/** The player in Rust, in the form Android's controls know. */
@OptIn(UnstableApi::class)
private class Remote(private val app: App) : SimpleBasePlayer(Looper.getMainLooper()) {
    private var view: PlayerView? = null
    private val main = Handler(Looper.getMainLooper())
    private val waiting = mutableListOf<SettableFuture<Any?>>()

    fun show(new: PlayerView) {
        view = new
        answer()
        invalidateState()
    }

    private fun answer() {
        waiting.forEach { it.set(null) }
        waiting.clear()
    }

    /** Until Rust reports back, the controls show what was asked for. */
    private fun ask(action: Action): ListenableFuture<*> {
        app.send(action)
        main.removeCallbacksAndMessages(null)
        main.postDelayed({ answer() }, 1000)
        return SettableFuture.create<Any?>().also(waiting::add)
    }

    override fun getState(): State {
        val state = State.Builder().setAvailableCommands(COMMANDS)
        val v = view
        val now = v?.now ?: return state.build()
        val about = MediaMetadata.Builder()
            .setTitle(now.title).setArtist(now.artist).setAlbumTitle(now.album)
            .setArtworkUri(now.cover?.let { Uri.fromFile(File(it)) })
            .build()
        val item = MediaItemData.Builder(now.song)
            .setMediaItem(MediaItem.Builder().setMediaId(now.song.toString()).setMediaMetadata(about).build())
            .setMediaMetadata(about)
            .setDurationUs(if (now.lengthMs == 0uL) C.TIME_UNSET else now.lengthMs.toLong() * 1000)
            .setIsSeekable(true)
            .build()
        val at = v.positionMs.toLong()
        return state
            .setPlaylist(listOf(item))
            .setPlaybackState(Player.STATE_READY)
            .setPlayWhenReady(v.isPlaying, Player.PLAY_WHEN_READY_CHANGE_REASON_USER_REQUEST)
            .setPlaybackParameters(PlaybackParameters(v.speed))
            .setContentPositionMs(if (v.isPlaying) PositionSupplier.getExtrapolating(at, v.speed) else PositionSupplier.getConstant(at))
            .setShuffleModeEnabled(v.shuffle)
            .setRepeatMode(
                when (v.repeat) {
                    Repeat.OFF -> Player.REPEAT_MODE_OFF
                    Repeat.ALL -> Player.REPEAT_MODE_ALL
                    Repeat.ONE -> Player.REPEAT_MODE_ONE
                },
            )
            .build()
    }

    override fun handleSetPlayWhenReady(playWhenReady: Boolean) = ask(if (playWhenReady) Action.Play else Action.Pause)

    override fun handleStop() = ask(Action.Stop)

    override fun handleRelease(): ListenableFuture<*> {
        main.removeCallbacksAndMessages(null)
        return SettableFuture.create<Any?>().apply { set(null) }
    }

    override fun handleSeek(mediaItemIndex: Int, positionMs: Long, seekCommand: Int) = ask(
        when (seekCommand) {
            Player.COMMAND_SEEK_TO_NEXT, Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM -> Action.ControlNext
            Player.COMMAND_SEEK_TO_PREVIOUS, Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM -> Action.ControlPrevious
            Player.COMMAND_SEEK_BACK, Player.COMMAND_SEEK_FORWARD ->
                if (view?.book != null) Action.ControlSkip(seekCommand == Player.COMMAND_SEEK_FORWARD) else Action.ControlSeek(positionMs.coerceAtLeast(0).toULong())
            else -> Action.ControlSeek(positionMs.coerceAtLeast(0).toULong())
        },
    )

    override fun handleSetShuffleModeEnabled(shuffleModeEnabled: Boolean) = ask(Action.Shuffle(shuffleModeEnabled))

    private companion object {
        val COMMANDS = Player.Commands.Builder().addAll(
            Player.COMMAND_PLAY_PAUSE, Player.COMMAND_STOP, Player.COMMAND_RELEASE,
            Player.COMMAND_SEEK_IN_CURRENT_MEDIA_ITEM, Player.COMMAND_SEEK_BACK, Player.COMMAND_SEEK_FORWARD,
            Player.COMMAND_SEEK_TO_NEXT, Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM,
            Player.COMMAND_SEEK_TO_PREVIOUS, Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM,
            Player.COMMAND_SET_SHUFFLE_MODE,
            Player.COMMAND_GET_CURRENT_MEDIA_ITEM, Player.COMMAND_GET_METADATA, Player.COMMAND_GET_TIMELINE,
        ).build()
    }
}
