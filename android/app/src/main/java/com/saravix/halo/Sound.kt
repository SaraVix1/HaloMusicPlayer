package com.saravix.halo

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaRouter
import android.os.PowerManager
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.Output

/** Tells Rust what happens to the phone's sound: calls, other players, headphones. */
class Sound(private val app: App) {
    private val audio = app.getSystemService(AudioManager::class.java)
    private val router = app.getSystemService(MediaRouter::class.java)
    private val awake = app.getSystemService(PowerManager::class.java)
        .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "halo:playing").apply { setReferenceCounted(false) }

    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
        .setAudioAttributes(
            AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                .build(),
        )
        .setOnAudioFocusChangeListener { change ->
            when (change) {
                AudioManager.AUDIOFOCUS_LOSS -> app.send(Action.SoundTaken)
                AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> app.send(Action.SoundBorrowed)
                AudioManager.AUDIOFOCUS_GAIN -> app.send(Action.SoundReturned)
                // (To be quieter for a moment, Android does by itself.)
            }
        }
        .build()

    fun output() = Output(
        name = router.getSelectedRoute(MediaRouter.ROUTE_TYPE_LIVE_AUDIO).name.toString(),
        sampleRate = audio.getProperty(AudioManager.PROPERTY_OUTPUT_SAMPLE_RATE)?.toUIntOrNull(),
    )

    fun follow() {
        app.registerReceiver(object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) = app.send(Action.Unplugged)
        }, IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY))

        router.addCallback(MediaRouter.ROUTE_TYPE_LIVE_AUDIO, object : MediaRouter.SimpleCallback() {
            override fun onRouteSelected(r: MediaRouter, type: Int, info: MediaRouter.RouteInfo) = tell()
            override fun onRouteChanged(r: MediaRouter, info: MediaRouter.RouteInfo) = tell()
            private fun tell() = app.send(Action.SoundGoesTo(output()))
        })

        MainScope().launch {
            app.controls.map { it?.isPlaying == true }.distinctUntilChanged().collect { playing ->
                if (playing) {
                    awake.acquire()
                    if (audio.requestAudioFocus(focus) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) app.send(Action.SoundTaken)
                } else {
                    awake.release()
                }
            }
        }
    }
}
