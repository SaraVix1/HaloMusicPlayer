package com.saravix.halo

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.PorterDuff
import android.graphics.PorterDuffXfermode
import android.graphics.Rect
import android.graphics.RectF
import android.os.Bundle
import android.os.PowerManager
import android.util.SizeF
import android.util.TypedValue
import android.view.View
import android.widget.RemoteViews
import androidx.core.graphics.ColorUtils
import androidx.core.graphics.applyCanvas
import androidx.core.graphics.createBitmap
import androidx.core.os.BundleCompat
import com.saravix.halo.ui.Covers
import com.saravix.halo.ui.Ic
import com.saravix.halo.ui.say
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.BookWidget
import uniffi.halo_ffi.Colors
import uniffi.halo_ffi.DayNight
import uniffi.halo_ffi.Press
import uniffi.halo_ffi.SongWidget
import uniffi.halo_ffi.WidgetsView
import uniffi.halo_ffi.pressPlays

/** A widget on the home screen: what Rust says it shows, drawn. */
abstract class HaloWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) = later(context) { Widgets.draw(it, false) }
    override fun onAppWidgetOptionsChanged(context: Context, manager: AppWidgetManager, id: Int, options: Bundle) = later(context) { Widgets.draw(it, false) }

    override fun onReceive(context: Context, intent: Intent) {
        val press = pressOf(intent) ?: return super.onReceive(context, intent)
        later(context) {
            it.send(Action.Widget(press))
            // (Android may stop Halo right after.)
            delay(1500)
        }
    }

    /** Once the library is open; Android starts Halo for a widget too. */
    private fun later(context: Context, act: suspend (App) -> Unit) {
        val app = context.applicationContext as App
        val done = goAsync()
        CoroutineScope(Dispatchers.Default).launch {
            try {
                withTimeoutOrNull(9000) { app.halo.filterNotNull().first(); act(app) }
            } finally {
                done.finish()
            }
        }
    }
}

class MusicWidget : HaloWidget()

/** There while Halo Books is (App.kt). */
class BooksWidget : HaloWidget()

private const val PRESS = "com.saravix.halo.press"
private const val BOOK = "book"

fun pressOf(intent: Intent?): Press? = when (intent?.action?.removePrefix("$PRESS.")) {
    "play" -> Press.Play
    "pause" -> Press.Pause
    "next" -> Press.Next
    "previous" -> Press.Previous
    "shuffle" -> Press.Shuffle
    "love" -> Press.Love
    BOOK -> Press.PlayBook(intent?.getStringExtra(BOOK).orEmpty())
    else -> null
}

/** Android's own: only the parts that `RemoteViews` know. Sizes are in dp. */
object Widgets {
    /** The forms of the music widget, and from which size on: Android takes the nearest that fits. */
    private fun forms(draw: Drawing, s: SongWidget) = buildMap {
        for ((width, next) in listOf(SQUARE.width - 40 to null, NARROW to false, 280f to true)) {
            put(SizeF(width, 40f), draw.bar(s, next, Row.Low))
            put(SizeF(width, 76f), draw.bar(s, next, Row.Usual))
            if (next != null) put(SizeF(width, SQUARE.height), draw.bar(s, next, Row.High))
        }
        put(SQUARE, draw.square(s))
        // (More than once: else a wide one is nearer to the bar. Each its own: it remembers its size.)
        for (width in listOf(LARGE.width, 380f, 600f)) put(SizeF(width, LARGE.height), draw.large(s))
    }

    private const val NARROW = 210f
    private val SQUARE = SizeF(100f, 110f)
    private val LARGE = SizeF(250f, 150f)

    private val one = Mutex()
    private var material = false

    /** [ring]: only how far the song is. */
    suspend fun draw(app: App, ring: Boolean): Unit = one.withLock {
        val halo = app.halo.value ?: return
        val manager = AppWidgetManager.getInstance(app)
        val music = manager.getAppWidgetIds(ComponentName(app, MusicWidget::class.java))
        val books = manager.getAppWidgetIds(ComponentName(app, BooksWidget::class.java))
        val ringed = if (ring) music.filter { manager.sizes(it).any(::isSquare) }.toIntArray() else intArrayOf()
        if (if (ring) ringed.isEmpty() || material || !app.getSystemService(PowerManager::class.java).isInteractive else music.isEmpty() && books.isEmpty()) return
        val view = runCatching { halo.widgets(app.phone(false), music.any { id -> manager.sizes(id).any { it.width >= LARGE.width && it.height >= LARGE.height } }) }
            .getOrElse { return app.tell(it.message.orEmpty()) }
        material = view.material
        val draw = Drawing(app, view)
        if (ring) return view.song?.let { manager.updateAppWidget(ringed, draw.square(it)) } ?: Unit
        if (music.isNotEmpty()) manager.updateAppWidget(music, view.song?.let { RemoteViews(forms(draw, it)) } ?: RemoteViews(mapOf(SizeF(60f, 40f) to draw.empty(false, true), SizeF(60f, 100f) to draw.empty(false, false))))
        if (books.isNotEmpty()) manager.updateAppWidget(books, view.book?.let { RemoteViews(mapOf(SizeF(60f, 60f) to draw.book(it, true), SizeF(130f, 140f) to draw.book(it, false))) } ?: draw.empty(true, false))
    }

