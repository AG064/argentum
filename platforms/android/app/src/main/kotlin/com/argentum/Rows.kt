// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.gestures.awaitHorizontalTouchSlopOrCancellation
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.graphics.Color as Ink
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.error
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import org.json.JSONObject
import kotlin.math.abs
import kotlin.math.roundToInt
import androidx.compose.foundation.layout.Row as RowBox
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInParent

/** Where the rows stand, so that the core finds what they do. */
class Place(private val on: String) {
    private fun send(id: String, input: Any) =
        Core.act("row", "on" to on, "id" to id, "input" to input)

    private fun one(name: String, value: Any) = JSONObject().put(name, value)

    fun press(id: String) = send(id, "press")

    fun turn(id: String, to: Boolean) = send(id, one("on", to))

    fun number(id: String, to: Int) = send(id, one("number", to))

    fun writes(id: String, text: String) = typed(id, one("types", text))

    fun wrote(id: String, text: String) = typed(id, one("is", text))

    fun find(text: String) = Core.tell("find", "on" to on, "text" to text)

    private fun typed(id: String, input: Any) =
        Core.tell("row", "on" to on, "id" to id, "input" to input)
}

/** Whether a row belongs into a raised panel with others, or stands on the page. */
fun Row.isRaised(): Boolean = when (this) {
    is Row.Switch, is Row.Choice, is Row.Slider, is Row.Stepper, is Row.Field, is Row.Open,
    is Row.Buttons, is Row.Fact, is Row.Color, is Row.Bar, is Row.Counts,
    -> true
    else -> false
}

@Composable
fun ShowRow(line: Line, place: Place, inPanel: Boolean) {
    val side = if (inPanel) 16.dp else 0.dp
    Column(Modifier.padding(start = side + (line.depth * 18).dp, end = side)) {
        when (val row = line.row) {
            is Row.Switch -> SwitchRow(line, row, place)
            is Row.Choice -> ChoiceRow(line, row, place)
            is Row.Slider -> SliderRow(line, row, place)
            is Row.Stepper -> StepperRow(line, row, place)
            is Row.Field -> FieldRow(line, row, place)
            is Row.Open -> OpenRow(line, row, place)
            is Row.Buttons -> ButtonsRow(line, row, place)
            is Row.Fact -> FactRow(line, row, place)
            is Row.Figure -> FigureRow(line, row)
            is Row.Step -> StepRow(line, row)
            is Row.Bar -> BarRow(line, row, place)
            is Row.Says -> SaysRow(line, row, place)
            is Row.Themes -> ThemesRow(line, row, place)
            is Row.Color -> ColorRow(line, row, place)
            is Row.Counts -> CountsRow(row)
            is Row.Chart -> ChartRow(line, row)
            is Row.Shares -> SharesRow(line, row)
            Row.Picture -> PictureRow(line)
            is Row.Holds -> Box(Modifier.padding(vertical = 5.dp)) {
                SelectionContainer { ShowPiece(row.piece) }
            }
            Row.Waits -> Box(Modifier.fillMaxWidth().padding(22.dp), Alignment.Center) { Turning() }
        }
        if (line.refused.isNotEmpty()) {
            val look = LocalLook.current
            Say(
                line.refused,
                look.type(14f, look.danger),
                Modifier.padding(bottom = 12.dp).semantics { error(line.refused) },
            )
        }
    }
}

/** The start of most rows: the icon, what it is, and what goes with it. */
@Composable
private fun RowScope.Name(line: Line, style: TextStyle = LocalLook.current.row) {
    val look = LocalLook.current
    if (line.icon.isNotEmpty() || line.mark.isNotEmpty()) {
        val color = if (line.tone == "strong") look.text else look.text3
        Box(
            Modifier.padding(end = 13.dp).then(
                if (line.state.isEmpty()) {
                    Modifier
                } else {
                    Modifier.semantics { contentDescription = line.state }
                },
            ),
        ) { Mark(line.mark, line.icon, color, 21.dp) }
    }
    Column(Modifier.weight(1f).padding(vertical = 12.dp)) {
        val shown = when (line.tone) {
            "strong" -> style.copy(color = look.text)
            "quiet" -> style.copy(color = look.text3)
            else -> style
        }
        if (line.label.isNotEmpty()) Say(line.label, shown)
        val takes = line.takes
        if (takes != null) {
            RowBox(
                Modifier.padding(top = 3.dp),
                Arrangement.spacedBy(10.dp),
                Alignment.CenterVertically,
            ) {
                Takes(takes)
                if (line.note.isNotEmpty()) Say(line.note, look.note)
            }
        } else if (line.note.isNotEmpty()) {
            Say(line.note, look.note, Modifier.padding(top = 2.dp))
        }
    }
}

/** What a model takes in, as small icons. The words are for those who hear the page. */
@Composable
fun Takes(takes: Inputs) {
    val look = LocalLook.current
    RowBox(
        Modifier.clearAndSetSemantics { contentDescription = takes.words },
        Arrangement.spacedBy(6.dp),
        Alignment.CenterVertically,
    ) {
        takes.icons.forEach { Icon(it, look.text3, 15.dp) }
    }
}

@Composable
private fun More(line: Line, place: Place) {
    line.more?.let { more ->
        PressButton(more, Modifier.offset(x = 8.dp)) { place.press(more.id) }
    }
}

