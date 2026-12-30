// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.util.Log
import com.argentum.bridge.ArgentumPhoneUse
import com.argentum.bridge.ArgentumSecureStore
import com.argentum.bridge.ArgentumSharedStorage
import com.argentum.bridge.ArgentumVoice
import org.json.JSONObject
import java.util.concurrent.ConcurrentLinkedQueue

/** The core in Rust. It runs for the whole process, with or without a screen. */
object Core {
    init {
        System.loadLibrary("main")
    }

    @JvmStatic private external fun start(context: Context, bridge: Bridge)

    @JvmStatic private external fun act(json: String)

    @JvmStatic external fun picture(name: String): ByteArray?

    @JvmStatic external fun folder(authority: String, tree: String, skill: Boolean)

    private var started = false

    /** Called on the main thread. */
    fun wake(context: Context) {
        if (!started) {
            started = true
            Background.app = context.applicationContext
            start(context.applicationContext, Bridge(context.applicationContext))
        }
    }

    /** Tells the core what was done, with the fields of the act. A field is handed over first. */
    fun act(what: String, vararg fields: Pair<String, Any?>) {
        Unsaved.give()
        tell(what, *fields)
    }

    /** One step back. If what was typed last does not fit, the page stays and says why. */
    fun back() {
        val typed = Unsaved.give()
        tell("back", "typed" to typed)
    }

    /** Tells the core of an act while a field may still be written in. */
    fun tell(what: String, vararg fields: Pair<String, Any?>) {
        val json = JSONObject().put("do", what)
        for ((name, value) in fields) {
            json.put(name, value ?: JSONObject.NULL)
        }
        act(json.toString())
    }
}

/**
 * What was typed in a field and is not handed over yet. Whatever is done next is told
 * after it, so nothing typed is lost with the page. Used on the main thread.
 */
object Unsaved {
    private var of: Any? = null
    private var hands: (() -> Unit)? = null

    fun hold(field: Any, gives: () -> Unit) {
        of = field
        hands = gives
    }

    fun drop(field: Any) {
        if (of !== field) return
        of = null
        hands = null
    }

    fun give(): Boolean {
        val gives = hands ?: return false
        of = null
        hands = null
        gives()
        return true
    }
}

/** What the core asks of Android. Its methods are called from Rust, on any thread. */
class Bridge(private val app: Context) {
    private val main = Handler(Looper.getMainLooper())
    private val news = ConcurrentLinkedQueue<() -> Unit>()
    private val takes = Runnable {
        while (true) {
            (news.poll() ?: break)()
        }
    }

    /** A part of the screen changed. It is read here, so the main thread only draws. */
    @Suppress("unused")
    fun show(part: String, json: String) {
        val change = try {
            Screen.read(part, json)
        } catch (error: Exception) {
            // The part may hold the owner's words, so only its name is written down.
            Log.e("argentum", "The part $part could not be read: ${error.javaClass.simpleName}")
            return
        }
        news.add(change)
        main.removeCallbacks(takes)
        main.post(takes)
    }

    @Suppress("unused")
    fun open(address: String): Boolean = openPage(app, address)

    @Suppress("unused")
    fun filesAccess(): Int = ArgentumSharedStorage.allFilesAccess()

    @Suppress("unused", "DEPRECATION")
    fun storage(): String? = Environment.getExternalStorageDirectory()?.absolutePath

    @Suppress("unused")
    fun voice(what: String, said: String): String? =
        ArgentumVoice.call(app, Screen.activity, what, said)

    @Suppress("unused")
    fun control(request: String): String? = ArgentumPhoneUse.call(request)

    @Suppress("unused")
    fun argentumSecretGet(key: String): ByteArray? = ArgentumSecureStore.get(app, key)

    @Suppress("unused")
    fun argentumSecretSet(key: String, value: ByteArray) = ArgentumSecureStore.set(app, key, value)

    @Suppress("unused")
    fun argentumSecretDelete(key: String) = ArgentumSecureStore.delete(app, key)
}

/** Opens a page in the browser. Other kinds of addresses would start other apps. */
fun openPage(context: Context, address: String): Boolean {
    val page = Uri.parse(address)
    if (page.scheme != "https" && page.scheme != "http") return false
    return try {
        context.startActivity(
            Intent(Intent.ACTION_VIEW, page)
                .addCategory(Intent.CATEGORY_BROWSABLE)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
        true
    } catch (_: RuntimeException) {
        false
    }
}