    private fun isSquare(size: SizeF) = size.height >= SQUARE.height && size.width < NARROW

    /** Upright and sideways. */
    private fun AppWidgetManager.sizes(id: Int): List<SizeF> {
        val all = getAppWidgetOptions(id)
        val known = BundleCompat.getParcelableArrayList(all, AppWidgetManager.OPTION_APPWIDGET_SIZES, SizeF::class.java)
        return known.orEmpty().ifEmpty {
            fun dp(key: String) = all.getInt(key).toFloat()
            listOf(
                SizeF(dp(AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH), dp(AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT)),
                SizeF(dp(AppWidgetManager.OPTION_APPWIDGET_MAX_WIDTH), dp(AppWidgetManager.OPTION_APPWIDGET_MIN_HEIGHT)),
            )
        }
    }
}

private enum class Row { Low, Usual, High }

private class Drawing(private val app: App, private val view: WidgetsView) {
    private val material = view.material
    private val density = app.resources.displayMetrics.density
    private fun px(dp: Int) = (dp * density).toInt()

    private fun layout(id: Int) = RemoteViews(app.packageName, id)

    /** A colour by day and by night. */
    private class Tint(val day: Int, val night: Int)
    private fun DayNight.of(pick: (Colors) -> UInt) = Tint(pick(day).toInt(), pick(night).toInt())
    private fun Tint.faint() = Tint(ColorUtils.setAlphaComponent(day, 0xa0), ColorUtils.setAlphaComponent(night, 0xa0))

    private fun RemoteViews.tint(id: Int, how: String, t: Tint) = setColorInt(id, how, t.day, t.night)
    /** (Android keeps the views, and with them the colour of a song without a cover.) */
    private fun RemoteViews.clear(id: Int) = setInt(id, "setColorFilter", Color.TRANSPARENT)
    private fun RemoteViews.round(id: Int, dp: Float) = setViewOutlinePreferredRadius(id, dp, TypedValue.COMPLEX_UNIT_DIP)
    private fun RemoteViews.back(t: Tint) {
        tint(android.R.id.background, "setBackgroundColor", t)
        // (As round as the phone's other widgets.)
        setViewOutlinePreferredRadiusDimen(android.R.id.background, android.R.dimen.system_app_widget_background_radius)
    }

    private fun fit(most: Float) = app.resources.configuration.fontScale.let { minOf(it, most) / it }

    /** [most]: so much larger than usual the form has room for. */
    private fun RemoteViews.words(title: String, about: String, large: Float, small: Float, color: Tint, most: Float) {
        val fit = fit(most)
        val words = layout(R.layout.widget_words)
        words.setTextViewText(R.id.title, title)
        words.setTextViewText(R.id.about, about)
        words.setTextViewTextSize(R.id.title, TypedValue.COMPLEX_UNIT_SP, large * fit)
        words.setTextViewTextSize(R.id.about, TypedValue.COMPLEX_UNIT_SP, small * fit)
        words.tint(R.id.title, "setTextColor", color)
        words.tint(R.id.about, "setTextColor", color)
        removeAllViews(R.id.words)
        addView(R.id.words, words)
    }

    private val icons = mutableMapOf<Triple<Ic, Int, Boolean>, Bitmap>()

    private fun RemoteViews.button(id: Int, ic: Ic, size: Int, color: Tint, name: String, press: Press, filled: Boolean = true) {
        setImageViewBitmap(id, icons.getOrPut(Triple(ic, size, filled)) { ic.bitmap(px(size), material, filled) })
        tint(id, "setColorFilter", color)
        setContentDescription(id, name)
        setOnClickPendingIntent(id, does(press))
    }

