// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.CornerSize
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.ParagraphStyle
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextIndent
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import kotlinx.coroutines.delay

private val dock = Place("dock")

/** Everything at the lower edge: what waits, what is asked, and the message box. */
@Composable
fun Dock(behind: Behind, typing: Boolean, modifier: Modifier = Modifier) {
    val ask = Screen.ask
    Column(
        modifier.widthIn(max = WIDEST).fillMaxWidth().padding(horizontal = 10.dp),
        Arrangement.spacedBy(8.dp),
    ) {
        if (ask != null) {
            key(ask.id) { AskView(ask) }
        } else {
            Above(behind)
        }
        Column {
            if (ask == null) OnBox(behind, typing)
            MessageBox(behind)
        }
        if (typing) Spacer(Modifier.padding(bottom = 2.dp)) else UnderBox()
    }
}

private fun moves() {
    // What is behind the glass changes with these.
    Screen.scroll.list.firstVisibleItemScrollOffset
    Screen.scroll.list.firstVisibleItemIndex
    Screen.scroll.list.layoutInfo
}

// Above the box

@Composable
private fun Above(behind: Behind) {
    val look = LocalLook.current
    val bars = Screen.above.filter { !it.onBox }
    val card = Screen.card
    if (bars.isEmpty() && card == null) return
    val shape = look.corner(18f)
    Column(
        Modifier
            .fillMaxWidth()
            .floats(behind, shape, look.overlay, ::moves)
            .heightIn(max = 320.dp)
            .verticalScroll(rememberScrollState()),
    ) {
        bars.forEachIndexed { ix, bar ->
            key(bar.id) {
                BarView(bar)
                if (ix < bars.lastIndex || card != null) Rule(Modifier.fillMaxWidth())
            }
        }
        card?.let { key(it.id) { CardView(it) } }
    }
}

/** What the next message is about: a question of the agent, and the goal. */
@Composable
private fun OnBox(behind: Behind, typing: Boolean) {
    val look = LocalLook.current
    val bars = Screen.above.filter { it.onBox }
    val asking = Screen.asking
    if (bars.isEmpty() && asking == null) return
    val round = look.corner(18f)
    Column(
        Modifier
            .padding(horizontal = 12.dp)
            .fillMaxWidth()
            .floats(
                behind,
                round.copy(bottomStart = CornerSize(0.dp), bottomEnd = CornerSize(0.dp)),
                look.overlay,
                ::moves,
            ),
    ) {
        asking?.let {
            key(it.id) { AskingView(it, typing) }
            if (bars.isNotEmpty()) Rule(Modifier.fillMaxWidth())
        }
        for (bar in bars) {
            key(bar.id) {
                Column(Modifier.heightIn(max = 300.dp).verticalScroll(rememberScrollState())) {
                    BarView(bar)
                }
            }
        }
    }
}

