package com.saravix.halo

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.os.Environment
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.PlayerView
import uniffi.halo_ffi.Song
import uniffi.halo_ffi.clock

/** A plain screen to try the engine with. The real ones come later. */
class MainActivity : ComponentActivity() {
    private val permission =
        if (Build.VERSION.SDK_INT >= 33) Manifest.permission.READ_MEDIA_AUDIO else Manifest.permission.READ_EXTERNAL_STORAGE
    private var allowed by mutableStateOf(false)
    private val ask = registerForActivityResult(ActivityResultContracts.RequestPermission()) { allowed = it }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        allowed = checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED
        startService(Intent(this, PlaybackService::class.java))
        setContent {
            MaterialTheme(if (isSystemInDarkTheme()) darkColorScheme() else lightColorScheme()) {
                Surface(Modifier.fillMaxSize()) { Screen(application as App, allowed) { ask.launch(permission) } }
            }
        }
    }
}

@Composable
private fun Screen(app: App, allowed: Boolean, ask: () -> Unit) {
    val halo by app.halo.collectAsStateWithLifecycle()
    val player by app.player.collectAsStateWithLifecycle()
    val changes by app.changes.collectAsStateWithLifecycle()
    val scanning by app.scanning.collectAsStateWithLifecycle()
    val problem by app.problem.collectAsStateWithLifecycle()
    var songs by remember { mutableStateOf(emptyList<Song>()) }

    LaunchedEffect(halo, allowed) {
        if (allowed) halo?.send(Action.MusicAllowed(Environment.getExternalStorageDirectory().path))
    }
    LaunchedEffect(halo, changes) {
        halo?.let { h -> songs = withContext(Dispatchers.IO) { runCatching { h.songs() }.getOrDefault(emptyList()) } }
    }

    Column(Modifier.safeDrawingPadding().padding(horizontal = 16.dp)) {
        Text("Halo engine test", style = MaterialTheme.typography.titleLarge, modifier = Modifier.padding(vertical = 12.dp))
        if (!allowed) Button(ask) { Text("Let Halo read your music") }
        Text(scanning ?: if (halo == null) "Opening…" else "${songs.size} songs")
        problem?.let { Text(it, color = MaterialTheme.colorScheme.error) }
        LazyColumn(Modifier.weight(1f).fillMaxWidth()) {
            itemsIndexed(songs, key = { _, s -> s.id }) { i, s ->
                Column(
                    Modifier.fillMaxWidth()
                        .clickable { app.send(Action.PlaySongs(songs.map { it.id }, i.toUInt())) }
                        .padding(vertical = 10.dp),
                ) {
                    Text(s.title, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(s.about, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
        player?.let { Bar(it, app::send) }
    }
}

@Composable
private fun Bar(v: PlayerView, send: (Action) -> Unit) {
    val now = v.now ?: return
    var dragged by remember(now.song) { mutableStateOf(false) }
    var at by remember(now.song) { mutableFloatStateOf(0f) }
    val length = now.lengthMs.toFloat().coerceAtLeast(1f)
    Column(Modifier.padding(vertical = 8.dp)) {
        Text(now.title, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text("${clock(v.positionMs)} / ${clock(now.lengthMs)}", style = MaterialTheme.typography.bodySmall)
        Slider(
            value = if (dragged) at else v.positionMs.toFloat().coerceAtMost(length),
            onValueChange = { dragged = true; at = it },
            onValueChangeFinished = { send(Action.Seek(at.toLong().toULong())); dragged = false },
            valueRange = 0f..length,
        )
        Row(horizontalArrangement = Arrangement.SpaceEvenly, modifier = Modifier.fillMaxWidth()) {
            TextButton({ send(Action.ToggleShuffle) }) { Text(if (v.shuffle) "Shuffle on" else "Shuffle off") }
            TextButton({ send(Action.Previous) }) { Text("Previous") }
            TextButton({ send(Action.Toggle) }) { Text(if (v.isPlaying) "Pause" else "Play") }
            TextButton({ send(Action.Next) }) { Text("Next") }
        }
    }
}
