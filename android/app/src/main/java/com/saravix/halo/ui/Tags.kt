package com.saravix.halo.ui

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.min
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.saravix.halo.App
import java.io.File
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.CoverHit
import uniffi.halo_ffi.CoverHits
import uniffi.halo_ffi.Cut
import uniffi.halo_ffi.Halo
import uniffi.halo_ffi.TagForm
import uniffi.halo_ffi.TagTarget
import uniffi.halo_ffi.tagsChanged

/** "Edit tags" of a song, an album or a book. */
@Composable
fun TagsPage(target: TagTarget, onBack: () -> Unit, room: PaddingValues) {
    val app = app
    val changes by app.changes.collectAsStateWithLifecycle()
    val writing by app.writing.collectAsStateWithLifecycle()
    val saves by app.saves.collectAsStateWithLifecycle()
    // Its songs, as first read: they stay the same when the album gets another name.
    var ids by rememberSaveable { mutableStateOf(longArrayOf()) }
    val form = asked(changes, target) { it.tagForm(target, ids.toList()) }
    LaunchedEffect(form) { if (form != null) ids = form.ids.toLongArray() }
    /** What stands in the fields, once something was typed. */
    var typed by rememberSaveable { mutableStateOf<ArrayList<String>?>(null) }
    /** The new cover. */
    var cover by rememberSaveable { mutableStateOf<String?>(null) }
    /** Picture to cut a cover from. */
    var picture by rememberSaveable { mutableStateOf<String?>(null) }
    var tools by rememberSaveable { mutableStateOf(false) }
    var searching by rememberSaveable { mutableStateOf(false) }
    var leaving by rememberSaveable { mutableStateOf(false) }
    // All of it is in the files. (The count starts anew with the app.)
    var before by rememberSaveable { mutableIntStateOf(saves) }
    LaunchedEffect(saves) { if (saves > before) onBack() else before = saves }

    val texts = typed ?: form?.texts.orEmpty()
    val changed = form != null && (cover != null || typed?.let { tagsChanged(form.texts, it) } == true)
    fun leave() { if (changed) leaving = true else onBack() }
    BackHandler { leave() }

    val keys = WindowInsets.ime.asPaddingValues().calculateBottomPadding()
    Box(Modifier.fillMaxSize().background(paint.back)) {
        Column(Modifier.fillMaxSize().padding(top = room.calculateTopPadding(), bottom = maxOf(0.dp, keys))) {
            BackBar(form?.title ?: say.editTags, ::leave) {
                Pill(say.save, null, strong = true, height = 44.dp, on = changed && writing == null) {
                    app.send(Action.SaveTags(target, ids.toList(), texts, cover))
                }
                Gap(12.dp)
            }
            (writing ?: if (form == null) say.readingTags else null)?.let { Working(it) }
            if (form != null) Fields(
                form, texts, cover, PaddingValues(16.dp, 8.dp, 16.dp, if (keys > 0.dp) 16.dp else room.calculateBottomPadding()),
                { tools = true }, { cover = null },
                {
                    // Typed and taken back is not typed.
                    if (typed?.let { tagsChanged(form.texts, it) } == false) typed = null
                    form.batch?.let { app.send(Action.UndoTags(it)) }
                },
            ) { i, text -> typed = ArrayList(texts).also { it[i] = text } }
        }
        if (tools && form != null) CoverTools({ tools = false }, form.ids.first(), { searching = true }) { picture = it }
        if (searching && form != null) CoverSearch(form, { searching = false }) { searching = false; picture = it }
        picture?.let { Crop(it, say.cropCover, { picture = null }) { made -> cover = made; picture = null } }
    }
    if (leaving) AskDialog(say.discardQuestion, null, say.discard, say.keepEditing, { leaving = false }, onYes = onBack)
}

@Composable
fun Working(text: String) {
    Row(Modifier.padding(20.dp, 8.dp).semantics { liveRegion = LiveRegionMode.Polite }, Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        CircularProgressIndicator(Modifier.size(20.dp), paint.main, 2.5.dp, paint.track)
        Words(text, 15.sp, color = paint.quiet)
    }
}