/** One question with its numbered answers, and a line for an answer of one's own. */
@Composable
private fun AskingView(asking: Asking, typing: Boolean) {
    val look = LocalLook.current
    fun does(what: String) = dock.press("${asking.id}:$what")
    Row(verticalAlignment = Alignment.Top) {
        Row(
            Modifier
                .weight(1f)
                .then(if (asking.folded) Modifier.press { does("fold") } else Modifier)
                .heightIn(min = TOUCH)
                .padding(start = 14.dp, top = 12.dp, bottom = 10.dp),
            Arrangement.spacedBy(10.dp),
        ) {
            Box(Modifier.padding(top = 2.dp)) { Icon("circle-question-mark", look.text2, 18.dp) }
            Column(Modifier.weight(1f)) {
                val title = look.type(15.5f, weight = 600, height = 1.35f)
                if (asking.folded) {
                    Say(asking.text.replace('\n', ' '), title, lines = 1)
                } else {
                    Column(Modifier.heightIn(max = 170.dp).verticalScroll(rememberScrollState())) {
                        Say(asking.text, title)
                    }
                    if (asking.several) Say(Screen.say("several"), look.small)
                }
            }
            if (asking.folded && asking.place.isNotEmpty()) {
                Say(asking.place, look.small, lines = 1)
            }
        }
        if (asking.words) {
            PushButton(Screen.say("skip"), Tone.Quiet) { does("skip") }
        } else {
            val (icon, says) =
                if (asking.folded) "chevron-up" to "answers-show" else "chevron-down" to "answers-fold"
            IconButton(icon, Screen.say(says), color = look.text3, size = 18.dp) { does("fold") }
        }
        IconButton("x", Screen.say("question-close"), color = look.text3, size = 18.dp) {
            does("close")
        }
    }
    if (asking.folded || asking.words) return
    // The chat stays in sight, and with the keyboard open the buttons do too.
    val height = LocalConfiguration.current.screenHeightDp
    val part = if (height < 500) 0.25f else if (typing) 0.24f else 0.4f
    Column(
        Modifier
            .heightIn(max = (height * part).dp)
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 6.dp)
            .then(if (asking.several) Modifier else Modifier.selectableGroup())
            .semantics { contentDescription = Screen.say("answers") },
    ) {
        asking.choices.forEachIndexed { ix, choice ->
            val role = if (asking.several) Role.Checkbox else Role.RadioButton
            Row(
                Modifier
                    .fillMaxWidth()
                    .clip(look.corner(12f))
                    .background(if (choice.on) look.chosen else Color.Transparent)
                    .toggleable(choice.on, role = role) { does("$ix") }
                    .heightIn(min = TOUCH)
                    .padding(horizontal = 8.dp, vertical = 9.dp),
                Arrangement.spacedBy(12.dp),
                Alignment.CenterVertically,
            ) {
                Number(ix + 1, choice.on)
                Column(Modifier.weight(1f)) {
                    val ink = if (choice.on) look.text else look.text2
                    Say(choice.text, look.type(15.5f, ink, height = 1.35f))
                    if (choice.recommended) Say(Screen.say("recommended"), look.small, lines = 1)
                }
            }
        }
        OwnAnswer(asking)
    }
    Row(
        Modifier.padding(start = 4.dp, end = 10.dp, bottom = 4.dp).heightIn(min = 56.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (asking.place.isNotEmpty()) {
            Turns("chevron-left", "question-before", !asking.first) { does("back") }
            Say(asking.place, look.type(14f, look.text2), lines = 1)
            Turns("chevron-right", "question-after", !asking.last) { does("next") }
        }
        Spacer(Modifier.weight(1f))
        PushButton(Screen.say("skip"), Tone.Quiet) { does("skip") }
        PushButton(
            Screen.say(if (asking.last) "send" else "go-on"),
            Tone.Main,
            enabled = asking.ready,
        ) { does("go") }
    }
}

@Composable
private fun Turns(icon: String, says: String, can: Boolean, does: () -> Unit) {
    val ink = LocalLook.current.text2.copy(alpha = if (can) 1f else 0.35f)
    IconButton(icon, Screen.say(says), color = ink, size = 18.dp, enabled = can, does = does)
}

/** The number of an answer, or the sign that it was chosen. */
@Composable
private fun Number(number: Int, on: Boolean) {
    val look = LocalLook.current
    Box(
        Modifier
            .size(26.dp)
            .clip(look.corner(8f))
            .background(if (on) look.silver else look.raised)
            .clearAndSetSemantics {},
        Alignment.Center,
    ) {
        if (on) Icon("check", look.canvas, 16.dp)
        else Say("$number", look.type(13.5f, look.text2), lines = 1)
    }
}

