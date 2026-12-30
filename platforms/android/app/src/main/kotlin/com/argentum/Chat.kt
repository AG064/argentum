// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum

import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.layout
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** The widest a line of text gets, on a tablet. */
val WIDEST = 720.dp

/** The conversation, from its first message to what is written now. */
@Composable
fun ChatList(space: PaddingValues, modifier: Modifier = Modifier) {
    val follows = Screen.scroll
    LaunchedEffect(follows) {
        snapshotFlow { follows.list.isScrollInProgress to follows.list.canScrollForward }
            .collect { (moves, more) ->
                // Only a hand moves away from the end. New text never does.
                if (!more) follows.isAtEnd = true else if (moves) follows.isAtEnd = false
            }
    }
    Selecting {
        LazyColumn(
            modifier
                .fillMaxSize()
                // When the keyboard opens, the end stays above it.
                .layout { list, limits ->
                    follows.fits(limits.maxHeight to space.calculateBottomPadding())
                    val placed = list.measure(limits)
                    follows.isMeasured()
                    layout(placed.width, placed.height) { placed.place(0, 0) }
                },
            follows.list,
            space,
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            items(Screen.chat, { it.key }, { it.item::class }) { line ->
                Box(Modifier.widthIn(max = WIDEST).fillMaxWidth().padding(horizontal = 18.dp)) {
                    Inside(line.depth) { Part(line) }
                }
            }
        }
    }
}

@Composable
private fun Part(line: ChatLine) {
    val gap = when (line.item) {
        is Item.Own -> 18.dp
        is Item.Work -> 14.dp
        is Item.Says -> 7.dp
        is Item.Changed, is Item.Problem -> 10.dp
        else -> 0.dp
    }
    Box(Modifier.padding(top = gap, bottom = gap / 2).alpha(if (line.faded) 0.45f else 1f)) {
        when (val item = line.item) {
            Item.Older -> {
                LaunchedEffect(Unit) { Core.act("older") }
                Center { Turning() }
            }
            is Item.Mark -> SummedUp(line, item)
            is Item.Sums -> Told("minimize", item.line, live = true)
            is Item.NotRead -> NotRead(line, item)
            is Item.Goal -> Told("target", item.label)
            is Item.Own -> Own(line, item)
            is Item.Work -> Work(line, item)
            is Item.Thought -> Thought(line, item)
            is Item.Says -> ShowPiece(item.piece)
            is Item.LookedAt -> LookedAt(line, item)
            is Item.Ran -> Ran(line, item)
            is Item.Edited -> Edited(line, item)
            is Item.Helped -> StepLine(
                "users",
                item.title,
                item.now,
                item.ending,
                item.time,
                item.open,
            ) { fold(line) }
            is Item.Told -> Say(
                item.text,
                LocalLook.current.type(15f, LocalLook.current.text2),
                Modifier.padding(vertical = 6.dp),
            )
            is Item.UsedTool -> StepLine(item.icon, item.name, item.detail, item.ending)
            is Item.Changed -> Changed(line, item)
            is Item.Undo -> UndoLine(item)
            is Item.Problem -> ProblemLine(line, item)
            is Item.Foot -> Foot(line, item)
            is Item.From -> FromLine(item)
        }
    }
}

private fun fold(line: ChatLine) = Core.act("fold", "key" to line.key)

@Composable
private fun Center(content: @Composable () -> Unit) {
    Box(Modifier.fillMaxWidth().padding(16.dp), Alignment.Center) { content() }
}

/** A quiet line in the middle of the chat. */
@Composable
private fun Told(icon: String, text: String, live: Boolean = false) {
    val look = LocalLook.current
    Row(
        Modifier.padding(vertical = 10.dp),
        Arrangement.spacedBy(9.dp),
        Alignment.CenterVertically,
    ) {
        if (live) Turning(16.dp) else Icon(icon, look.text3, 16.dp)
        Say(text, look.note, Modifier.weight(1f, false))
    }
}

