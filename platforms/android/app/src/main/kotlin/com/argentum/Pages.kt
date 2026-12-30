// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay

/** The look with the colors of approvals in place of those of the theme. */
fun Trust.over(look: Look) = Look(
    mapOf(
        "canvas" to surface,
        "sidebar" to surface,
        "surface" to other,
        "raised" to other,
        "overlay" to surface,
        "code-bg" to code,
        "pressed" to text.copy(alpha = 0.12f),
        "hover" to text.copy(alpha = 0.06f),
        "border" to line,
        "border-strong" to line,
        "text" to text,
        "text-2" to text2,
        "text-3" to text2,
        "silver" to yes,
        "accent" to yes,
        "accent-text" to yesText,
        "accent-ink" to mark,
        "ok" to mark,
        "warn" to mark,
        "danger" to mark,
        "diff-add-text" to added,
        "diff-add-bg" to addedBack,
        "diff-del-text" to removed,
        "diff-del-bg" to removedBack,
    ),
    light = false,
    fields = emptyList(),
    material = Look.Material.Solid,
    apart = false,
    font = look.font,
    corners = look.corners,
    density = 1f,
    bubbles = true,
    calm = look.calm,
)

/** A page over the chat: its name, what is on it and what can be done with it. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun PageView(page: Page, edges: PaddingValues, back: Boolean) {
    val place = remember { Place("page") }
    val list = key(page.name) { rememberLazyListState() }
    val edge = edges.calculateBottomPadding()
    // The list runs on behind the navigation bar, but never behind the keyboard.
    val stops = WindowInsets.isImeVisible || page.write != null || page.foot.isNotEmpty()
    Column(
        Modifier
            .fillMaxWidth()
            .padding(top = edges.calculateTopPadding(), bottom = if (stops) edge else 0.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        PageHead(page, back)
        Column(Modifier.weight(1f).widthIn(max = WIDEST).fillMaxWidth()) {
            Tabs(page, place)
            page.find?.let { Finds(page, it, place) }
            Body(page, place, list, if (stops) 0.dp else edge, Modifier.weight(1f))
        }
        PageFoot(page, place, Modifier.widthIn(max = WIDEST))
    }
}

@Composable
private fun PageHead(page: Page, back: Boolean) {
    val look = LocalLook.current
    Row(
        Modifier.fillMaxWidth().height(56.dp).padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (back) {
            IconButton("chevron-left", Screen.say("back"), color = look.text, size = 22.dp) {
                Core.back()
            }
        } else {
            Spacer(Modifier.padding(start = 14.dp))
        }
        page.step?.let { (at, of) ->
            Steps(at, of, Modifier.weight(1f).padding(end = if (back) 48.dp else 14.dp))
            return@Row
        }
        Say(
            page.title,
            look.type(18f, weight = 600, height = 1.3f),
            Modifier.weight(1f).padding(end = 16.dp).semantics { heading() },
            1,
        )
    }
}

/** How far the first start is. */
@Composable
private fun Steps(at: Int, of: Int, modifier: Modifier) {
    val look = LocalLook.current
    Row(
        modifier.semantics { contentDescription = "$at / $of" },
        Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally),
    ) {
        repeat(of) {
            Box(
                Modifier
                    .height(4.dp)
                    .widthIn(min = 26.dp)
                    .clip(look.corner(2f))
                    .background(if (it < at) look.silver else look.text3.copy(alpha = 0.25f)),
            )
        }
    }
}

/** The tabs stay where they are, whatever the page under them holds. */
@Composable
private fun Tabs(page: Page, place: Place) {
    val tabs = page.tabs() ?: return
    Box(Modifier.padding(horizontal = 16.dp).padding(bottom = 6.dp)) { ShowRow(tabs, place, false) }
}