@Composable
private fun OwnAnswer(asking: Asking) {
    val look = LocalLook.current
    val focus = LocalFocusManager.current
    val name = if (asking.choices.isEmpty()) "your-answer" else "another-answer"
    var text by remember { mutableStateOf(asking.own) }
    Row(
        Modifier.fillMaxWidth().heightIn(min = TOUCH).padding(horizontal = 8.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        if (asking.choices.isNotEmpty() || asking.takesOwn) {
            Number(asking.choices.size + 1, asking.takesOwn)
        } else {
            Box(Modifier.size(26.dp), Alignment.Center) { Icon("pencil", look.text3, 18.dp) }
        }
        BasicTextField(
            text,
            {
                text = it
                dock.writes("${asking.id}:own", it)
            },
            Modifier
                .weight(1f)
                .padding(vertical = 12.dp)
                .semantics { contentDescription = Screen.say(name) },
            textStyle = look.type(15.5f, height = 1.35f),
            maxLines = 4,
            cursorBrush = SolidColor(look.silver),
            keyboardOptions = KeyboardOptions(
                capitalization = KeyboardCapitalization.Sentences,
                imeAction = ImeAction.Send,
            ),
            keyboardActions = KeyboardActions {
                focus.clearFocus()
                dock.press("${asking.id}:go")
            },
            decorationBox = { inner ->
                Box {
                    if (text.isEmpty()) {
                        Say(Screen.say(name), look.type(15.5f, look.text3), lines = 1)
                    }
                    inner()
                }
            },
        )
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun BarView(bar: Bar) {
    val look = LocalLook.current
    val opens = bar.open
    val does = when {
        opens != null -> Modifier.press(open = opens) { dock.press(bar.id) }
        bar.on != null -> Modifier.toggleable(bar.on, role = Role.Switch) { dock.turn(bar.id, it) }
        else -> Modifier
    }
    val icons = bar.acts.filter { it.icon.isNotEmpty() }
    val words = bar.acts.filter { it.icon.isEmpty() }
    // One short button stands beside the words, more of them under it.
    val beside = words.size <= 1
    Column {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Row(
                Modifier.weight(1f).then(does).heightIn(min = TOUCH).padding(start = 14.dp),
                Arrangement.spacedBy(11.dp),
                Alignment.CenterVertically,
            ) {
                if (bar.live) {
                    Turning(16.dp)
                } else if (bar.icon.isNotEmpty()) {
                    val color = if (bar.icon == "triangle-alert") look.danger else look.text3
                    Icon(bar.icon, color, 18.dp)
                }
                Column(Modifier.weight(1f).padding(vertical = 10.dp)) {
                    val lines = if (bar.whole) Int.MAX_VALUE else 1
                    Say(bar.text, look.type(15f, height = 1.4f), lines = lines)
                    if (bar.more.isNotEmpty()) Say(bar.more, look.small, lines = 3)
                }
                if (bar.end.isNotEmpty()) Say(bar.end, look.small, lines = 1)
                bar.on?.let { SwitchKnob(it) }
                opens?.let { Fold(it) }
                Spacer(Modifier)
            }
            if (beside) {
                for (press in words) PressButton(press) { dock.press(press.id) }
            }
            for (press in icons) PressButton(press) { dock.press(press.id) }
            if (bar.widget) {
                IconButton("ellipsis", Screen.say("more"), color = look.text3) {
                    dock.press("${bar.id}:menu")
                }
            } else if (beside && words.isNotEmpty() && icons.isEmpty()) {
                Spacer(Modifier.size(8.dp))
            }
        }
        if (bar.rows.isNotEmpty()) BarRows(bar)
        if (!beside) {
            FlowRow(
                Modifier.padding(start = 12.dp, end = 12.dp, bottom = 10.dp),
                Arrangement.spacedBy(8.dp),
            ) { for (press in words) PressButton(press) { dock.press(press.id) } }
        }
    }
}

/** A question that is no approval. It is built like one, in the colors of the look. */
@Composable
private fun CardView(card: Bar) {
    val look = LocalLook.current
    Column(Modifier.padding(14.dp), Arrangement.spacedBy(13.dp)) {
        CardHead(card.icon, look.text2, look.raised, card.text) {
            if (card.more.isNotEmpty()) Say(card.more, look.small)
        }
        if (card.rows.isNotEmpty()) {
            Column { for (line in card.rows) key(line.id) { ShowRow(line, dock, false) } }
        }
        val (yes, others) = card.acts.partition { it.tone == Tone.Main }
        if (yes.isEmpty()) {
            // Each one is an answer, and all of them count the same.
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                for (one in others) CardButton(one, Modifier.fillMaxWidth())
            }
        } else {
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                for (one in others) CardButton(one, Modifier.weight(0.7f))
                for (one in yes) CardButton(one, Modifier.weight(1.3f))
            }
        }
    }
}

