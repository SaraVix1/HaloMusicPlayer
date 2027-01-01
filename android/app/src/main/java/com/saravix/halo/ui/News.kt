package com.saravix.halo.ui

import android.content.Intent
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.net.toUri
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.saravix.halo.BuildConfig
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.NewVersion
import uniffi.halo_ffi.NoteKind
import uniffi.halo_ffi.UpdateAction
import uniffi.halo_ffi.UpdatesView

@Composable
fun updates(): UpdatesView? {
    if (!BuildConfig.UPDATES) return null
    val news by app.news.collectAsStateWithLifecycle()
    return asked(news) { it.updates() }
}

/** A newer version, on Home and on its page. [onMore]: to that page. */
@Composable
fun NewsCard(new: NewVersion, problem: String?, onMore: (() -> Unit)?) {
    val app = app
    fun act(what: UpdateAction) = app.send(Action.Update(what))
    val get = allowed { act(UpdateAction.Get) }
    Column(Modifier.padding(16.dp, 0.dp, 16.dp, 12.dp).fillMaxWidth().clip(cardShape).background(paint.card).padding(16.dp), Arrangement.spacedBy(12.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            Pic(Ic.Refresh, 24.dp, paint.main)
            Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
                Words(new.title, 16.sp, FontWeight.SemiBold, lines = 3)
                Words(problem ?: new.about, 14.sp, color = if (problem != null) paint.error else paint.quiet, lines = 8, modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite })
            }
        }
        val at = new.progress
        if (at != null) {
            val name = new.progressText.orEmpty()
            Box(Modifier.fillMaxWidth().height(6.dp).clip(CircleShape).background(paint.track).semantics { contentDescription = name; progressBarRangeInfo = ProgressBarRangeInfo(at, 0f..1f) }) {
                Box(Modifier.fillMaxHeight().fillMaxWidth(at).clip(CircleShape).background(paint.main))
            }
            Words(name, 14.sp, color = paint.quiet)
            Pill(say.cancel, null, Modifier.fillMaxWidth()) { act(UpdateAction.Stop) }
        } else {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (onMore != null) Pill(say.whatsNew, null, Modifier.weight(1f), onClick = onMore)
                Pill(new.button, null, Modifier.weight(1f), strong = true, onClick = get)
            }
            Box(Modifier.fillMaxWidth(), androidx.compose.ui.Alignment.Center) { TextBtn(say.skipVersion, color = paint.quiet) { act(UpdateAction.Skip) } }
        }
    }
}

/** Does [then] once Halo may install apps; before that it says why, and shows Android's page for it. */
@Composable
private fun allowed(then: () -> Unit): () -> Unit {
    val app = app
    val halo by app.halo.collectAsStateWithLifecycle()
    var explain by rememberSaveable { mutableStateOf(false) }
    // (Kept: some Androids end an app they just allowed this.)
    var back by rememberSaveable { mutableStateOf(false) }
    val page = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { back = true }
    fun may() = app.packageManager.canRequestPackageInstalls()
    LaunchedEffect(back, halo) {
        if (!back || halo == null) return@LaunchedEffect
        back = false
        if (may()) then()
    }
    if (explain) AskDialog(say.allowInstall, say.allowInstallAbout, say.goOn, say.cancel, { explain = false }, calm = true) {
        page.launch(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, "package:${app.packageName}".toUri()))
    }
    return { if (may()) then() else explain = true }
}

/** Settings, Updates. */
@Composable
fun UpdatesPage(onBack: () -> Unit, room: PaddingValues) {
    val app = app
    val v = updates()
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(room)) {
        BackBar(say.updates, onBack)
        Gap(8.dp)
        if (v == null) return@Column
        val new = v.new
        if (new != null) NewsCard(new, v.problem, null)
        else Together({
            Box(Modifier.semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite }) { SettingRow(Ic.Info, say.version, v.problem ?: v.said) }
        }, { SettingRow(Ic.Refresh, say.checkNow, null, { app.send(Action.Update(UpdateAction.CheckNow)) }) })
        Gap(12.dp)
        Together({ SwitchRow(Ic.Recent, say.autoCheck, say.autoCheckAbout, v.auto) { app.send(Action.Update(UpdateAction.SetAuto(it))) } })
        if (new == null || new.notes.isEmpty()) return@Column
        Gap(8.dp)
        Heading(say.whatsNew)
        Column(Modifier.padding(horizontal = 20.dp), Arrangement.spacedBy(8.dp)) {
            for (n in new.notes) when (n.kind) {
                NoteKind.HEADING -> Words(n.text, 16.sp, FontWeight.SemiBold, lines = 4, modifier = Modifier.padding(top = 8.dp).semantics { heading() })
                NoteKind.TEXT -> Words(n.text, 15.sp, lines = 40)
                NoteKind.ITEM -> Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Box(Modifier.padding(top = 8.dp).clip(CircleShape).background(paint.main).padding(3.dp))
                    Words(n.text, 15.sp, lines = 40)
                }
            }
        }
    }
}
