// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.Snapshot
import org.json.JSONArray
import org.json.JSONObject
import org.json.JSONTokener
import java.lang.ref.WeakReference

/**
 * The last state of each part of the screen. It stays while the app has no activity, so
 * a new one shows at once what was there.
 */
object Screen {
    private var held = WeakReference<ArgentumActivity>(null)

    /** The activity that is there, for what only one can do. */
    var activity: ArgentumActivity?
        get() = held.get()
        set(value) {
            held = WeakReference(value)
        }

    var look by mutableStateOf(Look.FIRST)
        private set
    var trust by mutableStateOf(Trust.FIRST)
        private set
    var words by mutableStateOf(emptyMap<String, String>())
        private set
    var head by mutableStateOf(Head.EMPTY)
        private set
    var side by mutableStateOf(Side.EMPTY)
        private set
    var home by mutableStateOf(emptyList<Card>())
        private set
    var beside by mutableStateOf(emptyList<Card>())
        private set
    var above by mutableStateOf(emptyList<Bar>())
        private set
    var card by mutableStateOf<Bar?>(null)
        private set
    var asking by mutableStateOf<Asking?>(null)
        private set
    var box by mutableStateOf(Composer.EMPTY)
        private set
    var ask by mutableStateOf<Ask?>(null)
        private set
    var asks by mutableStateOf<Asked?>(null)
        private set
    var toast by mutableStateOf<Toast?>(null)
        private set
    var page by mutableStateOf<Page?>(null)
        private set
    var sheet by mutableStateOf<Page?>(null)
        private set

    /** How many pages lie over the chat. */
    var depth by mutableIntStateOf(0)
        private set

    /** The text of the message as the core last changed it, and how often it did. */
    var written by mutableStateOf("")
        private set
    var turned by mutableStateOf(0L)
        private set
    val chat = mutableStateListOf<ChatLine>()
    val scroll = Follows()

    /** Something was drawn already, so the first picture is no empty one. */
    var ready by mutableStateOf(false)
        private set

    fun say(name: String): String = words[name].orEmpty()

    /** Reads a part and returns what has to be done with it on the main thread. */
    fun read(part: String, json: String): () -> Unit {
        val value = JSONTokener(json).nextValue()
        val fields = value as? JSONObject
        val list = value as? JSONArray
        return when (part) {
            "look" -> Look.of(fields!!).let { { look = it } }
            "trust" -> Trust.of(fields!!).let { { trust = it } }
            "words" -> {
                val all = fields!!.keys().asSequence().associateWith { fields.getString(it) }
                val change = { words = all }
                change
            }
            "head" -> Head.of(fields!!).let {
                {
                    head = it
                    ready = true
                }
            }
            "side" -> Side.of(fields!!).let { { side = it } }
            "home" -> list.all(Card::of).let { { home = it } }
            "beside" -> list.all(Card::of).let { { beside = it } }
            "above" -> list.all(Bar::of).let { { above = it } }
            "card" -> fields?.let(Bar::of).let { { card = it } }
            "asking" -> fields?.let(Asking::of).let { { asking = it } }
            "box" -> Composer.of(fields!!).let { { box = it } }
            "text" -> {
                val (count, text) = fields!!.getLong("turned") to fields.word("text")
                val change = {
                    written = text
                    turned = count
                }
                change
            }
            "ask" -> fields?.let(Ask::of).let { { ask = it } }
            "asks" -> fields?.let(Asked::of).let { { asks = it } }
            "toast" -> fields?.let {
                Toast(it.getLong("id"), it.word("text"), it.wordOrNull("act"))
            }.let { { toast = it } }
            "page" -> {
                val (count, one) = fields!!.getInt("depth") to
                    fields.optJSONObject("page")?.let(Page::of)
                val change = {
                    depth = count
                    page = one
                }
                change
            }
            "sheet" -> fields?.let(Page::of).let { { sheet = it } }
            "chat" -> chatPatch(fields!!)
            "works" -> fields?.let {
                Works(it.word("title"), it.word("text"), it.flag("live"), it.flag("asks"))
            }.let { { Background.follow(it) } }
            "want" -> {
                val change = { activity?.want(fields!!) ?: Unit }
                change
            }
            // A newer core may say more than this screen draws.
            else -> { {} }
        }
    }

    private fun chatPatch(patch: JSONObject): () -> Unit {
        val put = patch.getJSONArray("put").all(ChatLine::of)
        val (at, cut, fresh) = Triple(patch.getInt("at"), patch.getInt("cut"), patch.flag("fresh"))
        return {
            if (fresh) {
                chat.clear()
                chat.addAll(put)
                scroll.toEnd()
            } else {
                val same = minOf(cut, put.size)
                for (ix in 0 until same) {
                    if (chat[at + ix] != put[ix]) chat[at + ix] = put[ix]
                }
                if (cut > same) chat.removeRange(at + same, at + cut)
                if (put.size > same) chat.addAll(at + same, put.subList(same, put.size))
            }
            scroll.follow()
        }
    }
}

/** The place in the chat. It stays at the end while the end is what is read. */
class Follows {
    val list = LazyListState()

    /** The end is on screen, and what comes next is too. */
    var isAtEnd by mutableStateOf(true)

    /** A message that was asked for, until the chat holds it. */
    private var wanted: String? = null
    private var room: Any? = null

    private fun goToEnd() {
        val last = Screen.chat.lastIndex
        if (last >= 0) list.requestScrollToItem(last, FAR)
    }

    fun follow() {
        val run = wanted
        if (run != null) {
            val at = Screen.chat.indexOfFirst { it.run == run }
            if (at >= 0) {
                wanted = null
                isAtEnd = false
                list.requestScrollToItem(at)
            }
            return
        }
        if (isAtEnd) goToEnd()
    }

    /** The room changed, for example for the keyboard. The end moves with it at once. */
    fun fits(now: Any) {
        if (now == room) return
        room = now
        Snapshot.withoutReadObservation { if (isAtEnd) follow() }
    }

    /**
     * Something in the chat grew without a new part, for example a picture that came. This
     * asks only while the end is out of sight: every measurement that asks brings another.
     */
    fun isMeasured() = Snapshot.withoutReadObservation {
        if (isAtEnd && list.canScrollForward && !list.isScrollInProgress) goToEnd()
    }

    fun toEnd() {
        isAtEnd = true
        goToEnd()
    }

    fun toMessage(run: String) {
        wanted = run
        follow()
    }

    private companion object {
        /** Farther than any part is tall. The list stops at its end. */
        const val FAR = 10_000_000
    }
}
