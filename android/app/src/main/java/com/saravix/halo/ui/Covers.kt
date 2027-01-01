package com.saravix.halo.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import uniffi.halo_ffi.Action

/** Settings, Covers: shrinks those larger than needed. */
@Composable
fun CoversPage(go: Go, room: PaddingValues) {
    val app = app
    val changes by app.changes.collectAsStateWithLifecycle()
    val player by app.controls.collectAsStateWithLifecycle()
    val writing by app.writing.collectAsStateWithLifecycle()
    // (Not the song that plays.)
    val view = asked(changes, player?.now?.song, player?.isPlaying, writing == null) { it.covers() }
    var asking by rememberSaveable { mutableStateOf(false) }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(room)) {
        BackBar(say.covers, go::back)
        Gap(8.dp)
        if (view == null) return@Column
        Together({
            Column(Modifier.fillMaxWidth().padding(20.dp, 16.dp), Arrangement.spacedBy(8.dp)) {
                Words(view.title, 18.sp, FontWeight.SemiBold, lines = 3)
                Words(view.about, 15.sp, color = paint.quiet, lines = 6)
                view.soFar?.let { Words(it, 15.sp, color = paint.quiet, lines = 3) }
                val now = writing
                if (now != null) Working(now)
                else if (view.canShrink) Pill(say.shrink, Ic.Image, Modifier.padding(top = 6.dp).fillMaxWidth(), strong = true) { app.send(Action.ShrinkCovers) }
            }
        })
        view.originals?.let {
            Gap(12.dp)
            Together({ SettingRow(Ic.Undo, say.restoreCovers, it, { if (writing == null) asking = true }) })
        }
    }
    if (asking) AskDialog(say.restoreCoversQuestion, say.restoreCoversWarning, say.restore, say.cancel, { asking = false }) { app.send(Action.RestoreCovers) }
}
