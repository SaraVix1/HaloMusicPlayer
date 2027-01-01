package com.saravix.halo.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.LastfmStep

@Composable
fun LastfmPage(go: Go, room: PaddingValues) {
    val app = app
    val hearts by app.hearts.collectAsStateWithLifecycle()
    val v = asked(hearts) { it.lastfm() } ?: return
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(room)) {
        BackBar(say.lastfm, go::back)
        Gap(8.dp)
        Column(Modifier.padding(horizontal = 16.dp).fillMaxWidth().clip(cardShape).background(paint.card).padding(20.dp), Arrangement.spacedBy(8.dp)) {
            Words(v.title, 18.sp, FontWeight.SemiBold, lines = 3)
            Words(v.about, 14.sp, color = paint.quiet, lines = 10)
            Gap(4.dp)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                when (v.step) {
                    LastfmStep.OFF -> Pill(say.connect, null, strong = true, on = !v.busy) { app.send(Action.ConnectLastfm) }
                    LastfmStep.WAITING -> {
                        v.link?.let { link -> Pill(say.openAgain, null, strong = true) { app.browse(link) } }
                        Pill(say.cancel, null) { app.send(Action.LeaveLastfm) }
                    }
                    LastfmStep.CONNECTED -> Pill(say.logOut, null) { app.send(Action.LeaveLastfm) }
                }
            }
        }
    }
}

/** In now playing, while signed in; its place is kept either way. */
@Composable
fun HeartBtn(song: Long) = Box(Modifier.width(SIDE)) { HeartOnly(song) }

/** Takes no room without Last.fm. */
@Composable
fun HeartOnly(song: Long) = key(song) { Heart(song) }

@Composable
private fun Heart(song: Long) {
    val app = app
    val hearts by app.hearts.collectAsStateWithLifecycle()
    val answer = asked(hearts) { hearts to it.loved(song) } ?: return
    // Shown at once; Last.fm's answer corrects it.
    var loved by remember(answer) { mutableStateOf(answer.second) }
    val on = loved ?: return
    IconBtn(Ic.Heart, say.love, Modifier.width(SIDE), pic = 22.dp, color = if (on) paint.main else paint.quiet, filled = on, state = if (on) say.on else say.off) {
        loved = !on
        app.send(Action.Love(song, !on))
    }
}
