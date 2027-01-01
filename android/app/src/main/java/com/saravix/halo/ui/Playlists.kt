package com.saravix.halo.ui

import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.min
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.Entry
import uniffi.halo_ffi.Mark
import uniffi.halo_ffi.PlaylistRow
import uniffi.halo_ffi.Rule
import uniffi.halo_ffi.RuleChange
import uniffi.halo_ffi.RuleDraft
import uniffi.halo_ffi.SeveralAction
import uniffi.halo_ffi.Shown
import uniffi.halo_ffi.changeRules
import uniffi.halo_ffi.showRules

// ── The Playlists tab ────────────────────────────────────────────────────────

private val Mark.pic get() = when (this) {
    Mark.ADDED -> Ic.Calendar
    Mark.MOST_PLAYED -> Ic.Speed
    Mark.RATED -> Ic.Star
    Mark.NEVER_PLAYED -> Ic.Wand
    Mark.RECENT -> Ic.Recent
    Mark.OWN -> Ic.Playlists
}

/** A playlist's picture: four of its covers, or a smart playlist's sign. */
@Composable
fun Mosaic(covers: List<String>, mark: Mark?, size: Dp, shape: Shape) {
    Box(Modifier.size(size).clip(shape).background(if (mark != null) paint.soft else paint.high), Alignment.Center) {
        when {
            mark != null -> Pic(mark.pic, size * 0.42f, paint.onSoft)
            covers.isEmpty() -> Pic(Ic.Playlists, size * 0.42f, paint.quiet)
            covers.size < 4 -> Cover(covers[0], size, RoundedCornerShape(0.dp))
            else -> Column { covers.chunked(2).forEach { two -> Row { two.forEach { Cover(it, size / 2, RoundedCornerShape(0.dp)) } } } }
        }
    }
}

@Composable
fun PlaylistsPage(go: Go, room: PaddingValues) {
    val app = app
    val changes by app.changes.collectAsStateWithLifecycle()
    var at by rememberSaveable { mutableIntStateOf(0) }
    var new by rememberSaveable { mutableIntStateOf(0) }
    val shown = pick.playlists[at].shown
    val all = asked(changes, shown) { it.playlists(shown) }
    Column(Modifier.fillMaxSize().padding(top = room.calculateTopPadding())) {
        BigTitle(say.playlists) {
            var open by remember { mutableStateOf(false) }
            Box {
                IconBtn(Ic.Plus, say.newList) { open = true }
                Menu(open, { open = false }, listOf(say.newPlaylist, say.newSmartPlaylist)) { new = it + 1 }
            }
            if (look.material && space == Space.Phone) IconBtn(Ic.Settings, say.settings, onClick = go::settings)
        }
        Chips(pick.playlists.map { it.name }, at) { at = it }
        Gap(8.dp)
        if (all != null) LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = room.calculateBottomPadding())) {
            all.empty?.let { e ->
                item { Nothing(e.title, e.about) }
                item { Box(Modifier.fillMaxWidth().padding(16.dp), Alignment.Center) { Pill(say.newPlaylist, Ic.Plus, strong = true) { new = 1 } } }
            }
            items(all.manual) { ListRow(it, { go.list(it.list) }) { app.send(Action.PlayList(it.list, null)) } }
            if (all.smart.isNotEmpty()) item {
                Words(say.smartUpdate, 14.sp, FontWeight.SemiBold, paint.quiet, Modifier.padding(20.dp, 16.dp, 20.dp, 6.dp).semantics { heading() }, lines = 2)
            }
            items(all.smart) { ListRow(it, { go.list(it.list) }) { app.send(Action.PlayList(it.list, null)) } }
        }
    }
    if (new > 0) {
        val smart = new == 2
        NameDialog(if (smart) say.newSmartPlaylist else say.newPlaylist, say.create, "", { new = 0 }) { app.send(Action.NewPlaylist(it, smart)) }
    }
}