@Composable
private fun Finds(page: Page, find: String, place: Place) {
    key(page.name) {
        // Whoever opens the search wants to write. Other pages are read first.
        val first = remember { FocusRequester() }
        LaunchedEffect(Unit) {
            if (page.name != "search" || find.isNotEmpty()) return@LaunchedEffect
            // The page comes in first, and the keyboard after it.
            delay(260)
            first.requestFocus()
        }
        WritingField(
            "find",
            find,
            page.finds,
            page.finds,
            Modifier
                .padding(horizontal = 16.dp)
                .padding(bottom = 10.dp)
                .focusRequester(first),
            back = LocalLook.current.surface,
            icon = "search",
            action = ImeAction.Search,
            types = place::find,
        ) { }
    }
}

@Composable
private fun Body(page: Page, place: Place, list: LazyListState, below: Dp, modifier: Modifier) {
    val look = LocalLook.current
    val tabs = page.tabs()
    LazyColumn(
        modifier.fillMaxWidth().fadesIn(list, page.foot.isNotEmpty()),
        list,
        PaddingValues(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 28.dp + below),
    ) {
        page.step?.let { (at) ->
            item("title") {
                // The first step is also the first sight of the app.
                val first = at == 1
                Column(Modifier.padding(top = if (first) 72.dp else 22.dp, bottom = 18.dp)) {
                    Logo(if (first) 88.dp else 46.dp, Modifier.offset(x = (-4).dp))
                    Say(
                        page.title,
                        look.type(if (first) 30f else 26f, weight = 600, height = 1.25f),
                        Modifier
                            .padding(top = if (first) 26.dp else 16.dp)
                            .semantics { heading() },
                    )
                }
            }
        }
        if (page.about.isNotEmpty() || (page.icon.isNotEmpty() && page.step == null)) {
            item("about") { About(page) }
        }
        if (page.trouble.isNotEmpty()) item("trouble") { Trouble(page.trouble) }
        for ((ix, section) in page.sections.withIndex()) {
            val rows = if (ix == 0 && tabs != null) section.rows.drop(1) else section.rows
            if (rows.isNotEmpty()) group(ix, section.copy(rows = rows), place)
        }
        for (card in page.cards) {
            item("card:${card.id}") {
                CardBox(card, place, Modifier.padding(top = 12.dp))
            }
        }
    }
}

@Composable
private fun About(page: Page) {
    val look = LocalLook.current
    Row(
        Modifier.padding(top = 4.dp, bottom = 8.dp),
        Arrangement.spacedBy(14.dp),
        Alignment.CenterVertically,
    ) {
        if (page.icon.isNotEmpty() && page.step == null) {
            Box(
                Modifier
                    .clip(look.corner(14f))
                    .background(look.panel)
                    .border(1.dp, look.line, look.corner(14f))
                    .padding(12.dp),
            ) { Icon(page.icon, look.text, 26.dp) }
        }
        Column(Modifier.weight(1f), Arrangement.spacedBy(6.dp)) {
            Say(page.about, look.type(15.5f, look.text2, height = 1.45f))
            page.takes?.let {
                Row(
                    Modifier.clearAndSetSemantics { contentDescription = it.words },
                    Arrangement.spacedBy(8.dp),
                    Alignment.CenterVertically,
                ) {
                    Takes(it)
                    Say(it.words, look.small)
                }
            }
        }
    }
}

@Composable
private fun Trouble(text: String) {
    val look = LocalLook.current
    val shape = look.corner(12f)
    Row(
        Modifier
            .padding(vertical = 8.dp)
            .fillMaxWidth()
            .clip(shape)
            .background(look.danger.copy(alpha = 0.09f))
            .border(1.dp, look.danger.copy(alpha = 0.25f), shape)
            .padding(14.dp),
        Arrangement.spacedBy(10.dp),
    ) {
        Icon("triangle-alert", look.danger, 18.dp)
        Say(text, look.type(15f), Modifier.weight(1f))
    }
}