@Composable
private fun Line(
    modifier: Modifier = Modifier,
    content: @Composable RowScope.() -> Unit,
) = RowBox(
    modifier.fillMaxWidth().heightIn(min = 54.dp),
    verticalAlignment = Alignment.CenterVertically,
    content = content,
)

@Composable
private fun SwitchRow(line: Line, row: Row.Switch, place: Place) {
    RowBox(verticalAlignment = Alignment.CenterVertically) {
        Line(
            Modifier
                .weight(1f)
                .toggleable(row.on, role = Role.Switch) { place.turn(line.id, it) },
        ) {
            Name(line)
            Box(Modifier.padding(start = 14.dp)) { SwitchKnob(row.on) }
        }
        More(line, place)
    }
}

/** A few words to choose from, next to each other while there is room. */
@Composable
private fun ChoiceRow(line: Line, row: Row.Choice, place: Place) {
    val look = LocalLook.current
    val fits = row.options.size <= 4 && row.options.sumOf { it.length + 4 } <= 38
    Column(Modifier.padding(vertical = if (line.label.isEmpty()) 4.dp else 0.dp)) {
        if (line.label.isNotEmpty()) {
            RowBox(verticalAlignment = Alignment.CenterVertically) {
                Name(line)
                More(line, place)
            }
        }
        val below = Modifier.padding(bottom = if (line.label.isEmpty()) 0.dp else 12.dp)
        if (fits) {
            Segments(row.options, row.chosen, below) { place.number(line.id, it) }
            return@Column
        }
        val scroll = rememberScrollState()
        // Where the chosen one starts and ends, so that it never stands cut at the edge.
        var sight by remember { mutableStateOf(0 to 0) }
        val beyond = with(LocalDensity.current) { 32.dp.roundToPx() }
        LaunchedEffect(sight, scroll.viewportSize) {
            val (start, end) = sight
            val wide = scroll.viewportSize
            if (wide == 0 || end == 0) return@LaunchedEffect
            if (start - beyond < scroll.value) {
                scroll.animateScrollTo(maxOf(0, start - beyond))
            } else if (end + beyond > scroll.value + wide) {
                scroll.animateScrollTo(end + beyond - wide)
            }
        }
        RowBox(
            below.selectableGroup().horizontalScroll(scroll),
            Arrangement.spacedBy(6.dp),
        ) {
            val inner = look.corner(10f)
            row.options.forEachIndexed { ix, option ->
                val chosen = row.chosen == ix
                Box(
                    Modifier
                        .onPlaced {
                            val start = it.positionInParent().x.roundToInt()
                            if (chosen) sight = start to start + it.size.width
                        }
                        .heightIn(min = TOUCH)
                        .clip(inner)
                        .background(if (chosen) look.chosen else look.code.copy(alpha = 0f))
                        .border(1.dp, look.line, inner)
                        .selectable(chosen, role = Role.RadioButton) { place.number(line.id, ix) }
                        .padding(horizontal = 16.dp),
                    Alignment.Center,
                ) { Segment(option, chosen) }
            }
        }
    }
}

@Composable
private fun Segment(label: String, chosen: Boolean) {
    val look = LocalLook.current
    val color = if (chosen) look.text else look.text2
    Say(label, look.type(15f, color, if (chosen) 500 else 400), lines = 1)
}

/** One of a few words, all of them in sight. */
@Composable
fun Segments(
    options: List<String>,
    chosen: Int?,
    modifier: Modifier = Modifier,
    picks: (Int) -> Unit,
) {
    val look = LocalLook.current
    val inner = look.corner(10f)
    // Large letters need two lines of them.
    val scale = look.font * LocalDensity.current.fontScale
    val large = options.size > 2 && options.sumOf { it.length + 2 } * scale > 44f
    val lines = if (large) options.chunked((options.size + 1) / 2) else listOf(options)
    Column(
        modifier
            .selectableGroup()
            .fillMaxWidth()
            .clip(look.corner(12f))
            .background(look.code)
            .padding(3.dp),
    ) {
        lines.forEachIndexed { row, line ->
            RowBox {
                line.forEachIndexed { at, option ->
                    val ix = row * lines[0].size + at
                    val here = chosen == ix
                    Box(
                        Modifier
                            .weight(if (large) 1f else option.length + 4f)
                            .heightIn(min = 42.dp)
                            .clip(inner)
                            .background(if (here) look.chosen else look.code.copy(alpha = 0f))
                            .selectable(here, role = Role.RadioButton) { picks(ix) }
                            .padding(horizontal = 4.dp),
                        Alignment.Center,
                    ) { Segment(option, here) }
                }
            }
        }
    }
}

@Composable
private fun SliderRow(line: Line, row: Row.Slider, place: Place) {
    val look = LocalLook.current
    var moved by remember(row.now) { mutableStateOf<Int?>(null) }
    val now = moved ?: row.now
    Column(Modifier.padding(bottom = 8.dp)) {
        RowBox(verticalAlignment = Alignment.CenterVertically) {
            Name(line)
            // While it moves, the number stands in for the words of the core.
            Say(if (moved == null) row.shown else now.toString(), look.type(15f, look.text2))
            More(line, place)
        }
        Slide(
            now,
            row,
            Modifier.semantics {
                contentDescription = line.label
                stateDescription = row.shown
                progressBarRangeInfo = ProgressBarRangeInfo(
                    row.now.toFloat(),
                    row.min.toFloat()..row.max.toFloat(),
                )
                setProgress {
                    place.number(line.id, snapped(it, row))
                    true
                }
            },
            { moved = it },
        ) { place.number(line.id, it) }
    }
}

