// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.IndicationNodeFactory
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.indication
import androidx.compose.foundation.interaction.FocusInteraction
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.PressInteraction
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.node.DelegatableNode
import androidx.compose.ui.node.DrawModifierNode
import androidx.compose.ui.node.invalidateDraw
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.collapse
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.expand
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

/** Nothing that can be pressed is smaller. */
val TOUCH = 48.dp

/** A press is seen as light on what was pressed. The keyboard's place has an edge. */
private data class Glow(val color: Color, val edge: Color) : IndicationNodeFactory {
    override fun create(interactionSource: InteractionSource): DelegatableNode =
        GlowNode(interactionSource, color, edge)
}

private class GlowNode(
    private val source: InteractionSource,
    private val color: Color,
    private val edge: Color,
) : Modifier.Node(), DrawModifierNode {
    private val shown = Animatable(0f)
    private var focused = false

    override fun onAttach() {
        coroutineScope.launch {
            source.interactions.collect { now ->
                when (now) {
                    is PressInteraction.Press -> launch { shown.animateTo(1f, tween(60)) }
                    is PressInteraction.Release, is PressInteraction.Cancel ->
                        launch { shown.animateTo(0f, tween(240)) }
                    is FocusInteraction.Focus -> focused = true
                    is FocusInteraction.Unfocus -> focused = false
                }
                invalidateDraw()
            }
        }
    }

    override fun ContentDrawScope.draw() {
        drawContent()
        if (shown.value > 0f) drawRect(color.copy(alpha = color.alpha * shown.value))
        if (focused) {
            val width = 2.dp.toPx()
            drawRoundRect(
                edge,
                Offset(width / 2, width / 2),
                Size(size.width - width, size.height - width),
                CornerRadius(8.dp.toPx()),
                Stroke(width),
            )
        }
    }
}

@Composable
private fun glow(color: Color = LocalLook.current.pressed): IndicationNodeFactory {
    val edge = LocalLook.current.silver
    return remember(color, edge) { Glow(color, edge) }
}

/** While something covers it, a screen reader neither reads it nor gets to it. */
fun Modifier.under(covered: Boolean): Modifier =
    if (covered) clearAndSetSemantics { } else this

/** What is under it can be pressed, all of it. */
@Composable
fun Modifier.press(
    says: String? = null,
    enabled: Boolean = true,
    role: Role? = Role.Button,
    held: (() -> Unit)? = null,
    /** Whether what belongs to it is open. Nothing where nothing opens. */
    open: Boolean? = null,
    does: () -> Unit,
): Modifier {
    val source = remember { MutableInteractionSource() }
    val pressed = if (held == null) {
        clickable(source, glow(), enabled, says, role, does)
    } else {
        this.heldOrPressed(source, glow(), enabled, says, role, held, does)
    }
    if (open == null) return pressed
    // TalkBack says "expanded" and "collapsed" in its own words.
    return pressed.semantics {
        val turns = {
            does()
            true
        }
        if (open) collapse(action = turns) else expand(action = turns)
    }
}

@Composable
fun Say(
    text: String,
    style: TextStyle = LocalLook.current.row,
    modifier: Modifier = Modifier,
    lines: Int = Int.MAX_VALUE,
) {
    BasicText(text, modifier, style, overflow = TextOverflow.Ellipsis, maxLines = lines)
}

/** A button with words. Its touch area is taller than what is seen of it. */
@Composable
fun PushButton(
    label: String,
    tone: Tone = Tone.Plain,
    icon: String = "",
    about: String = "",
    enabled: Boolean = true,
    modifier: Modifier = Modifier,
    wide: Boolean = false,
    does: () -> Unit,
) {
    val look = LocalLook.current
    val (back, ink) = when (tone) {
        Tone.Main -> look.accent to look.onAccent
        Tone.Plain -> look.raised to look.text
        Tone.Removes -> look.danger.copy(alpha = 0.12f) to look.danger
        Tone.Quiet -> Color.Transparent to look.text2
    }
    val source = remember { MutableInteractionSource() }
    val shape = look.corner(12f)
    Box(
        modifier
            .defaultMinSize(TOUCH, TOUCH)
            .clickable(source, null, enabled, null, Role.Button, does)
            .then(
                if (about.isEmpty()) {
                    Modifier
                } else {
                    Modifier.semantics { contentDescription = about }
                },
            )
            .alpha(if (enabled) 1f else 0.4f),
        Alignment.Center,
        propagateMinConstraints = wide,
    ) {
        Row(
            Modifier
                .defaultMinSize(minHeight = if (wide) TOUCH else 38.dp)
                .clip(shape)
                .background(back)
                .then(
                    if (tone == Tone.Plain) Modifier.border(1.dp, look.line, shape) else Modifier,
                )
                .indication(source, glow())
                .padding(horizontal = if (tone == Tone.Quiet) 10.dp else 16.dp, vertical = 8.dp),
            Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
            Alignment.CenterVertically,
        ) {
            if (icon.isNotEmpty()) Icon(icon, ink, 17.dp)
            Say(label, look.type(15f, ink, 500), lines = 2)
        }
    }
}

