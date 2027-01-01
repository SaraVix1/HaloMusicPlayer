package com.saravix.halo.ui

import android.graphics.ImageDecoder
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.halo_ffi.CoverHits
import uniffi.halo_ffi.Credits
import uniffi.halo_ffi.Group
import uniffi.halo_ffi.Halo

/** A composer's round photo; [first]: the one known so far. Being shown, it is looked for. */
@Composable
fun Photo(name: String, first: String?, size: Dp, modifier: Modifier = Modifier.size(size)) {
    val photos by app.photos.collectAsStateWithLifecycle()
    val changes by app.changes.collectAsStateWithLifecycle()
    val now = asked(name, photos, changes) { it.composerPhoto(name) }
    // (The last one stays while the next is asked for.)
    var shown by remember(name) { mutableStateOf(first) }
    if (now != null) shown = now.ifEmpty { null }
    Cover(shown, size, CircleShape, modifier, Ic.Artist)
}

/** Who wrote an album: a tap opens the composer. */
@Composable
fun Composers(credits: Credits, go: Go, modifier: Modifier = Modifier.padding(top = 6.dp)) {
    FlowRow(modifier, Arrangement.spacedBy(4.dp), itemVerticalAlignment = Alignment.CenterVertically) {
        for (name in credits.names) Row(
            Modifier.clip(CircleShape).clickable(role = Role.Button) { go.list(Group.Composer(name)) }.heightIn(min = 48.dp).padding(end = 10.dp),
            Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
        ) {
            Photo(name, null, 28.dp)
            Words(name, 15.sp, FontWeight.SemiBold)
        }
        credits.more?.let { Words(it, 14.sp, color = paint.quiet) }
    }
}

/** Another photo for a composer, or none. */
@Composable
fun PhotoPage(name: String, onBack: () -> Unit, room: PaddingValues) {
    val app = app
    val scope = rememberCoroutineScope()
    var busy by remember { mutableStateOf(false) }
    /** Picture to cut the photo from. */
    var picture by rememberSaveable { mutableStateOf<String?>(null) }
    val unreadable = say.noPicture
    // Null: still looking.
    val hits by produceState<CoverHits?>(null, name) { value = withContext(Dispatchers.IO) { app.halo.value?.findPhotos(name) } }
    fun choose(how: (Halo) -> Unit) {
        val halo = app.halo.value ?: return
        busy = true
        scope.launch {
            val done = withContext(Dispatchers.IO) { runCatching { how(halo) }.onFailure { app.tell(it.message.orEmpty()) }.isSuccess }
            busy = false
            if (done) onBack()
        }
    }
    val pick = rememberLauncherForActivityResult(PickVisualMedia()) { uri: Uri? ->
        if (uri != null) scope.launch {
            busy = true
            picture = withContext(Dispatchers.IO) { runCatching { app.read(ImageDecoder.createSource(app.contentResolver, uri)) }.onFailure { app.tell(unreadable) }.getOrNull() }
            busy = false
        }
    }
    BackHandler { onBack() }
    Box(Modifier.fillMaxSize().background(paint.back)) {
        LazyColumn(Modifier.fillMaxSize(), contentPadding = room) {
            item { BackBar(say.changePhoto, onBack) }
            item {
                Row(Modifier.padding(20.dp, 8.dp, 20.dp, 12.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
                    Photo(name, null, 96.dp)
                    Column(Modifier.weight(1f), Arrangement.spacedBy(4.dp)) {
                        Words(name, 18.sp, FontWeight.SemiBold, lines = 3)
                        Words(say.changePhotoAbout, 14.sp, color = paint.quiet, lines = 4)
                    }
                }
            }
            item { Line(Ic.Image, say.pickPicture, "") { if (!busy) pick.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly)) } }
            item { Line(Ic.Close, say.noPhoto, "") { if (!busy) choose { it.noPhoto(name) } } }
            item { Gap(8.dp) }
            val found = hits
            if (busy) item { Working(say.loadingPicture) }
            else if (found == null) item { Working(say.lookingForPhotos) }
            else if (found.hits.isEmpty()) item { Nothing(found.empty.title, found.empty.about, Ic.Image) }
            else items(found.hits) { hit -> HitRow(hit, CircleShape) { choose { it.pickPhoto(name, hit.link) } } }
        }
        picture?.let { Crop(it, say.cropPhoto, { picture = null }) { made -> picture = null; choose { it.usePhoto(name, made) } } }
    }
}