@Composable
private fun ListRow(r: PlaylistRow, onOpen: () -> Unit, onPlay: (() -> Unit)?) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 8.dp).clip(RoundedCornerShape(if (look.material) 16.dp else 12.dp)).clickable(onClick = onOpen)
            .heightIn(min = 72.dp).padding(start = 12.dp, end = 4.dp),
        Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
    ) {
        Mosaic(r.covers, r.mark, 56.dp, RoundedCornerShape(if (look.material) 16.dp else 8.dp))
        Column(Modifier.weight(1f)) {
            Words(r.title, 16.sp, FontWeight.Medium)
            Words(r.about, if (look.material) 14.sp else 13.sp, color = paint.quiet)
        }
        r.play?.let { name -> if (onPlay != null) IconBtn(Ic.Play, name, pic = 20.dp, filled = true, onClick = onPlay) }
    }
}

/** Which playlist gets [song]. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PlaylistSheet(songs: List<Long>, onDone: () -> Unit, onClose: () -> Unit) {
    val app = app
    val changes by app.changes.collectAsStateWithLifecycle()
    val all = asked(changes) { it.playlists(Shown.MANUAL) } ?: return
    val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    var naming by rememberSaveable { mutableStateOf(false) }
    fun close(then: () -> Unit) { scope.launch { then(); sheet.hide(); onClose() } }
    ModalBottomSheet(onClose, sheetState = sheet, containerColor = paint.card, contentColor = paint.onBack) {
        LazyColumn(contentPadding = PaddingValues(bottom = 12.dp)) {
            item { Words(say.addToPlaylist, 18.sp, FontWeight.SemiBold, modifier = Modifier.padding(20.dp, 0.dp, 20.dp, 10.dp).semantics { heading() }) }
            item {
                Row(
                    Modifier.fillMaxWidth().padding(horizontal = 8.dp).clip(RoundedCornerShape(16.dp)).clickable(role = Role.Button) { naming = true }.heightIn(min = 72.dp).padding(horizontal = 12.dp),
                    Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
                ) {
                    Box(Modifier.size(56.dp).clip(coverShape).background(paint.main), Alignment.Center) { Pic(Ic.Plus, 24.dp, paint.onMain) }
                    Words(say.newPlaylist, 16.sp, FontWeight.Medium)
                }
            }
            items(all.manual) { ListRow(it, { close { app.send(Action.Several(songs, SeveralAction.AddTo(it.id))); onDone() } }, null) }
        }
    }
    if (naming) NameDialog(say.newPlaylist, say.create, "", { naming = false }) { close { app.send(Action.Several(songs, SeveralAction.NewPlaylist(it))); onDone() } }
}

// ── The rule editor ──────────────────────────────────────────────────────────

/** Keeps an unsaved draft when the phone is turned. */
private val draftSaver = listSaver<RuleDraft?, String>(
    { d -> if (d == null) emptyList() else listOf(d.name, d.matching, d.sort, d.direction, d.limit) + d.rules.flatMap { listOf(it.field, it.compare, it.value) } },
    { l -> if (l.isEmpty()) null else RuleDraft(l[0], l[1], l.drop(5).chunked(3).map { Rule(it[0], it[1], it[2]) }, l[2], l[3], l[4]) },
)

