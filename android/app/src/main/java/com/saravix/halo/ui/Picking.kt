package com.saravix.halo.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.referentialEqualityPolicy
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.launch
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.SeveralAction
import uniffi.halo_ffi.Song

/** The songs picked in the list on the screen. */
class Picking(private var place: String = "", keys: Set<Long> = emptySet()) {
    /** The picked rows' [Song.key]. */
    var keys by mutableStateOf(keys)
        private set
    private var rows by mutableStateOf(emptyList<Pick>(), referentialEqualityPolicy())
    /** They can be taken out of the list: it is a playlist. */
    var removable by mutableStateOf(false)
        private set

    val on get() = keys.isNotEmpty()
    val all get() = rows.all { it.key in keys }
    /** In the list's order, not in that of the taps. */
    val picked get() = rows.filter { it.key in keys }

    fun turn(key: Long) { keys = if (key in keys) keys - key else keys + key }
    fun pickAll() { keys = rows.mapTo(HashSet()) { it.key } }
    fun end() { keys = emptySet() }

    /** Another page: nothing is picked there. */
    fun at(page: String) { if (page != place) { place = page; end() } }

    fun offer(rows: List<Pick>, removable: Boolean) {
        this.rows = rows
        this.removable = removable
        // (Some may be gone.)
        if (on) { val there = picked; if (there.size != keys.size) keys = there.mapTo(HashSet()) { it.key } }
    }

    companion object {
        val saver = Saver<Picking, List<Any>>({ listOf(it.place, it.keys.toLongArray()) }, { Picking(it[0] as String, (it[1] as LongArray).toSet()) })
    }
}

class Pick(val key: Long, val song: Long)

val LocalPicking = staticCompositionLocalOf { Picking() }
val picking: Picking @Composable get() = LocalPicking.current

/** The rows that can be picked now. */
@Composable
fun Offer(songs: List<Song>, removable: Boolean) = OfferRows(remember(songs) { songs.map { Pick(it.key, it.id) } }, removable)

@Composable
fun OfferRows(rows: List<Pick>, removable: Boolean = false) {
    val picking = picking
    SideEffect { picking.offer(rows, removable) }
}

/** At the end of a row while picking; the row itself is tapped. */
@Composable
fun Tick(picked: Boolean) = Box(Modifier.size(48.dp), Alignment.Center) {
    Box(
        Modifier.size(24.dp).clip(CircleShape).then(if (picked) Modifier.background(paint.main) else Modifier.border(2.dp, paint.quiet, CircleShape)),
        Alignment.Center,
    ) { if (picked) Pic(Ic.Check, 16.dp, paint.onMain) }
}

/** Over the page's title while picking. */
@Composable
fun PickBar(modifier: Modifier) {
    val picking = picking
    val songs = remember(picking.picked.size, picking.keys) { picking.picked.map { it.song } }
    val view = asked(songs) { it.several(songs) }
    // (Taps don't reach what is below.)
    Box(modifier.background(paint.back).clickable(null, null) {}, Alignment.CenterStart) {
        Row(Modifier.fillMaxWidth().heightIn(min = 64.dp).padding(4.dp, 4.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
            IconBtn(Ic.Close, say.stopSelecting) { picking.end() }
            Words(view?.title.orEmpty(), capped(18.sp, 1.3f), FontWeight.SemiBold, modifier = Modifier.weight(1f).semantics { heading(); liveRegion = LiveRegionMode.Polite }, lines = 2)
            TextBtn(say.selectAll, !picking.all) { picking.pickAll() }
        }
    }
}

/** What to do with the picked songs: in the place of the player bar and the main pages. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PickActions(picking: Picking, onPlaylist: (List<Long>) -> Unit, modifier: Modifier) {
    val app = app
    var more by rememberSaveable { mutableStateOf(false) }
    var removing by rememberSaveable { mutableStateOf(false) }
    val songs = remember(picking.picked.size, picking.keys) { picking.picked.map { it.song } }
    fun act(what: SeveralAction) { app.send(Action.Several(songs, what)); picking.end() }
    BackHandler { picking.end() }
    val shape = RoundedCornerShape(28.dp)
    val bar = if (look.material) modifier.fillMaxWidth().background(paint.card).navigationBarsPadding().padding(8.dp, 8.dp)
    else modifier.navigationBarsPadding().padding(12.dp, 0.dp, 12.dp, 10.dp).fillMaxWidth().shadow(16.dp, shape).clip(shape).background(paint.card).padding(8.dp, 8.dp)
    Box(bar, Alignment.Center) {
        Row(Modifier.widthIn(max = READABLE).fillMaxWidth(), Arrangement.spacedBy(2.dp)) {
            val part = Modifier.weight(1f)
            PickBtn(Ic.Play, say.play, part) { act(SeveralAction.Play) }
            PickBtn(Ic.UpNext, say.playNext, part) { act(SeveralAction.PlayNext) }
            PickBtn(Ic.Queue, say.queue, part) { act(SeveralAction.Queue) }
            PickBtn(Ic.Plus, say.playlist, part) { onPlaylist(songs) }
            PickBtn(Ic.More, say.more, part) { more = true }
        }
    }
    val view = asked(songs) { it.several(songs) }
    if (more) {
        val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true)
        val scope = rememberCoroutineScope()
        fun close(then: () -> Unit) { scope.launch { sheet.hide(); more = false; then() } }
        ModalBottomSheet({ more = false }, sheetState = sheet, containerColor = paint.card, contentColor = paint.onBack) {
            Column(Modifier.padding(bottom = 12.dp)) {
                Words(view?.title.orEmpty(), 18.sp, FontWeight.SemiBold, modifier = Modifier.padding(20.dp, 0.dp, 20.dp, 8.dp).semantics { heading() })
                Words(say.rateAll, 14.sp, color = paint.quiet, modifier = Modifier.padding(horizontal = 20.dp), lines = 2)
                Box(Modifier.fillMaxWidth().padding(vertical = 6.dp), Alignment.Center) { Stars(view?.stars?.toInt() ?: 0) { close { act(SeveralAction.Stars(it.toUByte())) } } }
                Line(Ic.Shuffle, say.shuffle, "") { close { act(SeveralAction.Shuffle) } }
                if (picking.removable) Line(Ic.Close, say.removeFromPlaylist, "") { close { removing = true } }
            }
        }
    }
    if (removing) AskDialog(view?.remove.orEmpty(), say.removeSeveralAbout, say.remove, say.cancel, { removing = false }) {
        app.send(Action.RemoveFromPlaylist(picking.picked.map { it.key }))
        picking.end()
    }
}

@Composable
private fun PickBtn(ic: Ic, name: String, modifier: Modifier, onClick: () -> Unit) = Column(
    modifier.clip(RoundedCornerShape(16.dp)).clickable(role = Role.Button, onClick = onClick).heightIn(min = 56.dp).padding(2.dp, 6.dp),
    Arrangement.spacedBy(4.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
) {
    Pic(ic, 24.dp, paint.onBack)
    Words(name, capped(12.sp, 1.3f), FontWeight.Medium, paint.onBack, lines = 2, align = TextAlign.Center)
}