@Composable
private fun Fields(
    form: TagForm, texts: List<String>, cover: String?, room: PaddingValues, onCover: () -> Unit, onKeep: () -> Unit, onUndo: () -> Unit,
    onType: (Int, String) -> Unit,
) {
    // Short fields share a line.
    val lines = remember(form) {
        form.fields.indices.fold(listOf<List<Int>>()) { all, i ->
            val last = all.lastOrNull()
            if (form.fields[i].short && last?.size == 1 && form.fields[last[0]].short) all.dropLast(1) + listOf(last + i) else all + listOf(listOf(i))
        }
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = room) {
        item {
            Row(Modifier.padding(bottom = 18.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
                Cover(cover ?: form.cover, 112.dp, cardShape)
                Column(Modifier.weight(1f), Arrangement.spacedBy(8.dp)) {
                    Words(form.coverAbout, 14.sp, color = paint.quiet, lines = 3)
                    Pill(say.changeCover, Ic.Image, onClick = onCover)
                    if (cover != null) TextBtn(say.keepCover, onClick = onKeep)
                }
            }
        }
        form.problem?.let { item { Words(it, 14.sp, color = paint.error, lines = 4, modifier = Modifier.padding(bottom = 14.dp)) } }
        items(lines) { line ->
            Row(Modifier.padding(bottom = 14.dp), Arrangement.spacedBy(10.dp)) {
                for (i in line) form.fields[i].let { f ->
                    Field(f.label, texts[i], Modifier.weight(1f), f.hint, digits = f.digits, lines = if (f.long) 6 else 1) { onType(i, it) }
                }
            }
        }
        if (form.songs > 0u) {
            item { Words(form.songsTitle, 17.sp, FontWeight.SemiBold, modifier = Modifier.padding(top = 8.dp, bottom = 10.dp)) }
            items(form.songs.toInt()) { s ->
                val at = form.fields.size + 2 * s
                Row(Modifier.padding(bottom = 8.dp), Arrangement.spacedBy(8.dp)) {
                    Field(null, texts[at], Modifier.width(64.dp), name = form.numberLabel, digits = true) { onType(at, it) }
                    Field(null, texts[at + 1], Modifier.weight(1f), name = form.titleLabel) { onType(at + 1, it) }
                }
            }
        }
        form.undo?.let { item { Pill(it, Ic.Undo, Modifier.padding(top = 10.dp), onClick = onUndo) } }
    }
}

// ── Where a cover comes from ─────────────────────────────────────────────────

/** The pictures being worked on; the last one is enough. */
private fun App.keep(picture: Bitmap): String {
    val folder = File(cacheDir, "pictures").apply { deleteRecursively(); mkdirs() }
    val clear = picture.hasAlpha()
    val file = File(folder, "${System.currentTimeMillis()}." + if (clear) "png" else "jpg")
    file.outputStream().use { picture.compress(if (clear) Bitmap.CompressFormat.PNG else Bitmap.CompressFormat.JPEG, 98, it) }
    return file.path
}

/** Reads what Android can (also HEIC, turned the right way up), no larger than useful. */
fun App.read(from: ImageDecoder.Source): String = keep(
    ImageDecoder.decodeBitmap(from) { decoder, info, _ ->
        decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        val long = maxOf(info.size.width, info.size.height)
        if (long > 3000) decoder.setTargetSize((info.size.width * 3000 / long).coerceAtLeast(1), (info.size.height * 3000 / long).coerceAtLeast(1))
    },
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun CoverTools(onClose: () -> Unit, song: Long, onSearch: () -> Unit, onPicture: (String) -> Unit) {
    val app = app
    val scope = rememberCoroutineScope()
    val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var busy by remember { mutableStateOf(false) }
    var linking by rememberSaveable { mutableStateOf(false) }
    var link by rememberSaveable { mutableStateOf("") }
    val unreadable = say.noPicture
    fun close(then: () -> Unit = {}) { scope.launch { sheet.hide(); onClose(); then() } }
    fun bring(source: (Halo) -> ImageDecoder.Source) {
        val halo = app.halo.value ?: return
        busy = true
        scope.launch {
            val got = withContext(Dispatchers.IO) {
                runCatching { source(halo) }.onFailure { app.tell(it.message.orEmpty()) }.getOrNull()?.let { from ->
                    runCatching { app.read(from) }.onFailure { app.tell(unreadable) }.getOrNull()
                }
            }
            busy = false
            if (got != null) close { onPicture(got) }
        }
    }
    val pick = rememberLauncherForActivityResult(PickVisualMedia()) { uri: Uri? ->
        if (uri != null) bring { ImageDecoder.createSource(app.contentResolver, uri) }
    }
    ModalBottomSheet(onClose, sheetState = sheet, containerColor = paint.card, contentColor = paint.onBack) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 12.dp)) {
            Words(say.changeCover, 20.sp, FontWeight.SemiBold, modifier = Modifier.padding(20.dp, 0.dp, 20.dp, 8.dp))
            if (busy) Working(say.loadingPicture)
            else {
                Line(Ic.Image, say.pickPicture, "") { pick.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly)) }
                Line(Ic.Search, say.findCover, "") { close(onSearch) }
                Line(Ic.Link, say.linkCover, "") { linking = !linking }
                if (linking) {
                    fun load() = bring { ImageDecoder.createSource(File(it.linkedCover(link))) }
                    Row(Modifier.padding(20.dp, 4.dp, 20.dp, 12.dp), Arrangement.spacedBy(8.dp), Alignment.Bottom) {
                        Field(say.linkLabel, link, Modifier.weight(1f), web = true, onDone = ::load) { link = it }
                        Pill(say.load, null, on = link.isNotBlank(), onClick = ::load)
                    }
                }
                Line(Ic.Note, say.ownCover, "") { bring { ImageDecoder.createSource(File(it.ownCover(song))) } }
            }
        }
    }
}

