// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum

import androidx.compose.runtime.Immutable
import org.json.JSONArray
import org.json.JSONObject

// What the core sends, as it comes. `crates/argentum-phone` says what each part is for.

internal fun JSONObject.word(name: String): String = if (isNull(name)) "" else getString(name)

internal fun JSONObject.wordOrNull(name: String): String? =
    if (isNull(name)) null else getString(name)

internal fun JSONObject.flag(name: String): Boolean = optBoolean(name)

internal fun JSONObject.flagOrNull(name: String): Boolean? =
    if (isNull(name)) null else getBoolean(name)

internal fun JSONObject.numberOrNull(name: String): Int? =
    if (isNull(name)) null else getInt(name)

internal fun <T> JSONArray?.all(read: (JSONObject) -> T): List<T> =
    if (this == null) emptyList() else List(length()) { read(getJSONObject(it)) }

internal fun JSONArray?.words(): List<String> =
    if (this == null) emptyList() else List(length()) { getString(it) }

/** A stretch of a text that looks different or leads somewhere. */
@Immutable
data class Stretch(val from: Int, val to: Int, val look: Int, val link: String?)

@Immutable
data class Words(val text: String, val parts: List<Stretch> = emptyList()) {
    companion object {
        const val BOLD = 1
        const val ITALIC = 2
        const val STRIKE = 4
        const val CODE = 8

        fun of(json: JSONObject): Words {
            val parts = json.optJSONArray("p")
            return Words(
                json.word("t"),
                if (parts == null) {
                    emptyList()
                } else {
                    List(parts.length()) {
                        val part = parts.getJSONArray(it)
                        val link = if (part.isNull(3)) null else part.getString(3)
                        Stretch(part.getInt(0), part.getInt(1), part.getInt(2), link)
                    }
                },
            )
        }
    }
}

/** A piece of an answer. */
@Immutable
sealed interface Piece {
    data class Text(val words: Words) : Piece

    data class Heading(val level: Int, val words: Words) : Piece

    data class Code(
        val title: String,
        val diff: Boolean,
        val numbers: Boolean,
        val words: Words,
    ) : Piece

    data class Item(
        val depth: Int,
        val marker: String,
        val done: Boolean?,
        val words: Words,
    ) : Piece

    data class Quote(val words: Words) : Piece

    data class Table(
        val align: List<Int>,
        val head: List<Words>,
        val rows: List<List<Words>>,
    ) : Piece

    data object Rule : Piece

    companion object {
        fun of(json: JSONObject): Piece {
            fun words() = Words.of(json.getJSONObject("words"))
            return when (val kind = json.word("is")) {
                "text" -> Text(words())
                "heading" -> Heading(json.getInt("level"), words())
                "code" -> Code(json.word("title"), json.flag("diff"), json.flag("numbers"), words())
                "item" -> Item(
                    json.getInt("depth"),
                    json.word("marker"),
                    json.flagOrNull("done"),
                    words(),
                )
                "quote" -> Quote(words())
                "table" -> {
                    val align = json.getJSONArray("align")
                    val rows = json.getJSONArray("rows")
                    Table(
                        List(align.length()) { align.getInt(it) },
                        json.getJSONArray("head").all(Words::of),
                        List(rows.length()) { rows.getJSONArray(it).all(Words::of) },
                    )
                }
                "rule" -> Rule
                else -> error(kind)
            }
        }
    }
}

enum class Tone {
    Plain,
    Main,
    Removes,
    Quiet,
    ;

    companion object {
        fun of(name: String) = when (name) {
            "main" -> Main
            "removes" -> Removes
            "quiet" -> Quiet
            else -> Plain
        }
    }
}

@Immutable
data class Press(
    val id: String,
    val label: String,
    val tone: Tone,
    val icon: String,
    val about: String,
) {
    companion object {
        fun of(json: JSONObject) = Press(
            json.word("id"),
            json.word("label"),
            Tone.of(json.word("tone")),
            json.word("icon"),
            json.word("about"),
        )
    }
}