/** A group of rows. Each is drawn only when it is seen, so a long list costs nothing. */
private fun LazyListScope.group(ix: Int, section: Section, place: Place) {
    if (section.title.isNotEmpty()) {
        item("section:$ix") { GroupTitle(section) }
    } else if (ix > 0) {
        item("gap:$ix") { Spacer(Modifier.height(14.dp)) }
    }
    val raised = section.rows.any { it.row.isRaised() && !it.stands() }
    itemsIndexed(section.rows, { _, line -> "$ix:${line.id}" }, { _, line -> line.row::class }) { at, line ->
        if (!raised) {
            ShowRow(line, place, false)
        } else {
            val next = section.rows.getOrNull(at + 1)
            Box(
                Modifier.fillMaxWidth().partOfPanel(
                    LocalLook.current,
                    first = at == 0,
                    last = next == null,
                    ruled = next != null && line.row.isRaised() && next.row.isRaised(),
                ).padding(
                    // Text alone keeps away from the edge of the panel.
                    top = if (at == 0 && !line.row.isRaised()) 8.dp else 0.dp,
                    bottom = if (next == null && !line.row.isRaised()) 8.dp else 0.dp,
                ),
            ) { ShowRow(line, place, true) }
        }
    }
}

/** The tabs at the top of a page. */
private fun Page.tabs() = sections.firstOrNull()?.rows?.firstOrNull()?.takeIf { it.stands() }

/** What is scrolled away melts into the edge above it. */
private fun Modifier.fadesIn(list: LazyListState, below: Boolean): Modifier =
    graphicsLayer {
        val fades = list.canScrollBackward || below && list.canScrollForward
        compositingStrategy =
            if (fades) CompositingStrategy.Offscreen else CompositingStrategy.Auto
    }.drawWithContent {
        drawContent()
        if (below && list.canScrollForward) {
            val far = 30.dp.toPx()
            val from = size.height - far
            drawRect(
                Brush.verticalGradient(listOf(Color.Black, Color.Transparent), from, size.height),
                Offset(0f, from),
                Size(size.width, far),
                blendMode = BlendMode.DstIn,
            )
        }
        if (list.canScrollBackward) {
            val far = 18.dp.toPx()
            drawRect(
                Brush.verticalGradient(listOf(Color.Transparent, Color.Black), 0f, far),
                size = Size(size.width, far),
                blendMode = BlendMode.DstIn,
            )
        }
    }

/** The tabs of a page have no panel around them. */
private fun Line.stands() = row is com.argentum.Row.Choice && label.isEmpty()