@Composable
private fun CardButton(press: Press, modifier: Modifier) {
    PushButton(press.label, press.tone, about = press.about, modifier = modifier, wide = true) {
        dock.press(press.id)
    }
}

/** What a card asks, beside its sign. */
@Composable
private fun CardHead(
    icon: String,
    ink: Color,
    tile: Color,
    title: String,
    under: @Composable () -> Unit,
) {
    val look = LocalLook.current
    Row(
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            Modifier.size(40.dp).clip(look.corner(12f)).background(tile),
            Alignment.Center,
        ) { Icon(icon, ink, 20.dp) }
        Column(Modifier.weight(1f)) {
            Say(title, look.type(17f, weight = 600, height = 1.3f))
            under()
        }
    }
}

@Composable
private fun BarRows(bar: Bar) {
    val outer = LocalLook.current
    val trust = Screen.trust
    val look = if (bar.asks) remember(trust, outer) { trust.over(outer) } else outer
    CompositionLocalProvider(LocalLook provides look) {
        Column(
            (if (bar.asks) Modifier.background(look.canvas) else Modifier)
                .padding(horizontal = 14.dp)
                .padding(bottom = 8.dp),
        ) { for (line in bar.rows) key(line.id) { ShowRow(line, dock, false) } }
    }
}

// Approvals

/**
 * What the agent wants to do, whole. It stands in the chat's place for writing and never
 * takes the focus, so nothing that was being typed answers it.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun AskView(ask: Ask) {
    val outer = LocalLook.current
    val trust = Screen.trust
    val look = remember(trust, outer) { trust.over(outer) }
    // It counts for this once until something else is chosen, for each question anew.
    var at by remember(ask.id) { mutableIntStateOf(0) }
    fun answer(how: String) = Core.act("answer", "id" to ask.id, "how" to how)
    CompositionLocalProvider(LocalLook provides look) {
        val shape = look.corner(24f)
        Column(
            Modifier
                .fillMaxWidth()
                .clip(shape)
                .background(look.lit(look.canvas))
                .border(1.dp, look.strongLine, shape)
                .padding(14.dp)
                .semantics { liveRegion = LiveRegionMode.Polite },
            Arrangement.spacedBy(13.dp),
        ) {
            AskHead(ask)
            if (ask.files.isNotEmpty()) AskFiles(ask.files)
            else if (ask.what.isNotEmpty()) AskWhat(ask)
            if (ask.notes.isNotEmpty()) {
                Column(Modifier.padding(horizontal = 4.dp), Arrangement.spacedBy(3.dp)) {
                    for (note in ask.notes) Say(note, look.type(14f, look.text2))
                }
            }
            if (ask.sent) {
                Row(
                    Modifier.heightIn(min = TOUCH).padding(horizontal = 4.dp),
                    Arrangement.spacedBy(10.dp),
                    Alignment.CenterVertically,
                ) {
                    Turning(16.dp, look.silver)
                    Say(Screen.say("answered"), look.note)
                }
                return@Column
            }
            val chosen = ask.answers[at.coerceIn(0, ask.answers.lastIndex)]
            if (ask.answers.size > 1) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Segments(ask.answers.map { it.time }, at) { at = it }
                    Row(
                        Modifier.padding(horizontal = 4.dp),
                        Arrangement.spacedBy(8.dp),
                        Alignment.CenterVertically,
                    ) {
                        if (chosen.wide) Icon("triangle-alert", look.warn, 14.dp)
                        Say(chosen.covers, look.type(13.5f, look.text2))
                    }
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                PushButton(Screen.say("deny"), modifier = Modifier.weight(0.7f), wide = true) {
                    answer("deny")
                }
                PushButton(
                    chosen.label,
                    Tone.Main,
                    modifier = Modifier.weight(1.3f),
                    wide = true,
                ) { answer(chosen.how) }
            }
        }
    }
}

/** What is asked, and in which project it happens. */
@Composable
private fun AskHead(ask: Ask) {
    val look = LocalLook.current
    CardHead(ask.icon, look.warn, look.warn.copy(alpha = 0.13f), ask.title) {
        if (ask.project.isNotEmpty()) {
            Row(
                horizontalArrangement = Arrangement.spacedBy(5.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon("folder", look.text2, 13.dp)
                Say(ask.project, look.type(13.5f, look.text2, height = 1.35f), lines = 1)
            }
        }
    }
}

/** The command, the files or the address, all of it. */
@Composable
private fun AskWhat(ask: Ask) {
    val look = LocalLook.current
    val inner = look.corner(13f)
    Row(
        Modifier
            .fillMaxWidth()
            .clip(inner)
            .background(look.code)
            .border(1.dp, look.line.copy(alpha = look.line.alpha * 0.5f), inner)
            .heightIn(max = 220.dp)
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 14.dp, vertical = 13.dp),
        Arrangement.spacedBy(10.dp),
    ) {
        val command = ask.icon == "terminal"
        if (command) Say("$", look.mono.copy(color = look.warn), Modifier.clearAndSetSemantics {})
        val text = remember(ask.what, look) {
            buildAnnotatedString {
                append(ask.what)
                // The options of a command step back behind what it is and what it works on.
                if (command) {
                    for (option in OPTION.findAll(ask.what)) {
                        addStyle(SpanStyle(look.text2), option.range.first, option.range.last + 1)
                    }
                }
            }
        }
        BasicText(text, Modifier.weight(1f), look.mono)
    }
}