// What a person sent

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Own(line: ChatLine, own: Item.Own) {
    val look = LocalLook.current
    val shape = look.corner(18f)
    Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.End) {
        if (own.files.isNotEmpty()) {
            FlowRow(
                Modifier.padding(bottom = 6.dp),
                Arrangement.spacedBy(6.dp, Alignment.End),
                Arrangement.spacedBy(6.dp),
            ) { own.files.forEach { FileTile(it) } }
        }
        Column(
            Modifier
                .padding(start = if (look.bubbles) 40.dp else 0.dp)
                .then(if (look.bubbles) Modifier else Modifier.fillMaxWidth())
                .clip(shape)
                .background(look.lit(look.raised.copy(alpha = if (look.seesThrough) 0.7f else 1f)))
                .border(1.dp, look.line, shape)
                .padding(horizontal = 15.dp, vertical = 11.dp),
        ) {
            own.skill?.let {
                DisableSelection {
                    Row(
                        Modifier.padding(bottom = 4.dp),
                        Arrangement.spacedBy(6.dp),
                        Alignment.CenterVertically,
                    ) {
                        Icon("book-open", look.text3, 15.dp)
                        Say(it, look.small, lines = 1)
                    }
                }
            }
            if (own.parts.isNotEmpty()) Quoted(own.parts)
            else if (own.text.isNotEmpty()) Say(own.text, look.body)
        }
        if (own.copies || own.rewrites || own.more || own.before != null) {
            DisableSelection {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    own.before?.let { words ->
                        PushButton(words, Tone.Quiet) { Core.act("bring-back") }
                    }
                    if (own.copies) {
                        Small("copy", Screen.say("copy")) { Screen.activity?.copy(own.text) }
                    }
                    if (own.rewrites) {
                        Small("pencil", Screen.say("edit")) {
                            Core.act("rewrite", "run" to line.run)
                        }
                    }
                    if (own.more) {
                        Small("ellipsis", Screen.say("message-menu")) {
                            Core.act("more", "run" to line.run)
                        }
                    }
                }
            }
        }
    }
}

/** What somebody sent, with the parts of it that quote something. */
@Composable
private fun Quoted(parts: List<Pair<Boolean, String>>) {
    val look = LocalLook.current
    val line = look.strongLine
    parts.forEachIndexed { ix, (quote, text) ->
        if (!quote) {
            Say(text, look.body, Modifier.padding(top = if (ix > 0) 6.dp else 0.dp))
            return@forEachIndexed
        }
        // A later quote belongs to what is said under it.
        Say(
            text,
            look.body.copy(color = look.text2),
            Modifier
                .padding(top = if (ix > 0) 14.dp else 0.dp)
                .drawBehind { drawRect(line, size = size.copy(width = 2.dp.toPx())) }
                .padding(start = 12.dp),
        )
    }
}

@Composable
private fun Small(icon: String, says: String, live: Boolean = false, does: () -> Unit) {
    val look = LocalLook.current
    val color = if (live) look.accentInk else look.text3
    IconButton(icon, says, color = color, size = 18.dp, does = does)
}

/** A picture of the core, read once when it comes into sight. */
@Composable
fun rememberPicture(name: String, there: Boolean, most: Dp): ImageBitmap? {
    val picture by produceState<ImageBitmap?>(null, name, there) {
        if (there && value == null) {
            value = withContext(Dispatchers.IO) { Pictures.read(name, most) }
        }
    }
    return picture
}

@Composable
private fun FileTile(file: ChatFile) {
    val look = LocalLook.current
    val shape = look.corner(12f)
    val picture = rememberPicture(file.id, file.picture && file.seen, 220.dp)
    val opens = Modifier.clip(shape).press { Core.act("file", "id" to file.id) }
    if (file.picture && picture != null) {
        Image(
            picture,
            file.name,
            opens.border(1.dp, look.line, shape).heightIn(max = 220.dp).widthIn(max = 260.dp),
            contentScale = ContentScale.Fit,
        )
        return
    }
    Row(
        opens
            .background(look.panel)
            .border(1.dp, look.line, shape)
            .padding(horizontal = 12.dp, vertical = 9.dp),
        Arrangement.spacedBy(10.dp),
        Alignment.CenterVertically,
    ) {
        Icon(if (file.picture) "image" else "file", look.text3, 20.dp)
        Column(Modifier.widthIn(max = 200.dp)) {
            Say(file.name, look.type(14.5f), lines = 1)
            Say(file.about, look.small, lines = 1)
        }
    }
}