@Composable
private fun GroupTitle(section: Section) {
    val look = LocalLook.current
    Row(
        Modifier.padding(top = 20.dp, bottom = 9.dp, start = 2.dp).fillMaxWidth(),
        Arrangement.spacedBy(10.dp),
        Alignment.CenterVertically,
    ) {
        Say(
            section.title,
            look.type(14.5f, look.text2, 600),
            Modifier.semantics { heading() },
        )
        Spacer(Modifier.weight(1f))
        if (section.counts.isNotEmpty()) Say(section.counts, look.small, lines = 1)
        if (section.only.isNotEmpty()) {
            Row(
                horizontalArrangement = Arrangement.spacedBy(5.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon("folder", look.text3, 14.dp)
                Say(section.only, look.small, lines = 1)
            }
        }
    }
}

/** The part of a raised panel behind one row. Only its ends are round. */
fun Modifier.partOfPanel(look: Look, first: Boolean, last: Boolean, ruled: Boolean) =
    clipToBounds().drawBehind {
        val round = CornerRadius(look.round(14f).toPx())
        val hidden = round.y * 2 + 2.dp.toPx()
        val top = if (first) 0f else -hidden
        val tall = size.height - top + if (last) 0f else hidden
        val color = if (look.seesThrough) {
            look.surface.copy(alpha = if (look.light) 0.62f else 0.5f)
        } else {
            look.surface
        }
        drawRoundRect(color, Offset(0f, top), Size(size.width, tall), round)
        val line = 1.dp.toPx()
        drawRoundRect(
            look.line,
            Offset(line / 2, top + line / 2),
            Size(size.width - line, tall - line),
            round,
            Stroke(line),
        )
        if (ruled) {
            val inset = 16.dp.toPx()
            drawRect(
                look.line,
                Offset(inset, size.height - line),
                Size(size.width - inset, line),
            )
        }
    }

@Composable
private fun PageFoot(page: Page, place: Place, modifier: Modifier) {
    page.write?.let {
        WriteLine(it, place, modifier)
        return
    }
    if (page.foot.isEmpty()) return
    Feet(page.foot, place, modifier.padding(horizontal = 16.dp, vertical = 10.dp))
}

/** The buttons at the lower edge: side by side while their words fit. */
@Composable
fun Feet(all: List<Press>, place: Place, modifier: Modifier = Modifier) {
    val sorted = all.sortedBy { it.tone == Tone.Main || it.tone == Tone.Removes }
    if (all.size <= 2 && all.sumOf { it.label.length } <= 30) {
        Row(modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp)) {
            for (press in sorted) {
                PushButton(
                    press.label,
                    press.tone,
                    about = press.about,
                    modifier = Modifier.weight(1f),
                    wide = true,
                ) { place.press(press.id) }
            }
        }
        return
    }
    Column(modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
        for (press in sorted.reversed()) {
            PushButton(
                press.label,
                press.tone,
                about = press.about,
                modifier = Modifier.fillMaxWidth(),
                wide = true,
            ) { place.press(press.id) }
        }
    }
}

/** The field of a side question. */
@Composable
private fun WriteLine(write: Write, place: Place, modifier: Modifier) {
    val look = LocalLook.current
    var text by remember(write.turned) { mutableStateOf("") }
    val shape = look.corner(22f)
    fun send() {
        if (write.ready || text.isNotBlank()) place.press("write:send")
    }
    val first = remember { FocusRequester() }
    LaunchedEffect(Unit) {
        if (write.turned > 0) return@LaunchedEffect
        delay(260)
        first.requestFocus()
    }
    Row(
        modifier
            .padding(horizontal = 12.dp, vertical = 10.dp)
            .fillMaxWidth()
            .clip(shape)
            .background(look.lit(look.surface))
            .border(1.dp, look.strongLine, shape),
        verticalAlignment = Alignment.Bottom,
    ) {
        BasicTextField(
            text,
            {
                text = it
                place.writes("write", it)
            },
            Modifier
                .weight(1f)
                .focusRequester(first)
                .padding(start = 18.dp, top = 15.dp, bottom = 15.dp)
                .semantics { contentDescription = write.hint },
            textStyle = look.body,
            maxLines = 6,
            cursorBrush = SolidColor(look.silver),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
            keyboardActions = KeyboardActions { send() },
            decorationBox = { field ->
                Box {
                    if (text.isEmpty()) Say(write.hint, look.body.copy(color = look.text3), lines = 1)
                    field()
                }
            },
        )
        MainButton(
            if (write.works) "square" else "send",
            Screen.say(if (write.works) "stop" else "send"),
            write.works || text.isNotBlank(),
            Modifier.padding(4.dp),
        ) { if (write.works) place.press("write:stop") else send() }
    }
}