private fun snapped(value: Float, row: Row.Slider): Int {
    val steps = ((value - row.min) / row.step).roundToInt()
    return (row.min + steps * row.step).coerceIn(row.min, row.max)
}

@Composable
private fun Slide(
    now: Int,
    row: Row.Slider,
    modifier: Modifier,
    moves: (Int) -> Unit,
    ends: (Int) -> Unit,
) {
    val look = LocalLook.current
    val latest by rememberUpdatedState(row)
    Canvas(
        modifier
            .fillMaxWidth()
            .height(TOUCH)
            .pointerInput(row.id()) {
                val knob = 12.dp.toPx()
                fun at(x: Float): Int {
                    val part = (x - knob) / (size.width - 2 * knob)
                    return snapped(latest.min + part * (latest.max - latest.min), latest)
                }
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false)
                    var last = at(down.position.x)
                    val drag = awaitHorizontalTouchSlopOrCancellation(down.id) { change, _ ->
                        change.consume()
                        last = at(change.position.x)
                        moves(last)
                    }
                    if (drag != null) {
                        horizontalDrag(drag.id) {
                            it.consume()
                            last = at(it.position.x)
                            moves(last)
                        }
                        ends(last)
                    } else if (currentEvent.changes.none { it.isConsumed || it.pressed }) {
                        // A tap goes there at once.
                        ends(last)
                    }
                }
            },
    ) {
        val knob = 12.dp.toPx()
        val thick = 4.dp.toPx()
        val room = size.width - 2 * knob
        fun x(value: Int) = knob + room * (value - row.min) / (row.max - row.min).coerceAtLeast(1)
        val middle = size.height / 2
        drawLine(
            look.text3.copy(alpha = 0.3f),
            Offset(knob, middle),
            Offset(size.width - knob, middle),
            thick,
            StrokeCap.Round,
        )
        drawLine(look.silver, Offset(knob, middle), Offset(x(now), middle), thick, StrokeCap.Round)
        // Where the usual value is, unless the knob is there or covers half of it.
        row.usual?.takeIf { abs(x(it) - x(now)) > knob }?.let {
            drawCircle(look.text3, 3.dp.toPx(), Offset(x(it), middle + 13.dp.toPx()))
        }
        drawCircle(look.silver, knob * 0.92f, Offset(x(now), middle))
    }
}

private fun Row.Slider.id() = listOf(min, max, step)

@Composable
private fun StepperRow(line: Line, row: Row.Stepper, place: Place) {
    val look = LocalLook.current
    var written by remember(row.text) { mutableStateOf(row.text) }
    var writes by remember { mutableStateOf(false) }
    val focus = LocalFocusManager.current
    val field = remember { Any() }
    DisposableEffect(field) { onDispose { Unsaved.drop(field) } }
    Line {
        Name(line)
        IconButton("minus", "\u2212", size = 18.dp) { place.number(line.id, -1) }
        Box(contentAlignment = Alignment.Center) {
            val color = if (row.empty && !writes) look.text3 else look.text
            BasicTextField(
                if (writes) written else row.shown,
                {
                    if (writes && it != written) {
                        written = it
                        Unsaved.hold(field) { place.wrote(line.id, it) }
                    }
                },
                Modifier
                    .widthIn(min = 52.dp, max = 120.dp)
                    .heightIn(min = TOUCH)
                    .onFocusChanged {
                        if (it.isFocused && !writes) {
                            written = row.text
                            writes = true
                        } else if (!it.isFocused && writes) {
                            writes = false
                            Unsaved.give()
                        }
                    }
                    .semantics { contentDescription = line.label },
                textStyle = look.type(15.5f, color).copy(textAlign = TextAlign.Center),
                singleLine = true,
                cursorBrush = SolidColor(look.silver),
                keyboardOptions = KeyboardOptions(
                    keyboardType = KeyboardType.Text,
                    imeAction = ImeAction.Done,
                ),
                keyboardActions = KeyboardActions { focus.clearFocus() },
                decorationBox = { field ->
                    Box(Modifier.padding(horizontal = 4.dp), Alignment.Center) { field() }
                },
            )
        }
        IconButton("plus", "+", Modifier.offset(x = 8.dp), size = 18.dp) {
            place.number(line.id, 1)
        }
    }
}

@Composable
private fun FieldRow(line: Line, row: Row.Field, place: Place) {
    val look = LocalLook.current
    Column(Modifier.padding(bottom = 12.dp)) {
        if (line.label.isNotEmpty() || line.note.isNotEmpty()) {
            RowBox(verticalAlignment = Alignment.CenterVertically) {
                Name(line)
                More(line, place)
            }
        } else {
            Spacer(Modifier.height(12.dp))
        }
        WritingField(
            line.id,
            row.text,
            line.label,
            row.example,
            refused = line.refused.isNotEmpty(),
            secret = row.secret,
            number = row.number,
            lines = row.lines,
            back = look.code,
            types = { if (row.live) place.writes(line.id, it) },
        ) { place.wrote(line.id, it) }
    }
}

/**
 * A field. What is written stays here until it is left, or something else is done,
 * whatever the core draws.
 */
