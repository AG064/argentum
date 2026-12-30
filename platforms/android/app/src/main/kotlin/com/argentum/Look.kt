// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.text.PlatformTextStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.json.JSONObject

/** Reads `#RRGGBB` and `#RRGGBBAA`. */
fun colorOf(text: String): Color {
    val digits = text.removePrefix("#").toLongOrNull(16) ?: return Color.Unspecified
    return when (text.length) {
        7 -> Color(0xFF000000 or digits)
        9 -> Color((digits and 0xFF shl 24) or (digits shr 8))
        else -> Color.Unspecified
    }
}

/** The colors, sizes and materials of the theme that was chosen. */
@Immutable
class Look(
    private val colors: Map<String, Color>,
    val light: Boolean,
    /** Light behind everything, in four places. */
    val fields: List<Color>,
    val material: Material,
    val apart: Boolean,
    val font: Float,
    val corners: Float,
    private val density: Float,
    val bubbles: Boolean,
    /** Nothing moves that does not have to. */
    val calm: Boolean,
) {
    enum class Material { Solid, Frosted, Glass }

    private fun color(name: String) = colors[name] ?: Color.Gray

    /** A color the core names, such as that of a part of a whole. */
    fun named(name: String): Color = colors[name] ?: text3

    val canvas = color("canvas")
    val sidebar = color("sidebar")
    val surface = color("surface")
    val raised = color("raised")
    val overlay = color("overlay")
    val code = color("code-bg")
    val pressed = color("pressed")
    val hover = color("hover")
    val line = color("border")
    val strongLine = color("border-strong")
    val text = color("text")
    val text2 = color("text-2")
    val text3 = color("text-3")
    val silver = color("silver")
    val accent = color("accent")
    val onAccent = color("accent-text")
    val accentInk = color("accent-ink")
    val ok = color("ok")
    val warn = color("warn")
    val danger = color("danger")
    val added = color("diff-add-text")
    val addedBack = color("diff-add-bg")
    val removed = color("diff-del-text")
    val removedBack = color("diff-del-bg")

    val isGlass get() = material == Material.Glass

    /** Something else than one color is behind the panels. */
    val seesThrough get() = isGlass || fields.isNotEmpty()

    /** What is chosen or marked. Not red: red is for what runs or goes away. */
    val chosen = silver.copy(alpha = if (light) 0.24f else 0.16f)

    fun type(
        size: Float,
        color: Color = text,
        weight: Int = 400,
        height: Float = 1.42f,
        mono: Boolean = false,
    ) = TextStyle(
        color = color,
        fontSize = (size * font).sp,
        fontWeight = FontWeight(weight),
        fontFamily = if (mono) FontFamily.Monospace else FontFamily.Default,
        lineHeight = (size * font * height).sp,
        platformStyle = PlatformTextStyle(includeFontPadding = false),
        lineHeightStyle = LineHeightStyle(
            LineHeightStyle.Alignment.Center,
            LineHeightStyle.Trim.None,
        ),
    )

    val body = type(16f, height = 1.5f)
    val row = type(16f, height = 1.35f)
    val note = type(14f, text3, height = 1.4f)
    val small = type(13f, text3, height = 1.35f)
    val mono = type(13.5f, height = 1.5f, mono = true)

    fun round(radius: Float): Dp = (radius * corners).dp

    fun corner(radius: Float) = RoundedCornerShape(round(radius))

    fun space(space: Float): Dp = (space * density).dp

    /** Lit from above, like a sheet of metal under a lamp. */
    fun lit(color: Color): Brush {
        val top = lerp(color.copy(alpha = 1f), Color.White, if (light) 0.12f else 0.03f)
        return Brush.verticalGradient(listOf(top.copy(alpha = color.alpha), color))
    }

    /** A panel that lies on the page. What is behind the page shows through it. */
    val panel: Brush = lit(if (seesThrough) surface.copy(alpha = if (light) 0.62f else 0.5f) else surface)

    companion object {
        /** Until the core has said which theme was chosen. */
        val FIRST = Look(
            mapOf(
                "canvas" to Color(0xFF0B0B0D),
                "sidebar" to Color(0xFF111114),
                "surface" to Color(0xFF151518),
                "raised" to Color(0xFF1E1E22),
                "overlay" to Color(0xFF1A1A1E),
                "text" to Color(0xFFF5F5F6),
                "text-2" to Color(0xFFC4C4CA),
                "text-3" to Color(0xFF9B9BA3),
                "border" to Color(0x17FFFFFF),
                "silver" to Color(0xFFD6D6D8),
            ),
            light = false,
            fields = emptyList(),
            material = Material.Solid,
            apart = false,
            font = 1f,
            corners = 1f,
            density = 1f,
            bubbles = true,
            calm = false,
        )

        fun of(json: JSONObject): Look {
            val colors = json.getJSONObject("colors")
            return Look(
                colors.keys().asSequence().associateWith { colorOf(colors.getString(it)) },
                json.flag("light"),
                json.optJSONArray("fields").words().map(::colorOf),
                when (json.word("material")) {
                    "glass" -> Material.Glass
                    "frosted" -> Material.Frosted
                    else -> Material.Solid
                },
                json.flag("apart"),
                json.getInt("font") / 100f,
                json.getInt("round") / 100f,
                json.getInt("space") / 100f,
                json.flag("bubbles"),
                json.flag("calm"),
            )
        }
    }
}

/** The colors of approvals. They come from the core alone, and no theme changes them. */
@Immutable
class Trust(
    val surface: Color,
    val line: Color,
    val text: Color,
    val text2: Color,
    val code: Color,
    val yes: Color,
    val yesText: Color,
    val other: Color,
    val mark: Color,
    val added: Color,
    val addedBack: Color,
    val removed: Color,
    val removedBack: Color,
) {
    companion object {
        val FIRST = Trust(
            surface = Color(0xFF1C1C21),
            line = Color(0x33FFFFFF),
            text = Color(0xFFF5F5F6),
            text2 = Color(0xFFC4C4CA),
            code = Color(0xFF0C0C0E),
            yes = Color(0xFFE8E8EA),
            yesText = Color(0xFF0B0B0D),
            other = Color(0xFF2C2C33),
            mark = Color(0xFFD9B36A),
            added = Color(0xFF93D5A8),
            addedBack = Color(0x1C93D5A8),
            removed = Color(0xFFF0A3A0),
            removedBack = Color(0x1CF0A3A0),
        )

        fun of(json: JSONObject): Trust {
            fun color(name: String) = colorOf(json.getString(name))
            return Trust(
                color("surface"),
                color("line"),
                color("text"),
                color("text-2"),
                color("code"),
                color("yes"),
                color("yes-text"),
                color("other"),
                color("mark"),
                color("added"),
                color("added-back"),
                color("removed"),
                color("removed-back"),
            )
        }
    }
}

val LocalLook = staticCompositionLocalOf { Look.FIRST }