@Composable
fun RulesPage(id: Long, go: Go, room: PaddingValues) {
    val app = app
    val start = asked(id) { it.rules(id) } ?: return
    var changed by rememberSaveable(stateSaver = draftSaver) { mutableStateOf<RuleDraft?>(null) }
    var leaving by rememberSaveable { mutableStateOf(false) }
    val draft = changed ?: start.draft
    val view = remember(draft) { showRules(draft) }
    val changes by app.changes.collectAsStateWithLifecycle()
    val count = asked(draft, changes) { it.countRules(draft) }
    val free = !start.locked
    fun change(c: RuleChange) { changed = changeRules(draft, c) }
    fun leave() { if (draft != start.draft) leaving = true else go.back() }
    BackHandler { leave() }
    val keys = WindowInsets.ime.asPaddingValues().calculateBottomPadding()
    Column(Modifier.fillMaxSize().padding(top = room.calculateTopPadding(), bottom = maxOf(room.calculateBottomPadding(), keys))) {
        BackBar(start.title, ::leave) {
            if (free) {
                Pill(say.save, null, strong = true, height = 44.dp, on = view.canSave) { app.send(Action.SaveRules(id, draft)); go.back() }
                Gap(12.dp)
            }
        }
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
            Field(say.playlistName, draft.name, Modifier.padding(top = 8.dp, bottom = 16.dp), on = free) { change(RuleChange.Name(it)) }
            Row(Modifier.padding(bottom = 14.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                Words(say.songsMustMatch, 15.sp, modifier = Modifier.weight(1f), lines = 2)
                Select(say.songsMustMatch, view.matching, on = free) { change(RuleChange.Matching(it)) }
            }
            if (view.rules.isEmpty()) Words(say.noRules, 15.sp, color = paint.quiet, lines = 3, modifier = Modifier.padding(bottom = 14.dp))
            view.rules.forEachIndexed { i, r ->
                val at = i.toUInt()
                Row(
                    Modifier.padding(bottom = 8.dp).fillMaxWidth().clip(RoundedCornerShape(if (look.material) 20.dp else 16.dp)).background(paint.card).padding(10.dp, 10.dp, if (free) 4.dp else 10.dp, 10.dp),
                    Arrangement.spacedBy(4.dp), Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f), Arrangement.spacedBy(8.dp)) {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Select(say.ruleField, r.field, Modifier.weight(1f), free) { change(RuleChange.Field(at, it)) }
                            Select(say.ruleCompare, r.compare, Modifier.weight(1f), free) { change(RuleChange.Compare(at, it)) }
                        }
                        if (r.entry == Entry.DAY) DayField(r.value, r.hint, free) { change(RuleChange.Day(at, it)) }
                        else Field(null, r.value, hint = r.hint, name = say.ruleValue, on = free, digits = r.entry == Entry.DIGITS) { change(RuleChange.Value(at, it)) }
                    }
                    if (free) IconBtn(Ic.Close, say.removeRule, pic = 20.dp, color = paint.quiet) { change(RuleChange.Remove(at)) }
                }
            }
            if (free) Pill(say.addRule, Ic.Plus, Modifier.padding(top = 4.dp, bottom = 14.dp)) { change(RuleChange.Add) }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Labelled(say.sortBy, Modifier.weight(1f)) { Select(say.sortBy, view.sort, Modifier.fillMaxWidth(), free) { change(RuleChange.Sort(it)) } }
                Labelled(say.sortDirection, Modifier.weight(1f)) { Select(say.sortDirection, view.direction, Modifier.fillMaxWidth(), free) { change(RuleChange.Direction(it)) } }
            }
            Gap(12.dp)
            Labelled(say.limit) { Field(null, draft.limit, hint = say.limitHint, name = say.limit, on = free, digits = true) { change(RuleChange.Limit(it)) } }
            Gap(12.dp)
        }
        Words(count.orEmpty(), 15.sp, FontWeight.SemiBold, paint.main, Modifier.fillMaxWidth().padding(16.dp, 10.dp), align = TextAlign.Center)
    }
    if (leaving) AskDialog(say.discardQuestion, null, say.discard, say.keepEditing, { leaving = false }, onYes = go::back)
}

@Composable
private fun Labelled(name: String, modifier: Modifier = Modifier, inside: @Composable () -> Unit) {
    Column(modifier, Arrangement.spacedBy(6.dp)) { Words(name, 13.sp, color = paint.quiet); inside() }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun DayField(day: String, hint: String, on: Boolean, onPick: (Long) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(RoundedCornerShape(12.dp)).background(paint.high).clickable(on, role = Role.Button) { open = true }.padding(horizontal = 14.dp),
        Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
    ) {
        Words(day.ifEmpty { hint }, 15.sp, FontWeight.Medium, if (day.isEmpty()) paint.quiet else paint.onBack, Modifier.weight(1f))
        Pic(Ic.Calendar, 18.dp, paint.quiet)
    }
    if (open) {
        val state = rememberDatePickerState()
        DatePickerDialog(
            { open = false },
            { TextBtn(say.save, state.selectedDateMillis != null) { state.selectedDateMillis?.let(onPick); open = false } },
            dismissButton = { TextBtn(say.cancel) { open = false } },
        ) { DatePicker(state) }
    }
}