@Immutable
data class Swatch(val name: String, val colors: List<String>, val fields: List<String>)

/** A number that says what it counts. */
@Immutable
data class Count(val label: String, val value: String, val note: String)

@Immutable
data class Column(val label: String, val about: String, val height: Int, val second: Int)

@Immutable
data class Share(val label: String, val shown: String, val part: Int, val color: String)

/** What a row of a page is. */
@Immutable
sealed interface Row {
    data class Switch(val on: Boolean) : Row

    data class Choice(val chosen: Int?, val options: List<String>) : Row

    data class Slider(
        val min: Int,
        val max: Int,
        val step: Int,
        val now: Int,
        val usual: Int?,
        val shown: String,
    ) : Row

    data class Stepper(val shown: String, val empty: Boolean, val text: String) : Row

    data class Field(
        val text: String,
        val example: String,
        val secret: Boolean,
        val number: Boolean,
        val lines: Int,
        val live: Boolean,
    ) : Row

    data class Open(
        val shown: String,
        val chosen: Boolean,
        val open: Boolean?,
        val acts: Boolean,
        val added: Int,
        val removed: Int,
    ) : Row

    data class Buttons(val all: List<Press>) : Row

    data class Fact(val value: String) : Row

    data class Figure(val value: String) : Row

    data class Step(val shown: String, val from: Int, val width: Int, val color: String) : Row

    data class Bar(val part: Int?, val shown: String, val all: List<Press>) : Row

    data class Says(val bad: Boolean, val exact: Boolean) : Row

    data class Themes(val chosen: Int?, val all: List<Swatch>, val opens: Boolean) : Row

    data class Color(val color: String, val choices: List<String>) : Row

    data class Counts(val all: List<Count>) : Row

    data class Chart(
        val columns: List<Column>,
        val top: String,
        val names: List<String>,
        val at: Int?,
        val line: Boolean,
    ) : Row

    data class Shares(val all: List<Share>) : Row

    data object Picture : Row

    data class Holds(val piece: Piece) : Row

    data object Waits : Row

    companion object {
        fun of(json: JSONObject): Row = when (val kind = json.word("kind")) {
            "switch" -> Switch(json.flag("on"))
            "choice" -> Choice(json.numberOrNull("chosen"), json.getJSONArray("options").words())
            "slider" -> Slider(
                json.getInt("min"),
                json.getInt("max"),
                json.getInt("step").coerceAtLeast(1),
                json.getInt("now"),
                json.numberOrNull("usual"),
                json.word("shown"),
            )
            "stepper" -> Stepper(json.word("shown"), json.flag("empty"), json.word("text"))
            "text" -> Field(
                json.word("text"),
                json.word("example"),
                json.flag("secret"),
                json.flag("number"),
                json.getInt("lines"),
                json.flag("live"),
            )
            "open" -> Open(
                json.word("shown"),
                json.flag("chosen"),
                json.flagOrNull("open"),
                json.flag("acts"),
                json.optInt("added"),
                json.optInt("removed"),
            )
            "buttons" -> Buttons(json.getJSONArray("all").all(Press::of))
            "fact" -> Fact(json.word("value"))
            "figure" -> Figure(json.word("value"))
            "step" -> Step(
                json.word("shown"),
                json.getInt("from"),
                json.getInt("width"),
                json.word("color"),
            )
            "bar" -> Bar(
                json.numberOrNull("part"),
                json.word("shown"),
                json.optJSONArray("all").all(Press::of),
            )
            "words" -> Says(json.flag("bad"), json.flag("exact"))
            "themes" -> Themes(
                json.numberOrNull("chosen"),
                json.getJSONArray("all").all {
                    Swatch(
                        it.word("name"),
                        it.getJSONArray("colors").words(),
                        it.optJSONArray("fields").words(),
                    )
                },
                json.flag("opens"),
            )
            "color" -> Color(json.word("color"), json.optJSONArray("choices").words())
            "counts" -> Counts(
                json.getJSONArray("all").all {
                    Count(it.word("label"), it.word("value"), it.word("note"))
                },
            )
            "chart" -> Chart(
                json.getJSONArray("columns").all {
                    Column(
                        it.word("label"),
                        it.word("about"),
                        it.getInt("height"),
                        it.optInt("second"),
                    )
                },
                json.word("top"),
                json.optJSONArray("names").words(),
                json.numberOrNull("at"),
                json.flag("line"),
            )
            "shares" -> Shares(
                json.getJSONArray("all").all {
                    Share(it.word("label"), it.word("shown"), it.getInt("part"), it.word("color"))
                },
            )
            "picture" -> Picture
            "piece" -> Holds(Piece.of(json.getJSONObject("piece")))
            "waits" -> Waits
            else -> error(kind)
        }
    }
}