/** What would become of each file, line by line. Nothing is cut off at the side. */
@Composable
private fun AskFiles(files: List<Touched>) {
    val look = LocalLook.current
    val inner = look.corner(13f)
    Column(
        Modifier
            .fillMaxWidth()
            .clip(inner)
            .background(look.code)
            .border(1.dp, look.line.copy(alpha = look.line.alpha * 0.5f), inner)
            .heightIn(max = 300.dp)
            .verticalScroll(rememberScrollState())
            .padding(vertical = 11.dp),
        Arrangement.spacedBy(14.dp),
    ) {
        for (file in files) {
            Column(verticalArrangement = Arrangement.spacedBy(7.dp)) {
                Row(
                    Modifier.padding(horizontal = 14.dp),
                    Arrangement.spacedBy(8.dp),
                    Alignment.CenterVertically,
                ) {
                    Say(file.path, look.type(14f, weight = 600), Modifier.weight(1f))
                    file.word?.let { Say(it, look.type(13f, look.text2), lines = 1) }
                    Counts(file.added, file.removed)
                }
                if (file.lines.isNotEmpty()) ChangedLines(file.lines)
                file.note?.let {
                    Say(it, look.type(13f, look.text2), Modifier.padding(horizontal = 14.dp))
                }
            }
        }
    }
}

@Composable
private fun ChangedLines(lines: List<String>) {
    val look = LocalLook.current
    val style = look.mono.copy(fontSize = look.mono.fontSize * 0.92f)
    // Where each line starts and ends, with the color that goes from edge to edge.
    val marked = remember(lines) { mutableListOf<Triple<Int, Int, Color>>() }
    val text = remember(lines, look) {
        marked.clear()
        buildAnnotatedString {
            for (line in lines) {
                val from = length
                val (color, back) = when (line.first()) {
                    '+' -> look.added to look.addedBack
                    '-' -> look.removed to look.removedBack
                    '@' -> look.text2 to null
                    else -> look.text to null
                }
                val sign = if (line.first() == '-') "\u2212" else line.take(1)
                // What does not fit goes on under the text, not under the sign.
                withStyle(ParagraphStyle(textIndent = TextIndent(restLine = 1.2.em))) {
                    withStyle(SpanStyle(color)) {
                        append(if (sign == "@") line.drop(1) else "$sign ${line.drop(1)}")
                    }
                }
                if (back != null) marked += Triple(from, length, back)
            }
        }
    }
    var laid by remember { mutableStateOf<TextLayoutResult?>(null) }
    BasicText(
        text,
        Modifier
            .fillMaxWidth()
            .drawBehind {
                val all = laid ?: return@drawBehind
                for ((from, to, color) in marked) {
                    if (to > all.layoutInput.text.length) continue
                    val top = all.getLineTop(all.getLineForOffset(from))
                    val end = all.getLineBottom(all.getLineForOffset(maxOf(from, to - 1)))
                    drawRect(color, Offset(0f, top), Size(size.width, end - top))
                }
            }
            .padding(horizontal = 14.dp),
        style,
        onTextLayout = { laid = it },
    )
}