// What a run did

@Composable
private fun Work(line: ChatLine, work: Item.Work) {
    val look = LocalLook.current
    DisableSelection {
        val folds = if (work.folds) {
            Modifier.press(open = work.open) { fold(line) }
        } else {
            Modifier
        }
        Row(
            Modifier.offset(x = (-6).dp).clip(look.corner(10f)).then(folds)
                .heightIn(min = TOUCH).padding(horizontal = 6.dp),
            Arrangement.spacedBy(10.dp),
            Alignment.CenterVertically,
        ) {
            when (work.state) {
                "live" -> Turning(17.dp)
                "needs-you" -> Icon("message-circle", look.warn, 18.dp)
                "failed" -> Icon("triangle-alert", look.danger, 18.dp)
                else -> Icon("workflow", look.text3, 18.dp)
            }
            Say(work.title, look.type(15f, look.text2), Modifier.weight(1f, false), 1)
            Counts(work.added, work.removed)
            if (work.folds) Fold(work.open)
        }
    }
}

/** Says that something opens under it, and whether it is open. */
@Composable
fun Fold(open: Boolean) {
    Icon(if (open) "chevron-down" else "chevron-right", LocalLook.current.text3, 17.dp)
}

/** One step: what it was, what came of it and how long it took. */
@Composable
private fun StepLine(
    icon: String,
    name: String,
    detail: String,
    ending: Ending?,
    time: String = "",
    open: Boolean? = null,
    mono: Boolean = false,
    lines: Int = 1,
    press: (() -> Unit)? = null,
) {
    val look = LocalLook.current
    DisableSelection {
        Row(
            Modifier
                .fillMaxWidth()
                .clip(look.corner(8f))
                .then(
                    if (press == null) {
                        Modifier
                    } else {
                        Modifier.press(open = open, does = press)
                    },
                )
                .heightIn(min = if (press == null) 34.dp else TOUCH)
                .padding(vertical = if (lines > 1) 6.dp else 0.dp),
            Arrangement.spacedBy(10.dp),
            Alignment.CenterVertically,
        ) {
            Icon(icon, look.text3, 17.dp)
            val style = if (mono) look.mono.copy(color = look.text2) else look.type(15f, look.text2)
            Say(name, style, Modifier.weight(1f, false), lines)
            if (detail.isNotEmpty()) Say(detail, look.note, Modifier.weight(1f), 1)
            if (detail.isEmpty()) Spacer(Modifier.weight(0.001f))
            ending?.let {
                Say(it.word, look.type(14f, if (it.failed) look.danger else look.text3), lines = 1)
            }
            if (time.isNotEmpty()) Say(time, look.small, lines = 1)
            if (open != null) Fold(open)
        }
    }
}

@Composable
private fun Thought(line: ChatLine, thought: Item.Thought) {
    val look = LocalLook.current
    Column {
        StepLine("dot", thought.title, "", null, open = thought.open) { fold(line) }
        if (thought.open) {
            Say(
                thought.text,
                look.type(14.5f, look.text3, height = 1.5f),
                Modifier.padding(start = 27.dp, bottom = 10.dp),
            )
        }
    }
}

@Composable
private fun LookedAt(line: ChatLine, looked: Item.LookedAt) {
    val look = LocalLook.current
    Column {
        StepLine(looked.icon, looked.title, "", null, open = looked.open) { fold(line) }
        if (looked.open) {
            Column(Modifier.padding(start = 27.dp, bottom = 8.dp), Arrangement.spacedBy(7.dp)) {
                for (one in looked.all) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Icon(one.icon, look.text3, 16.dp)
                        Say(one.what, look.type(14f, if (one.failed) look.danger else look.text2))
                    }
                }
            }
        }
    }
}

