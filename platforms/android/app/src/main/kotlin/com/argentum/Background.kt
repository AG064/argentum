// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.IBinder
import android.util.Log

/**
 * Work goes on when the app leaves the screen. Android lets it only while a notification
 * says so, and only while there is work.
 */
object Background {
    private const val LIVE = 1
    private const val NEWS = 2

    private var last: Works? = null
    private var asked = false

    /** Set when the core starts. */
    lateinit var app: Context

    /** The app is on screen, so it needs no notification to be noticed. */
    var isSeen = false
        set(value) {
            field = value
            if (value) manager().cancel(NEWS)
        }

    private fun manager() = app.getSystemService(NotificationManager::class.java)

    fun follow(works: Works?) {
        val before = last
        last = works
        if (works?.live == true) {
            ask()
            if (before?.live != true) {
                begin()
            } else {
                manager().notify(LIVE, live())
            }
        } else if (before?.live == true) {
            service?.end()
        }
        val news = when {
            isSeen || works == null -> false
            works.live -> works.asks && before?.asks != true
            else -> before?.live == true
        }
        if (news) manager().notify(NEWS, news(works!!))
        // It was answered on another device, or goes on by itself.
        if (works?.live == true && !works.asks) manager().cancel(NEWS)
    }

    private fun begin() {
        try {
            app.startForegroundService(Intent(app, WorkService::class.java))
        } catch (error: RuntimeException) {
            // Android allows it only from the screen. The work goes on while it can.
            Log.w("argentum", "No background work: ${error.javaClass.simpleName}")
        }
    }

    /** Asked once, when the first work begins. Without it the work goes on all the same. */
    private fun ask() {
        val activity = Screen.activity
        if (asked || activity == null || Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
        asked = true
        val allowed = activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) ==
            PackageManager.PERMISSION_GRANTED
        val notes = activity.getSharedPreferences("screen", Context.MODE_PRIVATE)
        if (allowed || notes.getBoolean("asked-for-notices", false)) return
        notes.edit().putBoolean("asked-for-notices", true).apply()
        activity.askForNotices()
    }

    private fun build(channel: String, name: String, how: Int): Notification.Builder {
        manager().createNotificationChannel(NotificationChannel(channel, name, how))
        val opens = PendingIntent.getActivity(
            app,
            0,
            Intent(app, ArgentumActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        return Notification.Builder(app, channel)
            .setSmallIcon(R.drawable.ic_notice)
            .setContentIntent(opens)
    }

    private fun live(): Notification {
        val works = last
        val name = Screen.say("working").ifEmpty { app.getString(R.string.app_name) }
        return build("work", name, NotificationManager.IMPORTANCE_LOW)
            .setContentTitle(works?.title)
            .setContentText(works?.text)
            .setOngoing(true)
            .setShowWhen(false)
            .setCategory(Notification.CATEGORY_PROGRESS)
            .setProgress(0, 0, works?.asks != true)
            .build()
    }

    private fun news(works: Works): Notification {
        val (channel, name, how) = if (works.asks) {
            Triple("answers", "needs-you", NotificationManager.IMPORTANCE_HIGH)
        } else {
            Triple("done", "done", NotificationManager.IMPORTANCE_DEFAULT)
        }
        return build(channel, Screen.say(name), how)
            .setContentTitle(works.title)
            .setContentText(works.text)
            .setAutoCancel(true)
            .build()
    }

    /** The service that runs, once Android made it. */
    private var service: WorkService? = null

    fun began(service: WorkService) {
        this.service = service
        // Android wants the notification even when the work is over by now.
        service.startForeground(LIVE, live())
        if (last?.live != true) service.end()
    }

    fun ended() {
        service = null
    }
}

/** Holds the notification. The work itself is done by the core in this process. */
class WorkService : Service() {
    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        Background.began(this)
        // After Android ended the app there is no work left to go on with.
        return START_NOT_STICKY
    }

    fun end() {
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        Background.ended()
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null
}