/** What a model takes in. */
@Immutable
data class Inputs(val icons: List<String>, val words: String) {
    companion object {
        fun of(json: JSONObject) = Inputs(
            json.getJSONArray("icons").words(),
            json.word("words"),
        )
    }
}

@Immutable
data class Line(
    val id: String,
    val label: String,
    val note: String,
    val icon: String,
    val mark: String,
    val takes: Inputs?,
    val state: String,
    val tone: String,
    val depth: Int,
    val refused: String,
    val more: Press?,
    val row: Row,
) {
    companion object {
        fun of(json: JSONObject) = Line(
            json.word("id"),
            json.word("label"),
            json.word("note"),
            json.word("icon"),
            json.word("mark"),
            json.optJSONObject("takes")?.let(Inputs::of),
            json.word("state"),
            json.word("tone"),
            json.optInt("depth"),
            json.word("refused"),
            json.optJSONObject("more")?.let(Press::of),
            Row.of(json),
        )
    }
}

@Immutable
data class Section(
    val title: String,
    val only: String,
    val counts: String,
    val rows: List<Line>,
)

/** A widget. */
@Immutable
data class Card(
    val id: String,
    val title: String,
    val folded: Boolean,
    val asks: Boolean,
    val rows: List<Line>,
) {
    companion object {
        fun of(json: JSONObject) = Card(
            json.word("id"),
            json.word("title"),
            json.flag("folded"),
            json.flag("asks"),
            json.getJSONArray("rows").all(Line::of),
        )
    }
}

@Immutable
data class Write(val turned: Int, val hint: String, val works: Boolean, val ready: Boolean)

@Immutable
data class Page(
    val name: String,
    val title: String,
    val about: String,
    val icon: String,
    val takes: Inputs?,
    val trust: Boolean,
    val find: String?,
    val finds: String,
    val trouble: String,
    val sections: List<Section>,
    val cards: List<Card>,
    val write: Write?,
    val foot: List<Press>,
    val step: Pair<Int, Int>?,
) {
    companion object {
        fun of(json: JSONObject) = Page(
            json.word("name"),
            json.word("title"),
            json.word("about"),
            json.word("icon"),
            json.optJSONObject("takes")?.let(Inputs::of),
            json.flag("trust"),
            json.wordOrNull("find"),
            json.word("finds"),
            json.word("trouble"),
            json.getJSONArray("sections").all {
                Section(
                    it.word("title"),
                    it.word("only"),
                    it.word("counts"),
                    it.getJSONArray("rows").all(Line::of),
                )
            },
            json.optJSONArray("cards").all(Card::of),
            json.optJSONObject("write")?.let {
                Write(it.getInt("turned"), it.word("hint"), it.flag("works"), it.flag("ready"))
            },
            json.optJSONArray("foot").all(Press::of),
            json.optJSONArray("step")?.let { it.getInt(0) to it.getInt(1) },
        )
    }
}

@Immutable
data class Meter(val part: Int, val words: String)