@Composable
fun WritingField(
    id: String,
    text: String,
    says: String,
    example: String,
    modifier: Modifier = Modifier,
    refused: Boolean = false,
    secret: Boolean = false,
    number: Boolean = false,
    lines: Int = 1,
    back: Ink = LocalLook.current.code,
    icon: String = "",
    action: ImeAction = if (lines > 1) ImeAction.Default else ImeAction.Done,
    types: (String) -> Unit = {},
    wrote: (String) -> Unit,
) {
    val look = LocalLook.current
    val focus = LocalFocusManager.current
    var written by remember(id) { mutableStateOf(text) }
    var focused by remember(id) { mutableStateOf(false) }
    val known by rememberUpdatedState(text)
    val turnedDown by rememberUpdatedState(refused)
    val gives by rememberUpdatedState(wrote)
    val field = remember(id) { Any() }
    LaunchedEffect(text) { if (!focused) written = text }
    DisposableEffect(field) { onDispose { Unsaved.drop(field) } }
    val shape = look.corner(12f)
    BasicTextField(
        written,
        {
            if (it != written) {
                written = it
                types(it)
                Unsaved.hold(field) { if (it != known || turnedDown) gives(it) }
            }
        },
        modifier
            .fillMaxWidth()
            .onFocusChanged {
                val left = focused && !it.isFocused
                focused = it.isFocused
                if (left && !Unsaved.give() && !refused && !secret) written = text
            }
            .semantics { if (says.isNotEmpty()) contentDescription = says },
        textStyle = look.type(16f, mono = secret),
        singleLine = lines <= 1,
        minLines = if (lines > 1) lines else 1,
        maxLines = if (lines > 1) 12 else 1,
        cursorBrush = SolidColor(look.silver),
        visualTransformation = if (secret) {
            PasswordVisualTransformation()
        } else {
            VisualTransformation.None
        },
        keyboardOptions = KeyboardOptions(
            capitalization = KeyboardCapitalization.None,
            autoCorrectEnabled = if (secret || number) false else null,
            keyboardType = when {
                secret -> KeyboardType.Password
                number -> KeyboardType.Decimal
                else -> KeyboardType.Text
            },
            imeAction = action,
        ),
        keyboardActions = KeyboardActions(
            onDone = { focus.clearFocus() },
            onSearch = { focus.clearFocus() },
        ),
        decorationBox = { field ->
            RowBox(
                Modifier
                    .clip(shape)
                    .background(back)
                    .border(
                        1.dp,
                        when {
                            refused -> look.danger
                            focused -> look.silver.copy(alpha = 0.55f)
                            else -> look.line
                        },
                        shape,
                    )
                    .heightIn(min = TOUCH)
                    .padding(horizontal = 14.dp, vertical = 11.dp),
                Arrangement.spacedBy(10.dp),
                if (lines > 1) Alignment.Top else Alignment.CenterVertically,
            ) {
                if (icon.isNotEmpty()) Icon(icon, look.text3, 18.dp)
                Box(Modifier.weight(1f)) {
                    if (written.isEmpty()) Say(example, look.type(16f, look.text3), lines = 1)
                    field()
                }
            }
        },
    )
}