private val OPTION = Regex("(?<=\\s)--?[A-Za-z][\\w-]*")

// The box

@Composable
private fun MessageBox(behind: Behind) {
    val look = LocalLook.current
    val box = Screen.box
    val shape = look.corner(24f)
    Column(Modifier.fillMaxWidth().floats(behind, shape, look.surface, ::moves)) {
        box.slash?.let { SkillList(it) }
        if (box.files.isNotEmpty() || box.skill != null) Attached(box)
        if (box.dictates != null || box.writes) Dictating(box) else Writing()
        Row(
            Modifier.padding(horizontal = 4.dp).padding(bottom = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconButton("plus", Screen.say("add"), size = 21.dp) { Core.act("show", "what" to "add") }
            if (box.plans) {
                IconButton(
                    "list-checks",
                    Screen.say("plan-first"),
                    color = look.text,
                    back = look.chosen,
                    size = 18.dp,
                    seen = 36.dp,
                ) { Core.act("plan-first", "on" to false) }
            }
            Spacer(Modifier.weight(1f))
            ModelChip(box)
            if (box.listens) {
                IconButton("mic", Screen.say("dictate"), size = 20.dp) { Core.act("dictate") }
            }
            Main(box)
        }
    }
}

@Composable
private fun ModelChip(box: Composer) {
    val look = LocalLook.current
    Row(
        Modifier
            .clip(look.corner(14f))
            .press(does = { Core.act("show", "what" to "models") })
            .semantics { contentDescription = "${box.fullModel} ${box.level}" }
            .heightIn(min = TOUCH)
            .padding(horizontal = 9.dp),
        Arrangement.spacedBy(6.dp),
        Alignment.CenterVertically,
    ) {
        Mark(box.mark, "", look.text2, 16.dp)
        Say(box.model, look.type(14.5f, look.text2), Modifier.widthIn(max = 128.dp), 1)
        if (box.level.isNotEmpty()) Say(box.level, look.type(14.5f, look.text3), lines = 1)
    }
}

/** Talk, send or stop: one button in one place. */
@Composable
private fun Main(box: Composer) {
    // The answer is what is read next, so the keyboard makes room for it.
    val focus = LocalFocusManager.current
    fun send() {
        Core.act("send")
        focus.clearFocus()
    }
    val (icon, says) = when (box.main) {
        "stop" -> "square" to "stop"
        "talk" -> "audio-lines" to "talk"
        else -> "send" to "send"
    }
    val live = box.main == "stop"
    // What is written during a run is added to it, or sent after it when held.
    val adds = live && box.ready
    if (adds) {
        IconButton("clock", Screen.say("send-after"), size = 18.dp) { Core.act("send-after") }
        MainButton("send", Screen.say("add-to-run"), true, does = ::send)
        return
    }
    MainButton(icon, Screen.say(says), box.main != "send" || box.ready) {
        when (box.main) {
            "stop" -> Core.act("stop")
            "talk" -> Core.act("talk")
            else -> send()
        }
    }
}

@Composable
fun MainButton(
    icon: String,
    says: String,
    enabled: Boolean,
    modifier: Modifier = Modifier,
    does: () -> Unit,
) {
    val look = LocalLook.current
    val back = if (enabled) look.silver else look.raised
    val ink = if (enabled) look.canvas else look.text3
    IconButton(icon, says, modifier, ink, back, 20.dp, 42.dp, enabled, does)
}

@Composable
private fun Writing() {
    val look = LocalLook.current
    val turned = Screen.turned
    var field by remember { mutableStateOf(TextFieldValue(Screen.written)) }
    var seen by remember { mutableLongStateOf(turned) }
    if (seen != turned) {
        // The core changed the text: it was sent, or a draft came back.
        seen = turned
        field = TextFieldValue(Screen.written, TextRange(Screen.written.length))
    }
    BasicTextField(
        field,
        {
            val changed = it.text != field.text
            field = it
            if (changed) Core.act("write", "text" to it.text, "turned" to turned)
        },
        Modifier
            .fillMaxWidth()
            .padding(start = 18.dp, end = 18.dp, top = 15.dp, bottom = 5.dp)
            .semantics {
                contentDescription =
                    Screen.say(if (Screen.box.answers) "your-answer" else "message")
            },
        textStyle = look.body,
        maxLines = 8,
        cursorBrush = SolidColor(look.silver),
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
        decorationBox = { inner ->
            Box {
                if (field.text.isEmpty()) {
                    val hint = Screen.say(if (Screen.box.answers) "your-answer" else "message")
                    Say(hint, look.body.copy(color = look.text3), lines = 1)
                }
                inner()
            }
        },
    )
}

/** Something is being said. How long it takes is the one thing that moves. */
@Composable
private fun Dictating(box: Composer) {
    val look = LocalLook.current
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(box.dictates) {
        while (box.dictates != null) {
            now = System.currentTimeMillis()
            delay(250)
        }
    }
    Row(
        Modifier.fillMaxWidth().padding(start = 18.dp, end = 6.dp, top = 4.dp).heightIn(min = 48.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        if (box.writes) Turning(16.dp) else Spot(look.accent)
        Say(Screen.say(if (box.writes) "writing" else "dictating"), look.body, Modifier.weight(1f), 1)
        box.dictates?.let {
            val seconds = ((now - it) / 1000).coerceAtLeast(0)
            Say("%d:%02d".format(seconds / 60, seconds % 60), look.type(15f, look.text3))
        }
        IconButton("x", Screen.say("discard"), size = 18.dp) { Core.act("discard") }
    }
}

@Composable
private fun Attached(box: Composer) {
    val look = LocalLook.current
    Row(
        Modifier
            .fillMaxWidth()
            .horizontalScroll(rememberScrollState())
            .padding(start = 12.dp, end = 12.dp, top = 12.dp),
        Arrangement.spacedBy(8.dp),
        Alignment.CenterVertically,
    ) {
        val shape = look.corner(12f)
        val tile = Modifier.clip(shape).background(look.raised).border(1.dp, look.line, shape)
        box.skill?.let {
            Row(tile.padding(start = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon("book-open", look.text2, 16.dp)
                Say(it, look.type(14.5f), Modifier.padding(start = 8.dp), 1)
                IconButton("x", Screen.say("remove"), color = look.text3, size = 16.dp) {
                    Core.act("drop-skill")
                }
            }
        }
        for (file in box.files) {
            key(file.id) {
                val picture = rememberPicture(file.picture, file.picture.isNotEmpty(), 56.dp)
                Row(tile, verticalAlignment = Alignment.CenterVertically) {
                    if (picture != null) {
                        Image(picture, null, Modifier.size(56.dp), contentScale = ContentScale.Crop)
                    } else if (file.about.isEmpty()) {
                        Box(Modifier.size(56.dp), Alignment.Center) { Turning(16.dp) }
                    } else {
                        Box(Modifier.size(44.dp, 56.dp), Alignment.Center) {
                            Icon("file", look.text3, 20.dp)
                        }
                    }
                    Column(Modifier.widthIn(max = 150.dp).padding(start = 10.dp)) {
                        Say(file.name, look.type(14.5f), lines = 1)
                        if (file.about.isNotEmpty()) Say(file.about, look.small, lines = 1)
                    }
                    IconButton("x", Screen.say("remove"), color = look.text3, size = 16.dp) {
                        Core.act("drop-file", "id" to file.id)
                    }
                }
            }
        }
    }
}

/** The skills that fit what stands after the slash. */
@Composable
private fun SkillList(skills: List<Chip>) {
    val look = LocalLook.current
    if (skills.isEmpty()) return
    LazyColumn(Modifier.heightIn(max = 230.dp).padding(vertical = 6.dp)) {
        items(skills, { it.id }) { skill ->
            Row(
                Modifier
                    .fillMaxWidth()
                    .press { dock.press(skill.id) }
                    .heightIn(min = TOUCH)
                    .padding(horizontal = 16.dp, vertical = 7.dp),
                Arrangement.spacedBy(12.dp),
                Alignment.CenterVertically,
            ) {
                Icon(skill.icon, look.text3, 18.dp)
                Column(Modifier.weight(1f)) {
                    Say(skill.text, look.type(15f), lines = 1)
                    if (skill.about.isNotEmpty()) Say(skill.about, look.small, lines = 1)
                }
            }
        }
    }
    Rule(Modifier.fillMaxWidth())
}

/** Something under the box that can be chosen. */
@Composable
private fun Under(icon: String, name: String, what: String, modifier: Modifier) {
    val look = LocalLook.current
    Row(
        modifier
            .clip(look.corner(12f))
            .press { Core.act("show", "what" to what) }
            .heightIn(min = TOUCH)
            .padding(horizontal = 8.dp),
        Arrangement.spacedBy(7.dp),
        Alignment.CenterVertically,
    ) {
        Icon(icon, look.text3, 16.dp)
        Say(name, look.type(14f, look.text2), Modifier.weight(1f, false), 1)
    }
}

/** The folder, what the agent may do on its own, and the numbers that were chosen. */
@Composable
private fun UnderBox() {
    val look = LocalLook.current
    val box = Screen.box
    val meter = Screen.head.meter
    Row(
        Modifier.fillMaxWidth().offset(y = (-6).dp).padding(horizontal = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // Without numbers the name of the folder has all the room there is.
        val room = if (box.numbers.isEmpty()) Modifier.weight(1f) else Modifier.widthIn(max = 150.dp)
        if (box.folder.isNotEmpty()) {
            Box(room) { Under("folder", box.folder, "folders", Modifier) }
        }
        if (box.numbers.isNotEmpty() || box.folder.isEmpty()) Row(
            Modifier.weight(1f).horizontalScroll(rememberScrollState(), reverseScrolling = true),
            Arrangement.End,
            Alignment.CenterVertically,
        ) {
            for (number in box.numbers) {
                Box(
                    Modifier
                        .clip(look.corner(12f))
                        .press { Core.act("show", "what" to number.id) }
                        .semantics { contentDescription = "${number.text} ${number.about}" }
                        .heightIn(min = TOUCH)
                        .padding(horizontal = 8.dp),
                    Alignment.Center,
                ) { Say(number.text, look.small, lines = 1) }
            }
        }
        box.mode?.let { Under("shield-check", it, "modes", Modifier.widthIn(max = 170.dp)) }
        if (meter != null) {
            Box(
                Modifier
                    .size(TOUCH)
                    .clip(CircleShape)
                    .press { Core.act("show", "what" to "context") }
                    .semantics { contentDescription = "${Screen.say("context")}: ${meter.words}" },
                Alignment.Center,
            ) { Ring(meter.part, 19.dp, if (meter.part > 850) look.warn else look.silver) }
        }
    }
}

/** What stands in the middle while no chat is open. */
@Composable
fun Home(modifier: Modifier = Modifier) {
    val look = LocalLook.current
    val head = Screen.head
    Column(
        modifier.widthIn(max = WIDEST).fillMaxWidth().padding(horizontal = 18.dp),
        Arrangement.spacedBy(14.dp),
        Alignment.CenterHorizontally,
    ) {
        Logo(56.dp, Modifier.alpha(0.9f))
        Say(
            head.asks,
            look.type(25f, weight = 600, height = 1.25f).copy(textAlign = TextAlign.Center),
        )
        for (card in Screen.home) key(card.id) { CardBox(card, dock) }
    }
}