@Immutable
data class Head(
    val title: String,
    val project: String,
    val home: Boolean,
    val asks: String,
    val loading: Boolean,
    val live: Boolean,
    val meter: Meter?,
    /** The project is not open: it is being opened, or this is why not. */
    val closed: String?,
    val menu: Boolean,
    val waits: Boolean,
) {
    companion object {
        val EMPTY = Head("", "", false, "", true, false, null, "", false, false)

        fun of(json: JSONObject) = Head(
            json.word("title"),
            json.word("project"),
            json.flag("home"),
            json.word("asks"),
            json.flag("loading"),
            json.flag("live"),
            json.optJSONObject("meter")?.let { Meter(it.getInt("part"), it.word("words")) },
            json.wordOrNull("closed"),
            json.flag("menu"),
            json.flag("waits"),
        )
    }
}

@Immutable
sealed interface SideLine {
    data class Heading(val text: String) : SideLine

    data class Folder(
        val path: String,
        val name: String,
        val here: Boolean,
        val folded: Boolean,
        val new: String,
    ) : SideLine

    /** Shows the other chats of a folder, or only the newest again. */
    data class Rest(val path: String, val name: String) : SideLine

    data class Chat(
        val id: String,
        val name: String,
        val under: String,
        val ago: String,
        val state: String,
        val open: Boolean,
        val pinned: Boolean,
    ) : SideLine
}

@Immutable
data class Used(
    val lines: List<String>,
    val about: String,
    val part: Int?,
    val full: Boolean,
)

@Immutable
data class Side(
    val lines: List<SideLine>,
    val archived: String?,
    val unfolded: Boolean,
    val away: List<SideLine.Chat>,
    val used: Used?,
) {
    companion object {
        val EMPTY = Side(emptyList(), null, false, emptyList(), null)

        fun of(json: JSONObject) = Side(
            json.getJSONArray("lines").all {
                when {
                    it.has("heading") -> SideLine.Heading(it.word("heading"))
                    it.has("folder") -> SideLine.Folder(
                        it.word("folder"),
                        it.word("name"),
                        it.flag("here"),
                        it.flag("folded"),
                        it.word("new"),
                    )
                    it.has("rest") -> SideLine.Rest(it.word("rest"), it.word("name"))
                    else -> chat(it)
                }
            },
            json.wordOrNull("archived"),
            json.flag("unfolded"),
            json.optJSONArray("away").all(::chat),
            json.optJSONObject("used")?.let {
                Used(it.optJSONArray("lines").words(), it.word("about"), it.numberOrNull("part"), it.flag("full"))
            },
        )

        private fun chat(json: JSONObject) = SideLine.Chat(
            json.word("id"),
            json.word("name"),
            json.word("under"),
            json.word("ago"),
            json.word("state"),
            json.flag("open"),
            json.flag("pinned"),
        )
    }
}

/** A row above the message box. */
@Immutable
data class Bar(
    val id: String,
    val icon: String,
    val live: Boolean,
    val text: String,
    val whole: Boolean,
    val more: String,
    val end: String,
    val open: Boolean?,
    val on: Boolean?,
    val rows: List<Line>,
    val acts: List<Press>,
    val widget: Boolean,
    val asks: Boolean,
    val onBox: Boolean,
) {
    companion object {
        fun of(json: JSONObject) = Bar(
            json.word("id"),
            json.word("icon"),
            json.flag("live"),
            json.word("text"),
            json.flag("whole"),
            json.word("more"),
            json.word("end"),
            json.flagOrNull("open"),
            json.flagOrNull("on"),
            json.optJSONArray("rows").all(Line::of),
            json.optJSONArray("acts").all(Press::of),
            json.flag("widget"),
            json.flag("asks"),
            json.flag("on_box"),
        )
    }
}