/** A button that is only an icon. What it does is read out. */
@Composable
fun IconButton(
    icon: String,
    says: String,
    modifier: Modifier = Modifier,
    color: Color = LocalLook.current.text2,
    back: Color = Color.Transparent,
    size: Dp = 20.dp,
    seen: Dp = 40.dp,
    enabled: Boolean = true,
    does: () -> Unit,
) {
    val source = remember { MutableInteractionSource() }
    Box(
        modifier
            .size(TOUCH)
            .clickable(source, null, enabled, null, Role.Button, does)
            .semantics { contentDescription = says }
            .alpha(if (enabled) 1f else 0.4f),
        Alignment.Center,
    ) {
        Box(
            Modifier
                .size(seen)
                .clip(CircleShape)
                .background(back)
                .indication(source, glow()),
            Alignment.Center,
        ) { Icon(icon, color, size) }
    }
}

/** The button of a row, as words or as an icon. */
@Composable
fun PressButton(press: Press, modifier: Modifier = Modifier, does: () -> Unit) {
    if (press.icon.isNotEmpty()) {
        val look = LocalLook.current
        val color = if (press.tone == Tone.Removes) look.danger else look.text3
        IconButton(press.icon, press.about.ifEmpty { press.label }, modifier, color, does = does)
    } else {
        PushButton(press.label, press.tone, about = press.about, modifier = modifier, does = does)
    }
}

/** The switch itself. The row around it is what is pressed. */
@Composable
fun SwitchKnob(on: Boolean) {
    val look = LocalLook.current
    val at by animateDpAsState(if (on) 20.dp else 0.dp, tween(if (look.calm) 0 else 160), label = "")
    Box(
        Modifier
            .size(46.dp, 26.dp)
            .clip(CircleShape)
            .background(if (on) look.silver else look.raised)
            .border(1.dp, if (on) Color.Transparent else look.strongLine, CircleShape)
            .padding(3.dp),
    ) {
        Box(
            Modifier
                .offset(x = at)
                .size(20.dp)
                .clip(CircleShape)
                .background(if (on) look.canvas else look.text3),
        )
    }
}

/** Something goes on. It is the only thing that turns. */
@Composable
fun Turning(size: Dp = 18.dp, color: Color = LocalLook.current.accentInk) {
    val look = LocalLook.current
    if (look.calm) {
        Ring(700, size, color)
        return
    }
    val turn by rememberInfiniteTransition(label = "").animateFloat(
        0f,
        360f,
        infiniteRepeatable(tween(1000, easing = LinearEasing), RepeatMode.Restart),
        label = "",
    )
    Arc(size, color, turn - 90f, 100f)
}

/** How full something is, in thousandths. */
@Composable
fun Ring(part: Int, size: Dp = 20.dp, color: Color = LocalLook.current.silver) {
    Arc(size, color, -90f, 360f * part.coerceIn(0, 1000) / 1000f)
}

@Composable
private fun Arc(size: Dp, color: Color, from: Float, sweep: Float) {
    val track = LocalLook.current.text3.copy(alpha = 0.28f)
    Canvas(Modifier.size(size).clearAndSetSemantics {}) {
        val width = this.size.minDimension * 0.13f
        // Track and arc share one circle, so the arc lies in the middle of the track.
        val place = Offset(width / 2, width / 2)
        val inner = Size(this.size.width - width, this.size.height - width)
        drawArc(track, 0f, 360f, false, place, inner, style = Stroke(width))
        if (sweep > 0f) {
            drawArc(color, from, sweep, false, place, inner, style = Stroke(width, cap = StrokeCap.Round))
        }
    }
}

/** A line of light and shadow between rows. */
@Composable
fun Rule(modifier: Modifier = Modifier) {
    val look = LocalLook.current
    Canvas(modifier.size(Dp.Unspecified, 1.dp)) { drawRect(look.line) }
}

/** A small mark that says something waits. */
@Composable
fun Spot(color: Color, modifier: Modifier = Modifier) {
    Box(modifier.size(8.dp).clip(CircleShape).background(color))
}

/** A line with buttons at its end. They go under it when there is no room for both. */
@Composable
fun WithActs(modifier: Modifier, line: @Composable () -> Unit, acts: @Composable () -> Unit) {
    Layout(listOf(line, acts), modifier) { (lines, buttons), limits ->
        val loose = limits.copy(minWidth = 0, minHeight = 0)
        val gap = 8.dp.roundToPx()
        val pressed = buttons.map { it.measure(loose) }
        val taken = pressed.sumOf { it.width } + gap * (pressed.size - 1).coerceAtLeast(0)
        val needs = lines.first().maxIntrinsicWidth(Constraints.Infinity)
        val beside = needs + taken <= limits.maxWidth
        val room = if (beside) limits.maxWidth - taken else limits.maxWidth
        val said = lines.first().measure(loose.copy(maxWidth = room))
        val tall = pressed.maxOfOrNull { it.height } ?: 0
        val inner = if (beside) maxOf(said.height, tall) else said.height + tall + gap
        val height = maxOf(limits.minHeight, inner)
        layout(limits.maxWidth, height) {
            said.placeRelative(0, if (beside) (height - said.height) / 2 else 0)
            var at = limits.maxWidth - taken
            for (one in pressed) {
                val top = if (beside) (height - one.height) / 2 else said.height
                one.placeRelative(at.coerceAtLeast(0), top)
                at += one.width + gap
            }
        }
    }
}