/** Covers other people know for this album. */
@Composable
private fun CoverSearch(form: TagForm, onBack: () -> Unit, onPicture: (String) -> Unit) {
    val app = app
    val scope = rememberCoroutineScope()
    val keys = LocalFocusManager.current
    var artist by rememberSaveable { mutableStateOf(form.artist) }
    var album by rememberSaveable { mutableStateOf(form.album) }
    var words by rememberSaveable { mutableStateOf(form.artist to form.album) }
    var busy by remember { mutableStateOf(false) }
    val unreadable = say.noPicture
    // Null: still looking.
    val hits by produceState<CoverHits?>(null, words) {
        value = null
        value = withContext(Dispatchers.IO) { app.halo.value?.findCovers(words.first, words.second) }
    }
    BackHandler { onBack() }
    Column(Modifier.fillMaxSize().background(paint.back).pointerInput(Unit) {}.page(say.findCover).statusBarsPadding()) {
        BackBar(say.findCover, onBack)
        Row(Modifier.padding(16.dp, 4.dp, 16.dp, 12.dp), Arrangement.spacedBy(8.dp), Alignment.Bottom) {
            fun go() { keys.clearFocus(); words = artist to album }
            Field(say.artist, artist, Modifier.weight(1f), onDone = ::go) { artist = it }
            Field(say.album, album, Modifier.weight(1f), onDone = ::go) { album = it }
            IconBtn(Ic.Search, say.search, back = paint.second, color = paint.onSecond, onClick = ::go)
        }
        val found = hits
        if (busy) Working(say.loadingPicture)
        else if (found == null) Working(say.lookingForCovers)
        else if (found.hits.isEmpty()) Nothing(found.empty.title, found.empty.about, Ic.Image)
        else LazyColumn(contentPadding = PaddingValues(bottom = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding() + 12.dp)) {
            items(found.hits) { hit ->
                HitRow(hit, coverShape) {
                    busy = true
                    scope.launch {
                        val got = withContext(Dispatchers.IO) {
                            runCatching { app.halo.value!!.largeCover(hit.link) }.onFailure { app.tell(it.message.orEmpty()) }.getOrNull()?.let { path ->
                                runCatching { app.read(ImageDecoder.createSource(File(path))) }.onFailure { app.tell(unreadable) }.getOrNull()
                            }
                        }
                        busy = false
                        if (got != null) onPicture(got)
                    }
                }
            }
        }
    }
}

/** A picture to choose. */
@Composable
fun HitRow(hit: CoverHit, shape: Shape, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onClick).padding(20.dp, 8.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
        Cover(hit.small, 88.dp, shape)
        Column(Modifier.weight(1f)) {
            Words(hit.title, 16.sp, FontWeight.Medium, lines = 3)
            if (hit.about.isNotEmpty()) Words(hit.about, 14.sp, color = paint.quiet)
        }
    }
}