@Composable
private fun Ran(line: ChatLine, ran: Item.Ran) {
    val look = LocalLook.current
    Column {
        StepLine(
            "terminal",
            ran.command.lineSequence().firstOrNull().orEmpty(),
            "",
            ran.ending,
            ran.time,
            ran.open,
            mono = true,
        ) { fold(line) }
        val output = ran.output.trimEnd()
        val shown = ran.open || output.isNotEmpty()
        if (shown) {
            val shape = look.corner(10f)
            Column(
                Modifier
                    .padding(bottom = 8.dp)
                    .fillMaxWidth()
                    .clip(shape)
                    .background(look.code)
                    .border(1.dp, look.line, shape)
                    .padding(12.dp),
                Arrangement.spacedBy(8.dp),
            ) {
                if (ran.open) Say(ran.command, look.mono)
                if (output.isNotEmpty()) {
                    // Everything can be read, without the chat becoming endless.
                    Box(Modifier.heightIn(max = 340.dp).verticalScroll(rememberScrollState())) {
                        Say(output, look.mono.copy(color = look.text2))
                    }
                } else if (ran.nothing) {
                    Say(Screen.say("no-output"), look.note)
                }
            }
        }
    }
}

@Composable
private fun Edited(line: ChatLine, edited: Item.Edited) {
    val look = LocalLook.current
    val folder = edited.path.substringBeforeLast('/', "")
    Column {
        DisableSelection {
            Row(
                Modifier
                    .fillMaxWidth()
                    .clip(look.corner(8f))
                    .press(open = edited.open) { fold(line) }
                    .heightIn(min = TOUCH),
                Arrangement.spacedBy(10.dp),
                Alignment.CenterVertically,
            ) {
                Icon("file-diff", look.text3, 17.dp)
                Say(edited.path.substringAfterLast('/'), look.type(15f, look.text2), lines = 1)
                Say(folder, look.small, Modifier.weight(1f), 1)
                edited.ending?.let {
                    val color = if (it.failed) look.danger else look.text3
                    Say(it.word, look.type(14f, color), lines = 1)
                }
                Counts(edited.added, edited.removed)
                Fold(edited.open)
            }
        }
        if (edited.open) {
            if (edited.lines == null) {
                Center { Turning() }
            } else {
                ShowPiece(edited.lines, Modifier.padding(bottom = 8.dp))
            }
        }
    }
}

/** The files a run changed, with the way to look at them and to put them back. */
@Composable
private fun Changed(line: ChatLine, changed: Item.Changed) {
    val look = LocalLook.current
    val shape = look.corner(14f)
    DisableSelection {
        Column(
            Modifier
                .fillMaxWidth()
                .clip(shape)
                .background(look.panel)
                .border(1.dp, look.line, shape),
        ) {
            WithActs(
                Modifier.padding(start = 14.dp, end = 6.dp).heightIn(min = 54.dp),
                {
                    Row(
                        Modifier.heightIn(min = 46.dp).padding(end = 8.dp),
                        Arrangement.spacedBy(10.dp),
                        Alignment.CenterVertically,
                    ) {
                        Icon("file-diff", look.text2, 18.dp)
                        Say(changed.title, look.type(15f, weight = 600), lines = 1)
                        Counts(changed.added, changed.removed)
                    }
                },
            ) {
                if (changed.known) {
                    PushButton(Screen.say("restore"), Tone.Quiet, enabled = changed.can) {
                        Core.act("put-back", "run" to line.run)
                    }
                    PushButton(Screen.say("review")) { Core.act("review", "run" to line.run) }
                }
            }
            for (file in changed.files) {
                Rule(Modifier.fillMaxWidth())
                Row(
                    Modifier.padding(horizontal = 14.dp, vertical = 11.dp),
                    Arrangement.spacedBy(9.dp),
                    Alignment.CenterVertically,
                ) {
                    Say(file.path.substringAfterLast('/'), look.type(14.5f), lines = 1)
                    Say(file.path.substringBeforeLast('/', ""), look.small, Modifier.weight(1f), 1)
                    Counts(file.added, file.removed)
                }
            }
        }
    }
}

@Composable
private fun UndoLine(undo: Item.Undo) {
    val look = LocalLook.current
    DisableSelection {
        Row(
            Modifier.fillMaxWidth().heightIn(min = TOUCH).padding(start = 2.dp),
            Arrangement.spacedBy(10.dp),
            Alignment.CenterVertically,
        ) {
            Icon(undo.icon, look.text3, 17.dp)
            Say(undo.what, look.type(15f, look.text2), Modifier.weight(1f), 2)
            if (undo.undone) {
                Say(Screen.say("undone"), look.note, lines = 1)
            } else {
                PushButton(Screen.say("undo"), Tone.Quiet, enabled = undo.can) {
                    Core.act("undo", "call" to undo.call)
                }
            }
        }
    }
}

