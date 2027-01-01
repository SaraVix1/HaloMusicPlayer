package com.saravix.halo.ui

import android.text.format.DateFormat
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.SleepChoice
import uniffi.halo_ffi.Sleeping
import uniffi.halo_ffi.sleepStart

/** In now playing: opens the sleep timer, or shows what is left of it and cancels it. */
@Composable
fun SleepBtn(onOpen: () -> Unit) {
    val app = app
    val left = sleeping()
    if (left == null) IconBtn(Ic.Moon, say.sleepTimer, Modifier.width(SIDE), pic = 22.dp, color = paint.quiet, onClick = onOpen)
    else Column(
        Modifier.width(SIDE).clip(RoundedCornerShape(12.dp)).clickable(role = Role.Button) { app.send(Action.CancelSleep) }
            .semantics(mergeDescendants = true) { contentDescription = left.text }.heightIn(min = 48.dp),
        Arrangement.Center, Alignment.CenterHorizontally,
    ) {
        Pic(Ic.Moon, 20.dp, paint.main, true)
        Words(left.short, 12.sp, FontWeight.SemiBold, paint.main)
    }
}

/** Only what is left, while the timer runs. */
@Composable
fun SleepLeft() { if (sleeping() != null) SleepBtn {} }

@Composable
private fun sleeping(): Sleeping? {
    val sleeps by app.sleeps.collectAsStateWithLifecycle()
    var turn by remember { mutableIntStateOf(0) }
    val left = asked(sleeps, turn) { it.sleeping() }
    LaunchedEffect(left, turn) { if (left != null) { delay(left.againMs.toLong()); turn++ } }
    return left
}

/** The same on a book's page. */
@Composable
fun SleepPill(modifier: Modifier, onOpen: () -> Unit) {
    val app = app
    val left = sleeping()
    if (left == null) Pill(say.sleepTimer, Ic.Moon, modifier, onClick = onOpen)
    else Pill(left.short, Ic.Moon, modifier.semantics { contentDescription = left.text }, strong = true) { app.send(Action.CancelSleep) }
}

/** Either side of the stars. */
val SIDE = 56.dp

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SleepSheet(book: Boolean = false, onClose: () -> Unit) {
    val app = app
    val context = LocalContext.current
    val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    val all = pick.sleep
    val first = pick.sleepFirst.toInt()
    var chosen by rememberSaveable { mutableIntStateOf(first) }
    var end by rememberSaveable { mutableStateOf(false) }
    var fade by rememberSaveable { mutableStateOf(true) }
    val minutes = all[chosen].minutes.takeIf { !end }
    // (The time goes on while one chooses.)
    val start by produceState("", minutes) { while (true) { value = sleepStart(minutes, DateFormat.is24HourFormat(context), book); delay(1000) } }
    ModalBottomSheet(onClose, sheetState = sheet, containerColor = paint.card, contentColor = paint.onBack) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(16.dp, 0.dp, 16.dp, 16.dp), Arrangement.spacedBy(8.dp)) {
            Words(say.sleepTimer, 22.sp, FontWeight.SemiBold, modifier = Modifier.padding(4.dp, 0.dp, 4.dp, 8.dp).semantics { heading() })
            all.chunked(3).forEachIndexed { y, row ->
                Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
                    row.forEachIndexed { x, choice ->
                        val i = y * 3 + x
                        Tile(choice, !end && i == chosen, Modifier.weight(1f)) { chosen = i; end = false }
                    }
                }
            }
            Column(Modifier.padding(vertical = 4.dp)) {
                SwitchRow(if (book) Ic.Book else Ic.Note, if (book) say.endOfChapter else say.endOfSong, null, end) { end = it }
                SwitchRow(Ic.Sound, say.fadeOut, say.fadeOutAbout, fade) { fade = it }
            }
            Pill(start, Ic.Moon, Modifier.fillMaxWidth(), strong = true, height = 56.dp) {
                app.send(Action.Sleep(minutes, fade))
                scope.launch { sheet.hide(); onClose() }
            }
        }
    }
}

@Composable
private fun Tile(choice: SleepChoice, on: Boolean, modifier: Modifier, onClick: () -> Unit) {
    val color = if (on) paint.onMain else paint.onBack
    Box(
        modifier.clip(if (look.material && on) CircleShape else RoundedCornerShape(if (look.material) 20.dp else 16.dp))
            .background(if (on) paint.main else paint.high).clickable(role = Role.RadioButton, onClick = onClick)
            .semantics(mergeDescendants = true) { selected = on }.heightIn(min = 72.dp).padding(4.dp),
        Alignment.Center,
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            Words(choice.number, 22.sp, FontWeight.SemiBold, color, Modifier.alignByBaseline())
            Words(choice.unit, 14.sp, FontWeight.Medium, color, Modifier.alignByBaseline())
        }
    }
}