    /** [size]: of the button. Material 3: rounder while paused. */
    private fun RemoteViews.play(size: Int, playing: Boolean, back: Tint, color: Tint, press: Press) {
        button(R.id.play, if (playing) Ic.Pause else Ic.Play, size * 9 / 20, color, if (playing) say.pause else say.play, if (playing) Press.Pause else press)
        tint(R.id.play, "setBackgroundColor", back)
        round(R.id.play, if (material && playing) size * 0.35f else size / 2f)
    }

    private fun does(press: Press): PendingIntent {
        val (name, code) = when (press) {
            Press.Play -> "play" to 1
            Press.Pause -> "pause" to 2
            Press.Next -> "next" to 3
            Press.Previous -> "previous" to 4
            Press.Shuffle -> "shuffle" to 5
            Press.Love -> "love" to 6
            is Press.PlayBook -> BOOK to 7
        }
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        fun to(what: Class<*>) = Intent(app, what).setAction("$PRESS.$name").apply { if (press is Press.PlayBook) putExtra(BOOK, press.key) }
        // What starts sound has to come from the service, or Android forbids it.
        return if (pressPlays(press)) PendingIntent.getForegroundService(app, code, to(PlaybackService::class.java), flags)
        else PendingIntent.getBroadcast(app, code, to(MusicWidget::class.java), flags)
    }

    private fun RemoteViews.opens(books: Boolean) = setOnClickPendingIntent(
        android.R.id.background,
        Intent(app, if (books) BooksActivity::class.java else MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            .let { PendingIntent.getActivity(app, if (books) 1 else 0, it, PendingIntent.FLAG_IMMUTABLE) },
    )

    // ── Covers ───────────────────────────────────────────────────────────────

    /** Pixels: enough for the largest form. (Android refuses widgets with too much in pictures.) */
    private val side = minOf(px(150), 400)
    private val covers = mutableMapOf<String?, Bitmap?>()

    private fun cover(path: String?): Bitmap? = covers.getOrPut(path) {
        path ?: return@getOrPut null
        val key = "widget $path"
        Covers.kept.get(key) ?: Covers.read(path, side)?.let { square(it) }?.also { Covers.kept.put(key, it) }
    }

    private fun square(all: Bitmap): Bitmap {
        val part = minOf(all.width, all.height)
        val (x, y) = (all.width - part) / 2 to (all.height - part) / 2
        return createBitmap(side, side).applyCanvas { drawBitmap(all, Rect(x, y, x + part, y + part), Rect(0, 0, side, side), SMOOTH) }
    }

    private fun RemoteViews.cover(path: String?, colors: DayNight, radius: Float, empty: Ic = Ic.Note) {
        val image = cover(path)
        if (image != null) {
            setImageViewBitmap(R.id.cover, image)
            clear(R.id.cover)
        } else {
            setImageViewBitmap(R.id.cover, blank(empty))
            tint(R.id.cover, "setColorFilter", colors.of { it.quiet })
            tint(R.id.cover, "setBackgroundColor", colors.of { it.high })
        }
        round(R.id.cover, radius)
    }

    private val blanks = mutableMapOf<Ic, Bitmap>()

    private fun blank(ic: Ic) = blanks.getOrPut(ic) {
        createBitmap(side, side, Bitmap.Config.ALPHA_8).applyCanvas { ic.bitmap(side * 2 / 5, material, false).let { drawBitmap(it, side * 0.3f, side * 0.3f, null) } }
    }

    // ── The forms ────────────────────────────────────────────────────────────

    private val music = view.songColors
    private val back = music.of { if (material) it.soft else it.card }
    private val text = music.of { if (material) it.onSoft else it.onBack }
    private val main = music.of { it.main }
    private val onMain = music.of { it.onMain }

    /** [next]: with that button; null: no words either. (Each form has a layout: Android keeps the views, and would keep their sizes.) */
    fun bar(s: SongWidget, next: Boolean?, row: Row) = layout(
        when (row) {
            Row.Low -> if (next == null) R.layout.widget_mini_low else R.layout.widget_bar_low
            Row.Usual -> if (next == null) R.layout.widget_mini else R.layout.widget_bar
            Row.High -> R.layout.widget_bar_high
        },
    ).apply {
        back(back)
        opens(false)
        cover(s.cover, music, if (material) 16f else 12f)
        play(if (row == Row.Low) 40 else if (next == null) 48 else 52, s.isPlaying, main, onMain, Press.Play)
        if (next == null) return@apply
        words(s.title, s.artist, if (row == Row.Low) 15f else 16f, 13f, text, if (row == Row.Low) 1.15f else 1.6f)
        button(R.id.next, Ic.Next, 24, text, say.next, Press.Next)
        setViewVisibility(R.id.next, if (next) View.VISIBLE else View.GONE)
    }

    fun large(s: SongWidget) = layout(R.layout.widget_large).apply {
        back(back)
        opens(false)
        cover(s.cover, music, if (material) 20f else 12f)
        words(s.title, s.artist, 18f, 14f, text, 1.6f)
        fun lit(on: Boolean) = if (on) main else if (material) text.faint() else music.of { it.quiet }
        button(R.id.shuffle, Ic.Shuffle, 22, lit(s.shuffle), s.shuffleText, Press.Shuffle, filled = false)
        button(R.id.previous, Ic.Previous, 26, text, say.previous, Press.Previous)
        play(60, s.isPlaying, main, onMain, Press.Play)
        button(R.id.next, Ic.Next, 26, text, say.next, Press.Next)
        button(R.id.love, Ic.Heart, 22, lit(s.loved == true), s.loveText, Press.Love, filled = s.loved == true)
        // (Its place stays, and the others in the middle.)
        setViewVisibility(R.id.love, if (s.loved != null) View.VISIBLE else View.INVISIBLE)
    }

    fun square(s: SongWidget) = layout(if (material) R.layout.widget_square_material else R.layout.widget_square_modern).apply {
        back(back)
        opens(false)
        setContentDescription(android.R.id.background, s.title)
        play(if (material) 56 else 52, s.isPlaying, main, onMain, Press.Play)
        if (material) return@apply cover(s.cover, music, 0f)
        val image = cover(s.cover)
        setImageViewBitmap(R.id.cover, disc(image))
        if (image == null) tint(R.id.cover, "setColorFilter", music.of { it.high }) else clear(R.id.cover)
        setImageViewBitmap(R.id.track, arc(1f))
        tint(R.id.track, "setColorFilter", music.of { it.track })
        setImageViewBitmap(R.id.ring, arc(s.at))
        tint(R.id.ring, "setColorFilter", main)
    }

    /** The cover as a record, with room for the ring. */
    private fun disc(image: Bitmap?) = createBitmap(side, side).applyCanvas {
        val edge = side * 0.07f
        drawOval(RectF(edge, edge, side - edge, side - edge), Paint(Paint.ANTI_ALIAS_FLAG).apply { color = Color.WHITE })
        if (image != null) drawBitmap(image, null, RectF(edge, edge, side - edge, side - edge), Paint(SMOOTH).apply { xfermode = PorterDuffXfermode(PorterDuff.Mode.SRC_IN) })
    }

    private fun arc(at: Float) = createBitmap(side, side, Bitmap.Config.ALPHA_8).applyCanvas {
        val wide = side * 0.028f
        drawArc(RectF(wide, wide, side - wide, side - wide), -90f, 360f * at, false, Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = Color.WHITE
            style = Paint.Style.STROKE
            strokeWidth = wide
            strokeCap = Paint.Cap.ROUND
        })
    }