@Composable
private fun ProblemLine(line: ChatLine, problem: Item.Problem) {
    val look = LocalLook.current
    val shape = look.corner(12f)
    Row(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(look.danger.copy(alpha = 0.09f))
            .border(1.dp, look.danger.copy(alpha = 0.25f), shape)
            .padding(start = 14.dp, end = 6.dp)
            .heightIn(min = 54.dp),
        Arrangement.spacedBy(10.dp),
        Alignment.CenterVertically,
    ) {
        Icon("triangle-alert", look.danger, 18.dp)
        Say(problem.text, look.type(15f), Modifier.weight(1f).padding(vertical = 10.dp))
        if (problem.act != null) {
            DisableSelection {
                PushButton(problem.label) {
                    Core.act("help", "run" to line.run, "act" to problem.act)
                }
            }
        }
    }
}

/** The buttons under an answer, and who wrote it. */
@Composable
private fun Foot(line: ChatLine, foot: Item.Foot) {
    val look = LocalLook.current
    DisableSelection {
        Row(Modifier.offset(x = (-15).dp), verticalAlignment = Alignment.CenterVertically) {
            if (foot.copies) {
                Small("copy", Screen.say("copy")) { Core.act("copy", "run" to line.run) }
            }
            if (foot.reads) {
                Small(
                    if (foot.reading) "square" else "volume",
                    Screen.say(if (foot.reading) "stop-reading" else "read"),
                    foot.reading,
                ) { Core.act("read", "run" to line.run) }
            }
            if (foot.again) {
                Small("refresh", Screen.say("again")) {
                    Core.act("help", "run" to line.run, "act" to "try-again")
                }
            }
            if (foot.goesOn) {
                Small("git-fork", Screen.say("continue")) { Core.act("go-on", "run" to line.run) }
            }
            Say(foot.model, look.small, Modifier.padding(start = 8.dp).weight(1f, false), 2)
        }
    }
}

@Composable
private fun NotRead(line: ChatLine, note: Item.NotRead) {
    DisableSelection {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Say(note.line, LocalLook.current.note, Modifier.weight(1f, false))
            if (note.include) {
                PushButton(Screen.say("include"), Tone.Quiet) {
                    Core.act("include", "run" to line.run)
                }
            }
        }
    }
}

@Composable
private fun FromLine(from: Item.From) {
    val look = LocalLook.current
    DisableSelection {
        Row(
            Modifier
                .clip(look.corner(10f))
                .press { Core.act("from") }
                .heightIn(min = TOUCH)
                .padding(end = 8.dp),
            Arrangement.spacedBy(9.dp),
            Alignment.CenterVertically,
        ) {
            Icon("git-fork", look.text3, 16.dp)
            Say(from.line, look.note, lines = 2)
        }
    }
}

/** Earlier messages were summed up here. What the model still knows can be read. */
@Composable
private fun SummedUp(line: ChatLine, mark: Item.Mark) {
    val look = LocalLook.current
    Column(Modifier.animateContentSize()) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f, mark.undoes)) {
                StepLine("fold-vertical", mark.line, "", null, open = mark.open, lines = 3) {
                    fold(line)
                }
            }
            if (mark.undoes) {
                PushButton(Screen.say("undo"), Tone.Quiet) {
                    Core.act("take-back", "id" to mark.id)
                }
            }
        }
        if (!mark.open) return@Column
        val shape = look.corner(12f)
        Column(
            Modifier
                .fillMaxWidth()
                .clip(shape)
                .background(look.panel)
                .border(1.dp, look.line, shape)
                .padding(14.dp),
            Arrangement.spacedBy(12.dp),
        ) {
            for ((title, lines) in mark.parts) {
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Say(title, look.type(13.5f, look.text2, 600))
                    for (one in lines) Say(one, look.type(14.5f, look.text2))
                }
            }
        }
    }
}

/** What is long-pressed can be marked, copied, quoted and asked about. */
@Composable
private fun Selecting(content: @Composable () -> Unit) {
    QuoteToolbar { SelectionContainer { content() } }
}
