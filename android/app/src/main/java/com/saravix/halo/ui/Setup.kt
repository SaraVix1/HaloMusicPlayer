package com.saravix.halo.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.Mode
import uniffi.halo_ffi.Pick
import uniffi.halo_ffi.Switch

@Composable
fun AppearancePage(go: Go, room: PaddingValues) {
    val app = app
    val look = look
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(room)) {
        BackBar("Appearance", go::back)
        Gap(8.dp)
        Together({
            SwitchRow(Ic.Wand, "Choose the look automatically", "Fits your phone’s own style", look.pick == Pick.AUTOMATIC) { on ->
                app.send(Action.PickLook(if (on) Pick.AUTOMATIC else if (look.material) Pick.MATERIAL else Pick.MODERN))
            }
        })
        Row(Modifier.padding(16.dp, 18.dp, 16.dp, 0.dp), Arrangement.spacedBy(14.dp)) {
            Sample("Material 3", look.material, Modifier.weight(1f), { app.send(Action.PickLook(Pick.MATERIAL)) }) { MaterialSample() }
            Sample("Modern", !look.material, Modifier.weight(1f), { app.send(Action.PickLook(Pick.MODERN)) }) { ModernSample() }
        }
        Words(look.why, 14.sp, color = paint.quiet, lines = 4, modifier = Modifier.padding(20.dp, 12.dp, 20.dp, 18.dp))
        Modes(look.mode) { app.send(Action.PickMode(it)) }
        Gap(16.dp)
        val cover: @Composable () -> Unit = {
            SwitchRow(Ic.Palette, "Colours from the cover", "Follows the song that plays", look.coverColors) { app.send(Action.Turn(Switch.COVER_COLORS, it)) }
        }
        val second: @Composable () -> Unit = {
            if (look.material) SwitchRow(Ic.Image, "Colours from the wallpaper", "When the cover has none", look.wallpaperColors) { app.send(Action.Turn(Switch.WALLPAPER_COLORS, it)) }
            else SwitchRow(Ic.Moon, "Pure black", "Saves power on OLED screens", look.pureBlack) { app.send(Action.Turn(Switch.PURE_BLACK, it)) }
        }
        if (look.material || look.dark) Together(cover, second) else Together(cover)
        Gap(16.dp)
    }
}

@Composable
private fun Modes(mode: Mode, onPick: (Mode) -> Unit) {
    val material = look.material
    val all = listOf(Mode.SYSTEM to "System", Mode.LIGHT to "Light", Mode.DARK to "Dark")
    val outer = if (material) Modifier else Modifier.clip(RoundedCornerShape(16.dp)).background(paint.card).padding(4.dp)
    Row(Modifier.padding(horizontal = 16.dp).fillMaxWidth().then(outer), Arrangement.spacedBy(if (material) 2.dp else 4.dp)) {
        all.forEachIndexed { i, (m, name) ->
            val on = m == mode
            val shape = when {
                !material -> RoundedCornerShape(12.dp)
                on -> CircleShape
                i == 0 -> RoundedCornerShape(24.dp, 8.dp, 8.dp, 24.dp)
                i == 2 -> RoundedCornerShape(8.dp, 24.dp, 24.dp, 8.dp)
                else -> RoundedCornerShape(8.dp)
            }
            val back = if (material) if (on) paint.main else paint.card else if (on) paint.high else Color.Transparent
            val color = if (material) if (on) paint.onMain else paint.onBack else if (on) paint.onBack else paint.quiet
            Box(
                Modifier.weight(1f).height(48.dp).clip(shape).background(back).clickable(role = Role.RadioButton) { onPick(m) }.semantics { selected = on },
                Alignment.Center,
            ) { Words(name, 15.sp, FontWeight.SemiBold, color) }
        }
    }
}