/** What the agent asks, one question after the other. */
@Immutable
data class Asking(
    val id: String,
    val text: String,
    val several: Boolean,
    val place: String,
    val first: Boolean,
    val last: Boolean,
    val folded: Boolean,
    val words: Boolean,
    val choices: List<Choice>,
    val own: String,
    val takesOwn: Boolean,
    val ready: Boolean,
) {
    @Immutable
    data class Choice(val text: String, val on: Boolean, val recommended: Boolean)

    companion object {
        fun of(json: JSONObject) = Asking(
            json.word("id"),
            json.word("text"),
            json.flag("several"),
            json.word("place"),
            json.flag("first"),
            json.flag("last"),
            json.flag("folded"),
            json.flag("words"),
            json.optJSONArray("choices").all {
                Choice(it.word("text"), it.flag("on"), it.flag("recommended"))
            },
            json.word("own"),
            json.flag("takes_own"),
            json.flag("ready"),
        )
    }
}

@Immutable
data class Tile(val id: Long, val name: String, val about: String, val picture: String)

@Immutable
data class Chip(val id: String, val text: String, val about: String, val icon: String) {
    companion object {
        fun of(json: JSONObject) =
            Chip(json.word("id"), json.word("text"), json.word("about"), json.word("icon"))
    }
}

/** The message box. */
@Immutable
data class Composer(
    val files: List<Tile>,
    val skill: String?,
    val model: String,
    val fullModel: String,
    val mark: String,
    val level: String,
    val mode: String?,
    val folder: String,
    val plans: Boolean,
    val numbers: List<Chip>,
    val main: String,
    val ready: Boolean,
    val listens: Boolean,
    val dictates: Long?,
    val writes: Boolean,
    val talks: Boolean,
    val slash: List<Chip>?,
    val answers: Boolean,
) {
    companion object {
        val EMPTY = Composer(
            emptyList(), null, "", "", "", "", null, "", false, emptyList(), "send",
            false, false, null, false, false, null, false,
        )

        fun of(json: JSONObject): Composer {
            val model = json.getJSONObject("model")
            return Composer(
                json.getJSONArray("files").all {
                    Tile(it.getLong("id"), it.word("name"), it.word("about"), it.word("picture"))
                },
                json.wordOrNull("skill"),
                model.word("name"),
                model.word("full"),
                model.word("mark"),
                model.word("level"),
                json.wordOrNull("mode"),
                json.word("folder"),
                json.flag("plans"),
                json.getJSONArray("numbers").all(Chip::of),
                json.word("main"),
                json.flag("ready"),
                json.flag("listens"),
                if (json.isNull("dictates")) null else json.getLong("dictates"),
                json.flag("writes"),
                json.flag("talks"),
                if (json.isNull("slash")) null else json.getJSONArray("slash").all(Chip::of),
                json.flag("answers"),
            )
        }
    }
}

/** One of the answers that allow something. */
@Immutable
data class Answer(
    val how: String,
    val time: String,
    val label: String,
    val covers: String,
    val wide: Boolean,
) {
    companion object {
        fun of(json: JSONObject) = Answer(
            json.word("how"),
            json.word("time"),
            json.word("label"),
            json.word("covers"),
            json.flag("wide"),
        )
    }
}

/** An approval. */
@Immutable
data class Ask(
    val id: String,
    val icon: String,
    val title: String,
    val what: String,
    val files: List<Touched>,
    val notes: List<String>,
    val sent: Boolean,
    val project: String,
    val answers: List<Answer>,
) {
    companion object {
        fun of(json: JSONObject) = Ask(
            json.word("id"),
            json.word("icon"),
            json.word("title"),
            json.word("what"),
            json.optJSONArray("files").all(Touched::of),
            json.getJSONArray("notes").words(),
            json.flag("sent"),
            json.word("project"),
            json.getJSONArray("answers").all(Answer::of),
        )
    }
}

/** A file that would change. Each of its lines stands behind its sign. */
@Immutable
data class Touched(
    val path: String,
    val word: String?,
    val added: Int,
    val removed: Int,
    val lines: List<String>,
    val note: String?,
) {
    companion object {
        fun of(json: JSONObject) = Touched(
            json.word("path"),
            json.wordOrNull("word"),
            json.getInt("added"),
            json.getInt("removed"),
            json.getJSONArray("lines").words(),
            json.wordOrNull("note"),
        )
    }
}