/** A widget with its name. A tap folds it, and the dots lead to what can be done. */
@Composable
fun CardBox(card: Card, place: Place, modifier: Modifier = Modifier) {
    val outer = LocalLook.current
    val trust = Screen.trust
    val look = if (card.asks) remember(trust, outer) { trust.over(outer) } else outer
    CompositionLocalProvider(LocalLook provides look) {
        val shape = look.corner(14f)
        val id = "widget:${card.id}"
        Column(
            modifier
                .fillMaxWidth()
                .clip(shape)
                .background(if (card.asks) SolidColor(look.canvas) else look.panel)
                .border(1.dp, if (card.asks) look.strongLine else look.line, shape),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Row(
                    Modifier
                        .weight(1f)
                        .press(open = !card.folded) { place.press(id) }
                        .heightIn(min = TOUCH)
                        .padding(start = 14.dp),
                    Arrangement.spacedBy(8.dp),
                    Alignment.CenterVertically,
                ) {
                    Say(card.title, look.type(15f, weight = 600), Modifier.weight(1f, false), 1)
                    Fold(!card.folded)
                }
                IconButton("ellipsis", Screen.say("more"), color = look.text3) {
                    place.press("$id:menu")
                }
            }
            if (!card.folded) CardRows(card.rows, place)
        }
    }
}

@Composable
private fun ColumnScope.CardRows(rows: List<Line>, place: Place) {
    Column(Modifier.padding(start = 14.dp, end = 14.dp, bottom = 10.dp)) {
        for (line in rows) key(line.id) { ShowRow(line, place, false) }
    }
}

/** A list from below. */
@Composable
fun SheetView(page: Page, list: LazyListState) {
    val outer = LocalLook.current
    val trust = Screen.trust
    val look = if (page.trust) remember(trust, outer) { trust.over(outer) } else outer
    val place = remember { Place("sheet") }
    CompositionLocalProvider(LocalLook provides look) {
        Column(Modifier.background(look.overlay), horizontalAlignment = Alignment.CenterHorizontally) {
            Box(
                Modifier
                    .padding(top = 10.dp, bottom = 6.dp)
                    .clip(look.corner(3f))
                    .background(look.text3.copy(alpha = 0.45f))
                    .padding(horizontal = 18.dp, vertical = 2.dp),
            )
            if (page.title.isNotEmpty()) {
                Say(
                    page.title,
                    look.type(18f, weight = 600, height = 1.3f),
                    Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 18.dp, vertical = 8.dp)
                        .semantics { heading() },
                )
            }
            Tabs(page, place)
            page.find?.let { Finds(page, it, place) }
            Body(page, place, list, 0.dp, Modifier.weight(1f, false))
            PageFoot(page, place, Modifier)
        }
    }
}

/** A question with a yes and a no, in the middle and in the colors of approvals. */
@Composable
fun AskedView(asked: Asked) {
    val outer = LocalLook.current
    val trust = Screen.trust
    val look = remember(trust, outer) { trust.over(outer) }
    CompositionLocalProvider(LocalLook provides look) {
        val shape = look.corner(20f)
        Column(
            Modifier
                .padding(20.dp)
                .widthIn(max = 420.dp)
                .fillMaxWidth()
                .clip(shape)
                .background(look.canvas)
                .border(1.dp, look.strongLine, shape)
                .padding(20.dp),
            Arrangement.spacedBy(14.dp),
        ) {
            Say(
                asked.title,
                look.type(18f, weight = 600, height = 1.3f),
                Modifier.semantics { heading() },
            )
            Column(
                Modifier.weight(1f, false).verticalScroll(rememberScrollState()),
                Arrangement.spacedBy(12.dp),
            ) {
                if (asked.text.isNotEmpty()) Say(asked.text, look.type(15.5f, look.text2))
                for ((name, value) in asked.facts) {
                    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Say(name, look.small)
                        Say(value, look.type(15.5f))
                    }
                }
            }
            Row(Modifier.offset(y = 4.dp), Arrangement.spacedBy(10.dp)) {
                PushButton(asked.no, modifier = Modifier.weight(1f), wide = true) {
                    Core.act("say", "id" to asked.id, "yes" to false)
                }
                PushButton(asked.yes, Tone.Main, modifier = Modifier.weight(1f), wide = true) {
                    Core.act("say", "id" to asked.id, "yes" to true)
                }
            }
        }
    }
}
