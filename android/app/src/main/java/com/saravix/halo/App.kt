package com.saravix.halo

import android.app.Application
import kotlin.concurrent.thread
import kotlinx.coroutines.flow.MutableStateFlow
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.Halo
import uniffi.halo_ffi.Listener
import uniffi.halo_ffi.Places
import uniffi.halo_ffi.PlayerView

/** Holds what Rust reports, for the screens and Android's controls. No decisions here. */
class App : Application(), Listener {
    /** Null until the library is open. */
    val halo = MutableStateFlow<Halo?>(null)
    val player = MutableStateFlow<PlayerView?>(null)
    val controls = MutableStateFlow<PlayerView?>(null)
    /** Counts up when the library changed. */
    val changes = MutableStateFlow(0)
    val scanning = MutableStateFlow<String?>(null)
    val problem = MutableStateFlow<String?>(null)

    override fun onCreate() {
        super.onCreate()
        val sound = Sound(this)
        thread(name = "halo-start") {
            Native.init(this)
            try {
                halo.value = Halo(Places(filesDir.path, cacheDir.path), sound.output(), this)
            } catch (e: Exception) {
                problem.value = e.message
            }
        }
        sound.follow()
    }

    fun send(action: Action) { halo.value?.send(action) }

    override fun player(view: PlayerView) { player.value = view }
    override fun controls(view: PlayerView) { controls.value = view }
    override fun library() { changes.value++ }
    override fun scanning(text: String?) { scanning.value = text }
    override fun problem(text: String) { problem.value = text }
}