// ── Crop ─────────────────────────────────────────────────────────────────────

private const val LARGEST = 6f

/** The square stands still, the picture moves beneath it. */
@Composable
fun Crop(path: String, title: String, onBack: () -> Unit, onDone: (String) -> Unit) {
    val app = app
    val scope = rememberCoroutineScope()
    val picture by produceState<Bitmap?>(null, path) {
        value = withContext(Dispatchers.IO) { BitmapFactory.decodeFile(path) }
        // (Android emptied the cache.)
        if (value == null) onBack()
    }
    var zoom by rememberSaveable { mutableFloatStateOf(1f) }
    /** Where the square's middle is on the picture, 0 to 1. */
    var x by rememberSaveable { mutableFloatStateOf(0.5f) }
    var y by rememberSaveable { mutableFloatStateOf(0.5f) }
    var busy by remember { mutableStateOf(false) }
    val shot = picture
    /** How much of the picture's width and height the square shows. */
    fun part(z: Float = zoom): Pair<Float, Float> {
        val side = minOf(shot!!.width, shot.height) / z
        return side / shot.width to side / shot.height
    }
    fun place(nx: Float, ny: Float, z: Float) {
        zoom = z.coerceIn(1f, LARGEST)
        val (w, h) = part()
        x = nx.coerceIn(w / 2, 1 - w / 2)
        y = ny.coerceIn(h / 2, 1 - h / 2)
    }
    fun use(cut: Cut?) {
        val halo = app.halo.value ?: return
        busy = true
        scope.launch {
            val made = withContext(Dispatchers.IO) { runCatching { halo.cutCover(path, cut) }.onFailure { app.tell(it.message.orEmpty()) }.getOrNull() }
            busy = false
            if (made != null) onDone(made)
        }
    }
    BackHandler { onBack() }
    Column(Modifier.fillMaxSize().background(paint.back).pointerInput(Unit) {}.page(title).statusBarsPadding()) {
        BackBar(title, onBack) {
            IconBtn(Ic.Minus, say.zoomOut) { if (shot != null) place(x, y, zoom / 1.25f) }
            IconBtn(Ic.Plus, say.zoomIn) { if (shot != null) place(x, y, zoom * 1.25f) }
        }
        Words(say.cropAbout, 14.sp, color = paint.quiet, lines = 2, modifier = Modifier.padding(20.dp, 0.dp, 20.dp, 12.dp))
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth().padding(horizontal = 20.dp), Alignment.Center) {
            val side = min(maxWidth, maxHeight)
            val px = with(LocalDensity.current) { side.toPx() }
            if (shot != null) Canvas(
                Modifier.size(side).clip(RoundedCornerShape(16.dp)).background(Color.Black).clipToBounds().semantics { contentDescription = "" }
                    .pointerInput(shot, px) {
                        detectTransformGestures { at, pan, by, _ ->
                            // What is under the fingers stays there.
                            val (w, h) = part()
                            val fx = x + (at.x / px - 0.5f) * w
                            val fy = y + (at.y / px - 0.5f) * h
                            val z = (zoom * by).coerceIn(1f, LARGEST)
                            val (nw, nh) = part(z)
                            place(fx - ((at.x + pan.x) / px - 0.5f) * nw, fy - ((at.y + pan.y) / px - 0.5f) * nh, z)
                        }
                    },
            ) {
                val (w, h) = part()
                val full = IntSize((size.width / w).roundToInt(), (size.height / h).roundToInt())
                val from = Offset((x - w / 2) * full.width, (y - h / 2) * full.height)
                drawImage(shot.asImageBitmap(), dstOffset = IntOffset(-from.x.roundToInt(), -from.y.roundToInt()), dstSize = full)
            }
        }
        Row(
            Modifier.padding(20.dp, 16.dp, 20.dp, WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding() + 16.dp).align(Alignment.CenterHorizontally).widthIn(max = 520.dp),
            Arrangement.spacedBy(8.dp),
        ) {
            Pill(say.useAll, null, Modifier.weight(1f), on = shot != null && !busy) { use(null) }
            Pill(say.usePart, null, Modifier.weight(1f), strong = true, on = shot != null && !busy) {
                val (w, h) = part()
                use(Cut(x - w / 2, y - h / 2, w, h))
            }
        }
    }
}