@Composable
private fun OpenRow(line: Line, row: Row.Open, place: Place) {
    val look = LocalLook.current
    RowBox(verticalAlignment = Alignment.CenterVertically) {
        Line(
            Modifier
                .weight(1f)
                .press(open = row.open) { place.press(line.id) }
                .semantics { if (row.chosen) selected = true },
        ) {
            Name(line)
            if (row.shown.isNotEmpty()) {
                Say(
                    row.shown,
                    look.type(15f, look.text3).copy(textAlign = TextAlign.End),
                    Modifier.padding(start = 12.dp).widthIn(max = 168.dp),
                    2,
                )
            }
            Counts(row.added, row.removed, Modifier.padding(start = 12.dp))
            Box(Modifier.padding(start = 8.dp)) {
                when {
                    row.chosen -> Icon("check", look.silver, 19.dp)
                    row.open != null -> Fold(row.open)
                    // An arrow says that there is more behind the row.
                    line.more == null && !row.acts -> Icon("chevron-right", look.text3.copy(alpha = 0.7f), 17.dp)
                }
            }
        }
        More(line, place)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ButtonsRow(line: Line, row: Row.Buttons, place: Place) {
    val named = line.label.isNotEmpty() || line.note.isNotEmpty()
    // Two short buttons fit beside a name. More of them get a line of their own.
    val beside = named && row.all.sumOf { if (it.icon.isEmpty()) it.label.length + 5 else 6 } < 20
    Column {
        if (named) {
            Line {
                Name(line)
                if (beside) Buttons(row.all, place, Modifier.offset(x = 6.dp))
            }
        }
        if (!beside) {
            FlowRow(
                Modifier.padding(vertical = if (named) 0.dp else 6.dp).padding(bottom = 6.dp),
                Arrangement.spacedBy(8.dp),
            ) { row.all.forEach { press -> PressButton(press) { place.press(press.id) } } }
        }
    }
}

@Composable
private fun Buttons(all: List<Press>, place: Place, modifier: Modifier = Modifier) {
    RowBox(modifier, Arrangement.spacedBy(2.dp), Alignment.CenterVertically) {
        for (press in all) PressButton(press) { place.press(press.id) }
    }
}

@Composable
private fun FactRow(line: Line, row: Row.Fact, place: Place) {
    val look = LocalLook.current
    val value = look.type(15f, look.text2)
    if (row.value.length + line.label.length > 34) {
        RowBox(Modifier.padding(vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
                Say(line.label, look.row)
                SelectionContainer { Say(row.value, value) }
                if (line.note.isNotEmpty()) Say(line.note, look.note)
            }
            More(line, place)
        }
        return
    }
    Line {
        Name(line)
        SelectionContainer(Modifier.padding(start = 12.dp)) { Say(row.value, value) }
        More(line, place)
    }
}

@Composable
private fun FigureRow(line: Line, row: Row.Figure) {
    val look = LocalLook.current
    Column(Modifier.fillMaxWidth().padding(top = 13.dp, bottom = 11.dp)) {
        if (line.label.isNotEmpty()) Say(line.label, look.note)
        Say(row.value, look.type(30f, weight = 600, height = 1.25f))
        if (line.note.isNotEmpty()) Say(line.note, look.note, Modifier.padding(top = 2.dp))
    }
}

/** One step of a run on the line of its time. */
@Composable
private fun StepRow(line: Line, row: Row.Step) {
    val look = LocalLook.current
    val color = look.named(row.color)
    RowBox(
        Modifier.heightIn(min = 36.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        val style = look.type(14.5f, if (line.tone == "quiet") look.text3 else look.text)
        Say(line.label, style, Modifier.weight(1.25f), 1)
        Canvas(Modifier.weight(1f).height(6.dp).clearAndSetSemantics {}) {
            val round = CornerRadius(2.dp.toPx())
            drawRoundRect(look.text3.copy(alpha = 0.16f), cornerRadius = round)
            val wide = (size.width * row.width / 1000f).coerceAtLeast(3.dp.toPx())
            val from = (size.width * row.from / 1000f).coerceAtMost(size.width - wide)
            drawRoundRect(color, Offset(from, 0f), Size(wide, size.height), round)
        }
        Say(
            row.shown,
            look.small.copy(textAlign = TextAlign.End),
            Modifier.widthIn(min = 48.dp),
            1,
        )
    }
}

@Composable
private fun BarRow(line: Line, row: Row.Bar, place: Place) {
    val look = LocalLook.current
    Column(Modifier.padding(bottom = 14.dp)) {
        Line {
            Name(line)
            Say(row.shown, look.type(15f, look.text2), Modifier.padding(start = 12.dp))
            Buttons(row.all, place, Modifier.offset(x = 8.dp))
        }
        Progress(row.part, line.label)
    }
}

@Composable
private fun Progress(part: Int?, says: String) {
    val look = LocalLook.current
    if (part == null) {
        RowBox(Modifier.padding(top = 2.dp)) { Turning(16.dp) }
        return
    }
    Canvas(
        Modifier.fillMaxWidth().height(5.dp).semantics {
            contentDescription = says
            progressBarRangeInfo = ProgressBarRangeInfo(part / 1000f, 0f..1f)
        },
    ) {
        val round = CornerRadius(size.height / 2)
        drawRoundRect(look.text3.copy(alpha = 0.22f), cornerRadius = round)
        if (part > 0) {
            val wide = (size.width * part / 1000f).coerceAtLeast(size.height)
            drawRoundRect(look.silver, size = Size(wide, size.height), cornerRadius = round)
        }
    }
}

@Composable
private fun SaysRow(line: Line, row: Row.Says, place: Place) {
    val look = LocalLook.current
    val color = when {
        row.bad -> look.danger
        line.tone == "strong" -> look.text
        line.tone == "quiet" -> look.text3
        else -> look.text2
    }
    if (row.exact && line.more != null) {
        // What can be taken away stands in a row, with the button at its end.
        Line {
            if (line.icon.isNotEmpty()) {
                Icon(line.icon, look.text2, 19.dp, line.state)
                Spacer(Modifier.width(14.dp))
            }
            Column(Modifier.weight(1f).padding(vertical = 10.dp)) {
                SelectionContainer { Say(line.label, look.mono) }
                if (line.note.isNotEmpty()) Say(line.note, look.note, Modifier.padding(top = 2.dp))
            }
            More(line, place)
        }
        return
    }
    if (row.exact) {
        val shape = look.corner(10f)
        Column(Modifier.padding(vertical = 5.dp)) {
            SelectionContainer(
                Modifier
                    .fillMaxWidth()
                    .clip(shape)
                    .background(look.code)
                    .border(1.dp, look.line, shape)
                    .padding(horizontal = 13.dp, vertical = 11.dp),
            ) { Say(line.label, look.mono) }
            if (line.note.isNotEmpty()) Say(line.note, look.note, Modifier.padding(top = 4.dp))
        }
        return
    }
    RowBox(
        Modifier.padding(vertical = 6.dp),
        Arrangement.spacedBy(10.dp),
        Alignment.CenterVertically,
    ) {
        if (row.bad) Icon("triangle-alert", look.danger, 18.dp)
        if (line.icon.isNotEmpty()) Icon(line.icon, look.text3, 18.dp, line.state)
        Column(Modifier.weight(1f)) {
            SelectionContainer {
                val size = if (line.tone == "strong") 16f else 15f
                Say(line.label, look.type(size, color, if (line.tone == "strong") 500 else 400, 1.5f))
            }
            if (line.note.isNotEmpty()) Say(line.note, look.note)
        }
        More(line, place)
    }
}

// Themes and colors

/** A theme as a small picture of the app. */
@Composable
private fun Small(swatch: Swatch, chosen: Boolean, modifier: Modifier = Modifier) {
    val look = LocalLook.current
    val (canvas, panel, box, text, accent) = swatch.colors.map(::colorOf)
    val shape = look.corner(12f)
    Canvas(
        modifier
            .clip(shape)
            .background(canvas)
            .border(if (chosen) 2.dp else 1.dp, if (chosen) look.silver else look.strongLine, shape),
    ) {
        val (w, h) = size
        val unit = w / 100f
        if (swatch.fields.size >= 4) lights(swatch.fields.map(::colorOf))
        fun bar(x: Float, y: Float, wide: Float, high: Float, color: Ink) =
            drawRoundRect(
                color,
                Offset(x * unit, y * h / 100f),
                Size(wide * unit, high * h / 100f),
                CornerRadius(high * h / 260f),
            )
        bar(0f, 0f, 100f, 15f, panel)
        bar(8f, 5.5f, 30f, 4.5f, text.copy(alpha = 0.8f))
        bar(42f, 24f, 50f, 13f, box)
        bar(8f, 47f, 70f, 4.5f, text.copy(alpha = 0.65f))
        bar(8f, 56f, 56f, 4.5f, text.copy(alpha = 0.35f))
        bar(8f, 76f, 84f, 16f, box)
        drawCircle(accent, 5f * unit, Offset(84f * unit, h * 0.84f))
    }
}

@Composable
private fun ThemesRow(line: Line, row: Row.Themes, place: Place) {
    val look = LocalLook.current
    if (row.all.size == 1) {
        // Only to be looked at.
        Small(row.all[0], false, Modifier.fillMaxWidth().aspectRatio(1.7f))
        return
    }
    val group = Modifier.padding(vertical = 16.dp)
    Column(if (row.opens) group else group.selectableGroup(), Arrangement.spacedBy(14.dp)) {
        for ((at, pair) in row.all.chunked(3).withIndex()) {
            RowBox(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                for ((ix, swatch) in pair.withIndex()) {
                    val number = at * 3 + ix
                    val chosen = row.chosen == number
                    val tile = Modifier.weight(1f).clip(look.corner(12f))
                    Column(
                        if (row.opens) {
                            tile
                                .press { place.number(line.id, number) }
                                .semantics { selected = chosen }
                        } else {
                            tile.selectable(chosen, role = Role.RadioButton) {
                                place.number(line.id, number)
                            }
                        },
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        Small(swatch, chosen, Modifier.fillMaxWidth().aspectRatio(1.12f))
                        Say(
                            swatch.name,
                            look.type(13.5f, if (chosen) look.text else look.text2)
                                .copy(textAlign = TextAlign.Center),
                            Modifier.padding(vertical = 7.dp),
                            1,
                        )
                    }
                }
                repeat(3 - pair.size) { Spacer(Modifier.weight(1f)) }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ColorRow(line: Line, row: Row.Color, place: Place) {
    val look = LocalLook.current
    var picks by remember { mutableStateOf(false) }
    Column {
        Line(Modifier.press(open = picks) { picks = !picks }) {
            Name(line)
            Say(row.color.take(7).uppercase(), look.small, Modifier.padding(end = 10.dp))
            Disc(row.color)
        }
        if (row.choices.isNotEmpty()) {
            FlowRow(Modifier.padding(bottom = 6.dp).offset(x = (-8).dp)) {
                for (choice in row.choices) {
                    Box(
                        Modifier
                            .size(TOUCH)
                            .selectable(choice == row.color, role = Role.RadioButton) {
                                place.wrote(line.id, choice)
                            }
                            .semantics { contentDescription = choice },
                        Alignment.Center,
                    ) { Disc(choice, choice == row.color) }
                }
            }
        }
        if (picks) {
            ColorPicker(row.color, Modifier.padding(bottom = 16.dp)) { place.wrote(line.id, it) }
        }
    }
}

@Composable
private fun Disc(color: String, chosen: Boolean = false) {
    val look = LocalLook.current
    Box(
        Modifier
            .size(32.dp)
            .border(2.dp, if (chosen) look.silver else look.line.copy(alpha = 0f), CircleShape)
            .padding(4.dp)
            .clip(CircleShape)
            .background(colorOf(color))
            .border(1.dp, look.strongLine, CircleShape),
    )
}

// Numbers

/** Some numbers side by side, each with its name over it and what it counts under it. */
@Composable
private fun CountsRow(row: Row.Counts) {
    val look = LocalLook.current
    RowBox(Modifier.padding(vertical = 14.dp).height(IntrinsicSize.Min)) {
        row.all.forEachIndexed { ix, one ->
            if (ix > 0) {
                Box(
                    Modifier
                        .padding(horizontal = 14.dp)
                        .width(1.dp)
                        .fillMaxHeight()
                        .background(look.line),
                )
            }
            Column(Modifier.weight(1f).semantics(mergeDescendants = true) {}) {
                Say(one.label, look.type(13.5f, look.text2), lines = 1)
                Say(one.value, look.type(24f, weight = 600, height = 1.4f), lines = 1)
                if (one.note.isNotEmpty()) Say(one.note, look.type(12.5f, look.text3, height = 1.3f))
            }
        }
    }
}

/** Which color stands for what. */
@Composable
private fun Legend(names: List<Pair<String, Ink>>) {
    val look = LocalLook.current
    RowBox(horizontalArrangement = Arrangement.spacedBy(14.dp)) {
        for ((name, color) in names) {
            RowBox(
                horizontalArrangement = Arrangement.spacedBy(6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(Modifier.size(9.dp).clip(look.corner(3f)).background(color))
                Say(name, look.type(13f, look.text2), lines = 1)
            }
        }
    }
}

/** The names under a chart: as many as fit without touching, and always the last one. */
private fun DrawScope.names(all: List<TextLayoutResult>, top: Float) {
    val each = size.width / all.size
    val gap = 12.dp.toPx()
    fun from(ix: Int): Float {
        val wide = all[ix].size.width
        return (each * (ix + 0.5f) - wide / 2f).coerceIn(0f, (size.width - wide).coerceAtLeast(0f))
    }
    val every = (1..all.size).first { step ->
        val shown = (all.lastIndex downTo 0 step step).toList()
        shown.zipWithNext().all { (right, left) -> from(left) + all[left].size.width + gap <= from(right) }
    }
    for (ix in all.lastIndex downTo 0 step every) drawText(all[ix], topLeft = Offset(from(ix), top))
}

@Composable
private fun ChartRow(line: Line, row: Row.Chart) {
    val look = LocalLook.current
    val columns = row.columns
    if (columns.isEmpty()) return
    var touched by remember(columns.size) { mutableIntStateOf(-1) }
    val marked = if (touched >= 0) touched else row.at ?: -1
    val colors = if (row.names.isEmpty()) {
        look.silver.copy(alpha = 0.8f) to look.silver
    } else {
        look.named("part-1") to look.text3.copy(alpha = 0.75f)
    }
    Column(Modifier.padding(vertical = 8.dp), Arrangement.spacedBy(10.dp)) {
        val one = columns.getOrNull(marked)
        // What is touched is said over the chart, where no finger hides it.
        if (one != null || line.label.isNotEmpty()) {
            val (title, facts) = (one?.about ?: line.label).split('\n', limit = 2)
                .let { it[0] to it.getOrNull(1) }
            Column(Modifier.semantics { liveRegion = LiveRegionMode.Polite }) {
                Say(title, look.type(14f, if (one == null) look.text2 else look.text, 500))
                facts?.let { Say(it, look.type(13.5f, look.text2)) }
            }
        }
        val writer = rememberTextMeasurer(columns.size + 1)
        val quiet = look.type(12f, look.text3)
        val names = remember(columns, quiet) { columns.map { writer.measure(it.label, quiet) } }
        val top = remember(row.top, quiet) { writer.measure(row.top, quiet) }
        val said = columns.joinToString { it.about }
        Canvas(
            Modifier
                .fillMaxWidth()
                .height(168.dp)
                .semantics { contentDescription = said }
                .pointerInput(columns.size) {
                    awaitEachGesture {
                        val down = awaitFirstDown()
                        fun at(x: Float) =
                            (x / size.width * columns.size).toInt().coerceIn(0, columns.lastIndex)
                        touched = at(down.position.x)
                        horizontalDrag(down.id) {
                            it.consume()
                            touched = at(it.position.x)
                        }
                    }
                },
        ) {
            val each = size.width / columns.size
            val foot = size.height - 24.dp.toPx()
            val head = if (row.top.isEmpty()) 4.dp.toPx() else top.size.height + 5.dp.toPx()
            fun y(part: Int) = foot - (foot - head) * part.coerceIn(0, 1000) / 1000f
            val thin = 1.dp.toPx()
            if (row.top.isNotEmpty()) {
                drawText(top, topLeft = Offset(size.width - top.size.width, 0f))
                val dashes = PathEffect.dashPathEffect(floatArrayOf(3.dp.toPx(), 4.dp.toPx()))
                drawLine(look.line, Offset(0f, head), Offset(size.width, head), thin, pathEffect = dashes)
            }
            drawLine(look.strongLine, Offset(0f, foot), Offset(size.width, foot), thin)
            names(names, foot + 6.dp.toPx())
            if (row.line) {
                val path = Path()
                columns.forEachIndexed { ix, column ->
                    val x = each * (ix + 0.5f)
                    if (ix == 0) path.moveTo(x, y(column.height)) else path.lineTo(x, y(column.height))
                }
                drawPath(
                    path,
                    look.silver,
                    style = Stroke(2.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round),
                )
                if (marked >= 0) {
                    val place = Offset(each * (marked + 0.5f), y(columns[marked].height))
                    drawCircle(look.canvas, 6.dp.toPx(), place)
                    drawCircle(look.silver, 4.dp.toPx(), place)
                }
                return@Canvas
            }
            val gap = 3.dp.toPx().coerceAtMost(each * 0.3f)
            val wide = (each - gap).coerceAtMost(28.dp.toPx())
            columns.forEachIndexed { ix, column ->
                if (column.height == 0) return@forEachIndexed
                val x = each * (ix + 0.5f) - wide / 2
                val fade = if (marked < 0 || marked == ix) 1f else 0.45f
                val round = CornerRadius(minOf(4.dp.toPx(), wide / 2))
                val start = y(column.height).coerceAtMost(foot - 2.dp.toPx())
                // Only the upper corners are round. A column stands on its line.
                val shape = Path().apply {
                    addRoundRect(RoundRect(x, start, x + wide, foot, round, round))
                }
                clipPath(shape) {
                    drawRect(colors.first, Offset(x, start), Size(wide, foot - start), fade)
                    if (column.second > 0) {
                        val split = y(column.second) + if (column.second < column.height) thin else 0f
                        drawRect(look.canvas, Offset(x, split - thin), Size(wide, foot - split + thin))
                        drawRect(colors.second, Offset(x, split), Size(wide, foot - split), fade)
                    }
                }
            }
        }
        if (row.names.size == 2) {
            Legend(listOf(row.names[0] to colors.first, row.names[1] to colors.second))
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun SharesRow(line: Line, row: Row.Shares) {
    val look = LocalLook.current
    Column(Modifier.padding(vertical = 8.dp), Arrangement.spacedBy(8.dp)) {
        if (line.label.isNotEmpty()) Say(line.label, look.note)
        Canvas(Modifier.fillMaxWidth().height(10.dp).clearAndSetSemantics {}) {
            val gap = 2.dp.toPx()
            var x = 0f
            for (share in row.all) {
                val wide = size.width * share.part / 1000f
                if (wide <= gap) continue
                drawRoundRect(
                    look.named(share.color),
                    Offset(x, 0f),
                    Size(wide - gap, size.height),
                    CornerRadius(2.dp.toPx()),
                )
                x += wide
            }
        }
        Column {
            for (share in row.all) {
                RowBox(
                    Modifier.fillMaxWidth().padding(vertical = 5.dp),
                    Arrangement.spacedBy(10.dp),
                    Alignment.CenterVertically,
                ) {
                    Box(Modifier.size(9.dp).clip(look.corner(3f)).background(look.named(share.color)))
                    Say(share.label, look.type(15f, look.text2), Modifier.weight(1f), 1)
                    Say(share.shown, look.type(15f), lines = 1)
                }
            }
        }
    }
}

@Composable
private fun ColumnScope.PictureRow(line: Line) {
    val look = LocalLook.current
    val picture = rememberPicture(line.id, true, 480.dp)
    if (picture == null) {
        Box(Modifier.fillMaxWidth().padding(40.dp), Alignment.Center) { Turning() }
        return
    }
    Image(
        picture,
        line.label,
        Modifier
            .align(Alignment.CenterHorizontally)
            .padding(vertical = 8.dp)
            .clip(look.corner(12f))
            .fillMaxWidth()
            .aspectRatio(picture.width / picture.height.toFloat().coerceAtLeast(1f)),
        contentScale = ContentScale.Fit,
    )
}

// Any other color

@Composable
fun ColorPicker(color: String, modifier: Modifier = Modifier, takes: (String) -> Unit) {
    val look = LocalLook.current
    val start = remember { FloatArray(3).also { android.graphics.Color.colorToHSV(argb(color), it) } }
    var hue by remember { mutableFloatStateOf(start[0]) }
    var strength by remember { mutableFloatStateOf(start[1]) }
    var light by remember { mutableFloatStateOf(start[2]) }
    fun now() = android.graphics.Color.HSVToColor(floatArrayOf(hue, strength, light))
    fun hex() = "#%06X".format(now() and 0xFFFFFF)
    val pure = Ink(
        android.graphics.Color.HSVToColor(floatArrayOf(hue, 1f, 1f)),
    )
    Column(modifier, Arrangement.spacedBy(14.dp)) {
        Pad({ takes(hex()) }, { x, y ->
            strength = x
            light = 1f - y
        }, Modifier.fillMaxWidth().height(168.dp).clip(look.corner(12f))) {
            drawRect(
                Brush.horizontalGradient(
                    listOf(Ink.White, pure),
                ),
            )
            drawRect(
                Brush.verticalGradient(
                    listOf(
                        Ink.Transparent,
                        Ink.Black,
                    ),
                ),
            )
            ring(Offset(strength * size.width, (1f - light) * size.height), now())
        }
        Pad({ takes(hex()) }, { x, _ -> hue = x * 359.9f }, Modifier.fillMaxWidth().height(TOUCH)) {
            val high = 14.dp.toPx()
            val top = (size.height - high) / 2
            drawRoundRect(
                Brush.horizontalGradient(
                    List(7) {
                        Ink(
                            android.graphics.Color.HSVToColor(floatArrayOf(it * 60f % 360f, 1f, 1f)),
                        )
                    },
                ),
                Offset(0f, top),
                Size(size.width, high),
                CornerRadius(high / 2),
            )
            val x = (hue / 360f * size.width).coerceIn(high / 2, size.width - high / 2)
            ring(Offset(x, size.height / 2), android.graphics.Color.HSVToColor(floatArrayOf(hue, 1f, 1f)))
        }
        WritingField("hex", hex(), "", "#D2202E", wrote = takes)
    }
}

private fun argb(color: String) =
    colorOf(color).let { android.graphics.Color.rgb(it.red, it.green, it.blue) }

private fun DrawScope.ring(at: Offset, color: Int) {
    drawCircle(Ink.Black.copy(alpha = 0.35f), 12.5.dp.toPx(), at)
    drawCircle(Ink.White, 11.dp.toPx(), at)
    drawCircle(Ink(color), 8.5.dp.toPx(), at)
}

/** A field that is painted, where a finger chooses a place. */
@Composable
private fun Pad(
    ends: () -> Unit,
    moves: (Float, Float) -> Unit,
    modifier: Modifier,
    draws: DrawScope.() -> Unit,
) {
    val ended by rememberUpdatedState(ends)
    Canvas(
        modifier.pointerInput(Unit) {
            awaitEachGesture {
                fun go(at: Offset) = moves(
                    (at.x / size.width).coerceIn(0f, 1f),
                    (at.y / size.height).coerceIn(0f, 1f),
                )
                val down = awaitFirstDown()
                down.consume()
                go(down.position)
                while (true) {
                    val change = awaitPointerEvent().changes.first()
                    if (!change.pressed) break
                    change.consume()
                    go(change.position)
                }
                ended()
            }
        },
        draws,
    )
}