    fun book(b: BookWidget, small: Boolean) = layout(if (small) R.layout.widget_book_small else R.layout.widget_book).apply {
        val colors = view.bookColors
        val text = colors.of { if (material) it.onThird else it.onBack }
        back(colors.of { if (material) it.third else it.card })
        opens(true)
        cover(b.cover, colors, if (material) 14f else 10f, Ic.Book)
        words(b.title, b.about, 15f, 13f, text, if (small) 1.15f else 1.6f)
        play(if (small) 40 else 48, b.isPlaying, if (material) text else colors.of { it.high }, if (material) colors.of { it.third } else text, Press.PlayBook(b.key))
    }

    fun empty(books: Boolean, low: Boolean) = layout(if (low) R.layout.widget_empty_low else R.layout.widget_empty).apply {
        val colors = if (books) view.bookColors else music
        back(colors.of { it.card })
        opens(books)
        setImageViewBitmap(R.id.cover, (if (books) Ic.Book else Ic.Note).bitmap(px(28), material, false))
        tint(R.id.cover, "setColorFilter", colors.of { it.main })
        setTextViewText(R.id.title, if (books) view.noBook else view.noSong)
        setTextViewTextSize(R.id.title, TypedValue.COMPLEX_UNIT_SP, 14 * fit(1.15f))
        tint(R.id.title, "setTextColor", colors.of { it.onBack })
    }

    private companion object {
        val SMOOTH = Paint(Paint.FILTER_BITMAP_FLAG or Paint.ANTI_ALIAS_FLAG)
    }
}
