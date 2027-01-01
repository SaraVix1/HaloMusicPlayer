package com.saravix.halo.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import uniffi.halo_ffi.Action

/** Settings, Library: where the music is, and how its tags are read. */
@Composable
fun LibrarySettingsPage(go: Go, room: PaddingValues) {
    val app = app
    val changes by app.changes.collectAsStateWithLifecycle()
    val scanning by app.scanning.collectAsStateWithLifecycle()
    val s = asked(changes) { it.librarySettings() }
    var adding by rememberSaveable { mutableStateOf(false) }
    var removing by rememberSaveable { mutableStateOf<String?>(null) }
    var cleaning by rememberSaveable { mutableStateOf(false) }
    var typing by rememberSaveable { mutableStateOf(false) }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(room)) {
        BackBar(say.library, go::back)
        if (s == null) return@Column
        Heading(say.musicFolders)
        Words(scanning?.text ?: say.musicFoldersAbout, 14.sp, color = paint.quiet, lines = 6, modifier = Modifier.padding(20.dp, 0.dp, 20.dp, 12.dp))
        val folders: List<@Composable () -> Unit> = s.folders.map { f ->
            { SettingRow(Ic.Folder, f.name, null) { IconBtn(Ic.Close, f.remove, pic = 20.dp, color = paint.quiet) { removing = f.path } } }
        }
        Together(*folders.toTypedArray(), { SettingRow(Ic.Plus, say.addFolder, null, { adding = true }) })
        Gap(12.dp)
        Together({ SettingRow(Ic.Folder, say.folderView, s.folderViewAbout, wide = true) { Select(say.folderView, s.folderView) { app.send(Action.ShowFolders(it)) } } })
        Gap(12.dp)
        s.missing?.let {
            Together({ SettingRow(Ic.Info, it, say.missingAbout) }, { SettingRow(Ic.Delete, say.cleanUp, null, { cleaning = true }) })
            Gap(12.dp)
        }
        Together(
            { SettingRow(Ic.Refresh, say.newSongs, say.newSongsAbout, { app.send(Action.Scan) }) },
            { SettingRow(Ic.Note, say.readAgain, say.readAgainAbout, { app.send(Action.ReadAgain) }) },
            { SettingRow(Ic.Edit, say.separators, s.separatorsAbout, { typing = true }) },
        )
        Gap(12.dp)
        Together({ SwitchRow(Ic.Artist, say.composerPhotos, say.composerPhotosAbout, s.photos) { app.send(Action.TurnPhotos(it)) } })
    }
    if (adding) FolderSheet({ it.otherMusicFolders() }, { adding = false }) { app.send(Action.AddFolder(it)) }
    removing?.let { AskDialog(say.removeFolderQuestion, say.removeFolderWarning, say.remove, say.cancel, { removing = null }) { app.send(Action.RemoveFolder(it)) } }
    if (cleaning) AskDialog(say.cleanUpQuestion, say.cleanUpWarning, say.cleanUp, say.cancel, { cleaning = false }) { app.send(Action.CleanUp) }
    if (typing && s != null) NameDialog(say.separators, say.save, s.separators, { typing = false }, say.separatorsLabel, say.separatorsHelp, true) {
        app.send(Action.SetSeparators(it))
    }
}
