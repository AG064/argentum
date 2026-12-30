// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.selection.DisableSelection
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em

private infix fun Int.has(look: Int) = this and look != 0

/** The words of an answer with their looks and links. */
fun Words.styled(look: Look): AnnotatedString {
    if (parts.isEmpty()) return AnnotatedString(text)
    return AnnotatedString.Builder(text).apply {
        for (part in parts) {
            val to = part.to.coerceAtMost(text.length)
            if (part.from >= to) continue
            val style = SpanStyle(
                fontWeight = FontWeight.SemiBold.takeIf { part.look has Words.BOLD },
                fontStyle = FontStyle.Italic.takeIf { part.look has Words.ITALIC },
                textDecoration = TextDecoration.LineThrough.takeIf { part.look has Words.STRIKE },
            )
            addStyle(style, part.from, to)
            if (part.look has Words.CODE) {
                addStyle(
                    SpanStyle(
                        fontFamily = FontFamily.Monospace,
                        fontSize = 0.88.em,
                        background = look.raised,
                    ),
                    part.from,
                    to,
                )
            }
            part.link?.let { address ->
                addLink(
                    LinkAnnotation.Clickable(
                        address,
                        TextLinkStyles(
                            SpanStyle(look.accentInk, textDecoration = TextDecoration.Underline),
                        ),
                    ) { Core.act("link", "address" to address) },
                    part.from,
                    to,
                )
            }
        }
    }.toAnnotatedString()
}

@Composable
fun Rich(words: Words, style: TextStyle = LocalLook.current.body, modifier: Modifier = Modifier) {
    val look = LocalLook.current
    val text = remember(words, look) { words.styled(look) }
    BasicText(text, modifier, style)
}

@Composable
fun ShowPiece(piece: Piece, modifier: Modifier = Modifier) {
    val look = LocalLook.current
    when (piece) {
        is Piece.Text -> Rich(piece.words, modifier = modifier)
        is Piece.Heading -> Rich(
            piece.words,
            look.type(
                when (piece.level) {
                    1 -> 21f
                    2 -> 19f
                    else -> 17f
                },
                weight = 600,
                height = 1.35f,
            ),
            modifier.padding(top = 6.dp).semantics { heading() },
        )
        is Piece.Code -> CodeBox(piece, modifier)
        is Piece.Item -> Point(piece, modifier)
        is Piece.Quote -> Rich(
            piece.words,
            look.body.copy(color = look.text2),
            modifier
                .drawBehind {
                    drawRect(look.strongLine, size = Size(3.dp.toPx(), size.height))
                }
                .padding(start = 14.dp),
        )
        is Piece.Table -> TableBox(piece, modifier)
        Piece.Rule -> Rule(modifier.fillMaxWidth().padding(vertical = 6.dp))
    }
}

@Composable
private fun Point(item: Piece.Item, modifier: Modifier) {
    val look = LocalLook.current
    Row(modifier.padding(start = (item.depth * 18).dp)) {
        val line = with(androidx.compose.ui.platform.LocalDensity.current) {
            look.body.lineHeight.toDp()
        }
        Box(Modifier.widthIn(min = 24.dp).heightIn(min = line), Alignment.CenterStart) {
            when {
                item.done != null -> Icon(
                    if (item.done) "check" else "square",
                    if (item.done) look.ok else look.text3,
                    17.dp,
                )
                item.marker.firstOrNull()?.isDigit() == true ->
                    Say(item.marker, look.body.copy(color = look.text3))
                else -> Box(Modifier.padding(start = 2.dp)) { Dot() }
            }
        }
        Rich(item.words, modifier = Modifier.weight(1f))
    }
}

@Composable
private fun Dot() {
    val look = LocalLook.current
    Box(
        Modifier
            .width(6.dp)
            .height(6.dp)
            .clip(androidx.compose.foundation.shape.CircleShape)
            .background(look.text3),
    )
}

/** The color of a part of code, by its number in the core. */
private fun Look.codeStyle(kind: Int, diff: Boolean) = when (kind) {
    0 -> SpanStyle(accentInk)
    1 -> SpanStyle(added)
    2 -> SpanStyle(warn)
    3 -> SpanStyle(text3, fontStyle = FontStyle.Italic.takeIf { !diff })
    4 -> SpanStyle(text)
    5 -> SpanStyle(silver)
    6 -> SpanStyle(added)
    else -> SpanStyle(removed)
}

private const val ADDED = 6
private const val TAKEN = 7

/** Some lines of code, with a color for each part. */
@Composable
fun CodeLines(
    words: Words,
    diff: Boolean,
    numbersFrom: Int?,
    scroll: ScrollState,
    modifier: Modifier = Modifier,
) {
    val look = LocalLook.current
    val text = remember(words, look, diff) {
        AnnotatedString.Builder(words.text).apply {
            for (part in words.parts) {
                addStyle(look.codeStyle(part.look, diff), part.from, part.to)
            }
        }.toAnnotatedString()
    }
    var laid by remember { mutableStateOf<TextLayoutResult?>(null) }
    // The color of a changed line goes from edge to edge, also where the text is short.
    val lines = Modifier.drawBehind {
        val lines = laid ?: return@drawBehind
        for (part in words.parts) {
            val color = when (part.look) {
                ADDED -> look.addedBack
                TAKEN -> look.removedBack
                else -> continue
            }
            if (part.from >= lines.layoutInput.text.length) continue
            val line = lines.getLineForOffset(part.from)
            val top = lines.getLineTop(line)
            drawRect(color, Offset(0f, top), Size(size.width, lines.getLineBottom(line) - top))
        }
    }
    Row(modifier.fillMaxWidth()) {
        if (numbersFrom != null) {
            val count = words.text.count { it == '\n' } + 1
            DisableSelection {
                BasicText(
                    (numbersFrom until numbersFrom + count).joinToString("\n"),
                    Modifier.padding(start = 12.dp),
                    look.mono.copy(color = look.text3, textAlign = TextAlign.End),
                )
            }
        }
        Box(Modifier.weight(1f).then(if (diff) lines else Modifier).horizontalScroll(scroll)) {
            BasicText(
                text,
                Modifier.padding(horizontal = 14.dp),
                look.mono,
                onTextLayout = { laid = it },
                softWrap = false,
            )
        }
    }
}

