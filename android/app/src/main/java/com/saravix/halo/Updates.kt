package com.saravix.halo

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import androidx.core.content.IntentCompat
import java.io.File
import java.io.IOException
import uniffi.halo_ffi.Action
import uniffi.halo_ffi.Answer
import uniffi.halo_ffi.UpdateAction

/** Gives Android a new version of Halo, which asks the user and puts it in place. */
object Updates {
    fun install(app: App, file: File) {
        val installer = app.packageManager.packageInstaller
        try {
            // Questions nobody answered.
            for (old in installer.mySessions) runCatching { installer.abandonSession(old.sessionId) }
            val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
            params.setAppPackageName(app.packageName)
            params.setSize(file.length())
            val id = installer.createSession(params)
            installer.openSession(id).use { session ->
                session.openWrite("halo", 0, file.length()).use { to ->
                    file.inputStream().use { it.copyTo(to) }
                    session.fsync(to)
                }
                // (Mutable: Android puts its answer in.)
                val answer = PendingIntent.getBroadcast(app, id, Intent(app, UpdateAnswers::class.java), PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE)
                session.commit(answer.intentSender)
            }
        } catch (_: IOException) {
            app.answered(Answer.NO_ROOM)
        } catch (_: SecurityException) {
            app.answered(Answer.BLOCKED)
        }
    }
}

private fun App.answered(answer: Answer) = send(Action.Update(UpdateAction.Answered(answer)))

/** What Android says to it. When it worked, this Halo has ended. */
class UpdateAnswers : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext as App
        when (intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION ->
                IntentCompat.getParcelableExtra(intent, Intent.EXTRA_INTENT, Intent::class.java)?.let { app.confirms.trySend(it) }
            PackageInstaller.STATUS_SUCCESS -> {}
            PackageInstaller.STATUS_FAILURE_ABORTED -> app.answered(Answer.NO)
            PackageInstaller.STATUS_FAILURE_STORAGE -> app.answered(Answer.NO_ROOM)
            PackageInstaller.STATUS_FAILURE_CONFLICT -> app.answered(Answer.OTHER_KEY)
            PackageInstaller.STATUS_FAILURE_BLOCKED -> app.answered(Answer.BLOCKED)
            else -> app.answered(Answer.FAILED)
        }
    }
}