/** A question with a yes and a no. */
@Immutable
data class Asked(
    val id: Long,
    val title: String,
    val text: String,
    val facts: List<Pair<String, String>>,
    val yes: String,
    val no: String,
) {
    companion object {
        fun of(json: JSONObject): Asked {
            val facts = json.getJSONArray("facts")
            return Asked(
                json.getLong("id"),
                json.word("title"),
                json.word("text"),
                List(facts.length()) {
                    val fact = facts.getJSONArray(it)
                    fact.getString(0) to fact.getString(1)
                },
                json.word("yes"),
                json.word("no"),
            )
        }
    }
}

@Immutable
data class Toast(val id: Long, val text: String, val act: String?)

@Immutable
data class Ending(val word: String, val failed: Boolean)

@Immutable
data class ChatFile(
    val id: String,
    val name: String,
    val about: String,
    val picture: Boolean,
    val seen: Boolean,
)

@Immutable
data class ChangedFile(val path: String, val added: Int, val removed: Int)

@Immutable
data class Looked(val icon: String, val what: String, val failed: Boolean)

/** A part of the chat. */
@Immutable
sealed interface Item {
    data object Older : Item

    data class Mark(
        val id: String,
        val line: String,
        val open: Boolean,
        val undoes: Boolean,
        val parts: List<Pair<String, List<String>>>,
    ) : Item

    data class Sums(val line: String) : Item

    data class NotRead(val line: String, val include: Boolean) : Item

    data class Goal(val label: String) : Item

    data class Own(
        val text: String,
        val parts: List<Pair<Boolean, String>>,
        val files: List<ChatFile>,
        val skill: String?,
        val copies: Boolean,
        val rewrites: Boolean,
        val more: Boolean,
        val before: String?,
    ) : Item

    data class Work(
        val title: String,
        val state: String,
        val open: Boolean,
        val folds: Boolean,
        val added: Int,
        val removed: Int,
    ) : Item

    data class Thought(val title: String, val open: Boolean, val text: String) : Item

    data class Says(val piece: Piece) : Item

    data class LookedAt(
        val icon: String,
        val title: String,
        val open: Boolean,
        val all: List<Looked>,
    ) : Item

    data class Ran(
        val command: String,
        val output: String,
        val ending: Ending?,
        val time: String,
        val open: Boolean,
        val nothing: Boolean,
    ) : Item

    data class Edited(
        val path: String,
        val added: Int,
        val removed: Int,
        val ending: Ending?,
        val open: Boolean,
        val lines: Piece?,
    ) : Item

    data class Helped(
        val title: String,
        val ending: Ending?,
        val time: String,
        val now: String,
        val open: Boolean,
    ) : Item

    data class Told(val text: String) : Item

    data class UsedTool(
        val icon: String,
        val name: String,
        val detail: String,
        val ending: Ending?,
    ) : Item

    data class Changed(
        val title: String,
        val added: Int,
        val removed: Int,
        val files: List<ChangedFile>,
        val known: Boolean,
        val can: Boolean,
    ) : Item

    data class Undo(
        val call: String,
        val icon: String,
        val what: String,
        val undone: Boolean,
        val can: Boolean,
    ) : Item

    data class Problem(val text: String, val act: String?, val label: String) : Item

    data class Foot(
        val copies: Boolean,
        val reads: Boolean,
        val reading: Boolean,
        val again: Boolean,
        val goesOn: Boolean,
        val model: String,
    ) : Item

    data class From(val line: String) : Item