@Composable
private fun CodeBox(code: Piece.Code, modifier: Modifier) {
    val look = LocalLook.current
    val shape = look.corner(12f)
    Column(
        modifier
            .fillMaxWidth()
            .clip(shape)
            .background(look.code)
            .border(1.dp, look.line, shape),
    ) {
        // Without a title, its name and what can be done with it stand around it.
        if (code.title.isNotEmpty()) {
            DisableSelection {
                Row(
                    Modifier.padding(start = 14.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Say(code.title, look.small, Modifier.weight(1f), 1)
                    IconButton("copy", Screen.say("copy"), color = look.text3, size = 17.dp) {
                        Screen.activity?.copy(code.words.text)
                    }
                }
            }
            Rule(Modifier.fillMaxWidth())
        }
        CodeLines(
            code.words,
            code.diff,
            1.takeIf { code.numbers },
            rememberScrollState(),
            Modifier.padding(vertical = 10.dp),
        )
    }
}

/** A table that can be moved sideways when it is wider than the phone. */
@Composable
private fun TableBox(table: Piece.Table, modifier: Modifier) {
    val look = LocalLook.current
    val shape = look.corner(12f)
    val columns = maxOf(table.head.size, table.rows.maxOfOrNull { it.size } ?: 0)
    if (columns == 0) return
    val cells = buildList {
        if (table.head.isNotEmpty()) add(table.head)
        addAll(table.rows)
    }
    Box(
        modifier
            .fillMaxWidth()
            .clip(shape)
            .background(look.panel)
            .border(1.dp, look.line, shape)
            .horizontalScroll(rememberScrollState()),
        // A table is never narrower than its frame.
        propagateMinConstraints = true,
    ) {
        Layout(
            {
                for ((at, row) in cells.withIndex()) {
                    val head = at == 0 && table.head.isNotEmpty()
                    for (column in 0 until columns) {
                        val style = if (head) look.type(14f, weight = 600) else look.type(14.5f)
                        val align = when (table.align.getOrNull(column)) {
                            1 -> TextAlign.Center
                            2 -> TextAlign.End
                            else -> TextAlign.Start
                        }
                        Rich(
                            row.getOrNull(column) ?: Words(""),
                            style.copy(textAlign = align),
                            Modifier.padding(horizontal = 14.dp, vertical = 10.dp),
                        )
                    }
                }
                repeat(cells.size - 1) { Box(Modifier.background(look.line)) }
            },
        ) { all, limits ->
            val most = 240.dp.roundToPx()
            val cellCount = cells.size * columns
            val widths = IntArray(columns) { column ->
                (0 until cells.size).maxOf {
                    all[it * columns + column].maxIntrinsicWidth(Constraints.Infinity)
                }.coerceAtMost(most)
            }
            // Room that is left goes to all of them alike.
            val spare = limits.minWidth.coerceAtLeast(0) - widths.sum()
            if (spare > 0) for (column in widths.indices) widths[column] += spare / columns
            val placed = List(cellCount) {
                all[it].measure(Constraints.fixedWidth(widths[it % columns]))
            }
            val heights = IntArray(cells.size) { row ->
                (0 until columns).maxOf { placed[row * columns + it].height }
            }
            val wide = maxOf(widths.sum(), limits.minWidth)
            val rules = List(cells.size - 1) {
                all[cellCount + it].measure(Constraints.fixed(wide, 1.dp.roundToPx()))
            }
            layout(wide, heights.sum()) {
                var y = 0
                for (row in cells.indices) {
                    var x = 0
                    for (column in 0 until columns) {
                        placed[row * columns + column].place(x, y)
                        x += widths[column]
                    }
                    y += heights[row]
                    rules.getOrNull(row)?.place(0, y)
                }
            }
        }
    }
}

/** What was added and what was taken away. */
@Composable
fun Counts(added: Int, removed: Int, modifier: Modifier = Modifier) {
    val look = LocalLook.current
    if (added == 0 && removed == 0) return
    Row(modifier, Arrangement.spacedBy(6.dp)) {
        if (added > 0) Say("+$added", look.type(14f, look.added), lines = 1)
        if (removed > 0) Say("\u2212$removed", look.type(14f, look.removed), lines = 1)
    }
}

/** A thin line at the start that says that what stands here belongs to what is above. */
@Composable
fun Inside(depth: Int, content: @Composable () -> Unit) {
    val look = LocalLook.current
    if (depth == 0) {
        content()
        return
    }
    Row(Modifier.height(IntrinsicSize.Min)) {
        repeat(depth) {
            Box(
                Modifier
                    .padding(start = 9.dp, end = 13.dp)
                    .width(1.dp)
                    .fillMaxHeight()
                    .background(look.strongLine),
            )
        }
        Box(Modifier.weight(1f)) { content() }
    }
}