@Composable
private fun Sample(name: String, on: Boolean, modifier: Modifier, onPick: () -> Unit, inside: @Composable () -> Unit) {
    Column(
        modifier.clip(RoundedCornerShape(20.dp)).clickable(role = Role.RadioButton, onClick = onPick).semantics { selected = on },
        Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally,
    ) {
        Box(
            Modifier.fillMaxWidth().height(150.dp).clip(RoundedCornerShape(20.dp)).background(paint.back)
                .border(if (on) 3.dp else 1.dp, if (on) paint.main else paint.quiet, RoundedCornerShape(20.dp)),
        ) { inside() }
        Row(Modifier.padding(bottom = 6.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
            if (on) Pic(Ic.Check, 18.dp, paint.main)
            Words(name, 15.sp, if (on) FontWeight.SemiBold else FontWeight.Medium)
        }
    }
}

@Composable
private fun Bar(width: Float, height: Int, color: Color) = Box(Modifier.fillMaxWidth(width).height(height.dp).clip(CircleShape).background(color))

@Composable
private fun MaterialSample() {
    Column(Modifier.fillMaxSize()) {
        Column(Modifier.weight(1f).padding(14.dp), Arrangement.spacedBy(10.dp)) {
            Bar(0.7f, 8, paint.onBack)
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp)) {
                Box(Modifier.weight(1f).height(48.dp).clip(RoundedCornerShape(14.dp)).background(paint.main))
                Box(Modifier.weight(1f).height(48.dp).clip(RoundedCornerShape(14.dp)).background(paint.soft))
            }
        }
        Row(Modifier.fillMaxWidth().height(34.dp).background(paint.high), Arrangement.SpaceEvenly, Alignment.CenterVertically) {
            Box(Modifier.size(28.dp, 14.dp).clip(CircleShape).background(paint.main))
            repeat(2) { Box(Modifier.size(10.dp).clip(CircleShape).background(paint.quiet)) }
        }
    }
}

@Composable
private fun ModernSample() {
    Column(Modifier.fillMaxSize().padding(10.dp)) {
        Box(Modifier.fillMaxWidth().height(52.dp).clip(RoundedCornerShape(10.dp)).background(paint.main))
        Column(Modifier.weight(1f).padding(top = 9.dp), Arrangement.spacedBy(6.dp)) {
            Bar(0.7f, 7, paint.onBack)
            Bar(0.45f, 6, paint.quiet)
        }
        Row(Modifier.fillMaxWidth().height(36.dp).clip(RoundedCornerShape(14.dp)).background(paint.high).padding(horizontal = 6.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Ring(0.4f, 24.dp) { Box(Modifier.size(12.dp).clip(CircleShape).background(paint.quiet)) }
            Bar(0.8f, 6, paint.onBack)
        }
    }
}

/** Until Halo may read the music. */
@Composable
fun Welcome(onAllow: () -> Unit) {
    val colors = listOf(paint.main, paint.soft, paint.high, paint.card)
    Column(Modifier.fillMaxSize().background(paint.back).systemBarsPadding().padding(24.dp)) {
        Column(Modifier.weight(1f).fillMaxWidth().clip(cardShape), Arrangement.spacedBy(10.dp, Alignment.CenterVertically)) {
            repeat(3) { y ->
                Row(Modifier.fillMaxWidth().weight(1f, fill = false).heightIn(max = 100.dp), Arrangement.spacedBy(10.dp)) {
                    repeat(3) { x ->
                        val color = colors[(x + y * 2) % 4]
                        val shape = if (look.material && (x + y) % 2 == 1) CircleShape else RoundedCornerShape(if (look.material) 32.dp else 12.dp)
                        Box(Modifier.weight(1f).fillMaxHeight().clip(shape).background(color), Alignment.Center) {
                            if (x == 1 && y == 1) Pic(Ic.Note, 40.dp, if (color == paint.main) paint.onMain else if (color == paint.soft) paint.onSoft else paint.onBack)
                        }
                    }
                }
            }
        }
        Words("Find the music on this phone", 32.sp, FontWeight.SemiBold, lines = 3, modifier = Modifier.semantics { heading() })
        Words("Halo needs Android’s permission to see your songs. They stay on your phone.", 16.sp, color = paint.quiet, lines = 5, modifier = Modifier.padding(top = 12.dp, bottom = 24.dp))
        Pill("Allow and find my music", Ic.Note, Modifier.fillMaxWidth(), strong = true, height = 56.dp, onClick = onAllow)
    }
}