    companion object {
        private fun ending(json: JSONObject) = json.optJSONObject("ending")?.let {
            Ending(it.word("word"), it.flag("failed"))
        }

        fun of(json: JSONObject): Item = when (val kind = json.word("kind")) {
            "older" -> Older
            "mark" -> {
                val parts = json.getJSONArray("parts")
                Mark(
                    json.word("id"),
                    json.word("line"),
                    json.flag("open"),
                    json.flag("undoes"),
                    List(parts.length()) {
                        val part = parts.getJSONArray(it)
                        part.getString(0) to part.getJSONArray(1).words()
                    },
                )
            }
            "sums" -> Sums(json.word("line"))
            "not-read" -> NotRead(json.word("line"), json.flag("include"))
            "goal" -> Goal(json.word("label"))
            "own" -> Own(
                json.word("text"),
                json.optJSONArray("parts").all { it.flag("quote") to it.word("text") },
                json.getJSONArray("files").all {
                    ChatFile(
                        it.word("id"),
                        it.word("name"),
                        it.word("about"),
                        it.flag("picture"),
                        it.flag("seen"),
                    )
                },
                json.wordOrNull("skill"),
                json.flag("copies"),
                json.flag("rewrites"),
                json.flag("more"),
                json.wordOrNull("before"),
            )
            "work" -> Work(
                json.word("title"),
                json.word("state"),
                json.flag("open"),
                json.flag("folds"),
                json.getInt("added"),
                json.getInt("removed"),
            )
            "thought" -> Thought(json.word("title"), json.flag("open"), json.word("text"))
            "piece" -> Says(Piece.of(json.getJSONObject("piece")))
            "looked" -> LookedAt(
                json.word("icon"),
                json.word("title"),
                json.flag("open"),
                json.getJSONArray("all").all {
                    Looked(it.word("icon"), it.word("what"), it.flag("failed"))
                },
            )
            "ran" -> Ran(
                json.word("command"),
                json.word("output"),
                ending(json),
                json.word("time"),
                json.flag("open"),
                json.flag("nothing"),
            )
            "edited" -> Edited(
                json.word("path"),
                json.getInt("added"),
                json.getInt("removed"),
                ending(json),
                json.flag("open"),
                json.optJSONObject("lines")?.let(Piece::of),
            )
            "helped" -> Helped(
                json.word("title"),
                ending(json),
                json.word("time"),
                json.word("now"),
                json.flag("open"),
            )
            "told" -> Told(json.word("text"))
            "used" -> UsedTool(
                json.word("icon"),
                json.word("name"),
                json.word("detail"),
                ending(json),
            )
            "changed" -> {
                val files = json.getJSONArray("files")
                Changed(
                    json.word("title"),
                    json.getInt("added"),
                    json.getInt("removed"),
                    List(files.length()) {
                        val file = files.getJSONArray(it)
                        ChangedFile(file.getString(0), file.getInt(1), file.getInt(2))
                    },
                    json.flag("known"),
                    json.flag("can"),
                )
            }
            "undo" -> Undo(
                json.word("call"),
                json.word("icon"),
                json.word("what"),
                json.flag("undone"),
                json.flag("can"),
            )
            "problem" -> {
                val button = json.optJSONObject("button")
                Problem(
                    json.word("text"),
                    button?.word("act"),
                    button?.word("label").orEmpty(),
                )
            }
            "foot" -> Foot(
                json.flag("copies"),
                json.flag("reads"),
                json.flag("reading"),
                json.flag("again"),
                json.flag("goes_on"),
                json.word("model"),
            )
            "from" -> From(json.word("line"))
            else -> error(kind)
        }
    }
}

@Immutable
data class ChatLine(
    val key: String,
    val run: String?,
    val depth: Int,
    val faded: Boolean,
    val item: Item,
) {
    companion object {
        fun of(json: JSONObject) = ChatLine(
            json.word("key"),
            json.wordOrNull("run"),
            json.optInt("depth"),
            json.flag("faded"),
            Item.of(json),
        )
    }
}

/** What goes on while the app may be out of sight. */
@Immutable
data class Works(
    val title: String,
    val text: String,
    /** Something still goes on. Otherwise it is how the last work ended. */
    val live: Boolean,
    /** It goes on only with an answer. */
    val asks: Boolean,
)
