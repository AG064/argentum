// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum

import android.content.Context
import android.graphics.BitmapFactory
import android.util.Log
import android.util.Xml
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.paint
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathNode
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import org.xmlpull.v1.XmlPullParser

/**
 * The icons of the window, read from the same drawings. Only what those drawings use is
 * understood: paths, circles, ellipses, lines and rectangles on a field of 24 by 24.
 */
object Drawings {
    private const val FIELD = 24f
    private val read = HashMap<String, ImageVector?>()

    fun of(context: Context, name: String): ImageVector? = read.getOrPut(name) {
        val folder = if (name.startsWith("brand-")) "brands" else "icons"
        try {
            context.assets.open("$folder/${name.removePrefix("brand-")}.svg").use {
                val parser = Xml.newPullParser()
                parser.setInput(it, "utf-8")
                draw(name, parser)
            }
        } catch (error: Exception) {
            Log.w("argentum", "No icon $name: ${error.javaClass.simpleName}")
            null
        }
    }

    private fun draw(name: String, parser: XmlPullParser): ImageVector {
        val drawing = ImageVector.Builder(name, FIELD.dp, FIELD.dp, FIELD, FIELD)
        var stroke: Float? = null
        var filled = true
        var evenOdd = false
        while (parser.next() != XmlPullParser.END_DOCUMENT) {
            if (parser.eventType != XmlPullParser.START_TAG) continue
            fun word(name: String): String? = parser.getAttributeValue(null, name)
            fun number(name: String) = word(name)?.toFloatOrNull() ?: 0f
            if (parser.name == "svg") {
                stroke = word("stroke-width")?.toFloatOrNull().takeIf { word("stroke") != null }
                filled = word("fill") != "none"
                evenOdd = word("fill-rule") == "evenodd"
                continue
            }
            val nodes = when (parser.name) {
                "path" -> PathParser().parsePathString(spaced(word("d").orEmpty())).toNodes()
                "circle" -> oval(number("cx"), number("cy"), number("r"), number("r"))
                "ellipse" -> oval(number("cx"), number("cy"), number("rx"), number("ry"))
                "line" -> listOf(
                    PathNode.MoveTo(number("x1"), number("y1")),
                    PathNode.LineTo(number("x2"), number("y2")),
                )
                "rect" -> box(
                    number("x"),
                    number("y"),
                    number("width"),
                    number("height"),
                    word("rx")?.toFloatOrNull() ?: number("ry"),
                )
                else -> continue
            }
            val ink = SolidColor(Color.Black)
            val fills = word("fill")?.let { it != "none" } ?: filled
            drawing.addPath(
                nodes,
                pathFillType = when (word("fill-rule")) {
                    "evenodd" -> PathFillType.EvenOdd
                    null -> if (evenOdd) PathFillType.EvenOdd else PathFillType.NonZero
                    else -> PathFillType.NonZero
                },
                fill = ink.takeIf { fills },
                fillAlpha = word("fill-opacity")?.toFloatOrNull() ?: 1f,
                stroke = ink.takeIf { stroke != null },
                strokeLineWidth = stroke ?: 0f,
                strokeLineCap = StrokeCap.Round,
                strokeLineJoin = StrokeJoin.Round,
            )
        }
        return drawing.build()
    }

    /**
     * The numbers of a path with a space after each. The two flags of an arc are one digit
     * each and may stand together with what follows, as in `a5 5 0 01-2 1`. The parser of
     * Compose reads that as one number and bends everything after it.
     */
    internal fun spaced(path: String): String {
        val out = StringBuilder(path.length + path.length / 4)
        var arc = false
        var count = 0
        var at = 0
        while (at < path.length) {
            val here = path[at]
            if (here.isLetter()) {
                arc = here == 'a' || here == 'A'
                count = 0
                out.append(here)
                at += 1
                continue
            }
            if (here.isWhitespace() || here == ',') {
                at += 1
                continue
            }
            val flag = arc && count % 7 in 3..4
            val end = if (flag) at + 1 else NUMBER.find(path, at)?.range?.last?.plus(1) ?: at + 1
            out.append(path, at, end).append(' ')
            count += 1
            at = end
        }
        return out.toString()
    }

    private val NUMBER = Regex("""[+-]?(\d+\.?\d*|\.\d+)([eE][+-]?\d+)?""")

    private fun oval(x: Float, y: Float, rx: Float, ry: Float) = listOf(
        PathNode.MoveTo(x - rx, y),
        PathNode.RelativeArcTo(rx, ry, 0f, isMoreThanHalf = true, isPositiveArc = true, 2 * rx, 0f),
        PathNode.RelativeArcTo(rx, ry, 0f, isMoreThanHalf = true, isPositiveArc = true, -2 * rx, 0f),
        PathNode.Close,
    )

    private fun box(x: Float, y: Float, w: Float, h: Float, round: Float): List<PathNode> {
        fun turn(dx: Float, dy: Float) =
            PathNode.RelativeArcTo(round, round, 0f, isMoreThanHalf = false, isPositiveArc = true, dx, dy)
        return listOf(
            PathNode.MoveTo(x + round, y),
            PathNode.RelativeHorizontalTo(w - 2 * round),
            turn(round, round),
            PathNode.RelativeVerticalTo(h - 2 * round),
            turn(-round, round),
            PathNode.RelativeHorizontalTo(2 * round - w),
            turn(-round, -round),
            PathNode.RelativeVerticalTo(2 * round - h),
            turn(round, -round),
            PathNode.Close,
        )
    }
}

/** An icon. It is read out only when it says something the words beside it do not. */
@Composable
fun Icon(
    name: String,
    color: Color = LocalLook.current.text2,
    size: Dp = 20.dp,
    says: String = "",
    modifier: Modifier = Modifier,
) {
    val spoken = if (says.isEmpty()) modifier else modifier.semantics { contentDescription = says }
    if (name.length in 1..2 && !name[0].isLowerCase()) {
        // Two letters stand for a provider without a mark.
        Box(spoken.size(size), Alignment.Center) {
            BasicText(
                name,
                style = LocalLook.current.type(size.value * 0.52f, color, 600)
                    .copy(textAlign = TextAlign.Center),
                maxLines = 1,
            )
        }
        return
    }
    when (name) {
        "logo" -> {
            Logo(size, spoken)
            return
        }
        // The step at work. Red is for what runs.
        "dot-here" -> {
            Box(spoken.size(size), Alignment.Center) { Spot(LocalLook.current.accent) }
            return
        }
    }
    val context = LocalContext.current
    val drawing = remember(name) { Drawings.of(context, name) }
    if (drawing == null) {
        Box(spoken.size(size))
        return
    }
    Box(
        spoken
            .size(size)
            .paint(rememberVectorPainter(drawing), colorFilter = ColorFilter.tint(color)),
    )
}

/** The mark of a provider or a maker, or an icon where it has none. */
@Composable
fun Mark(mark: String, icon: String, color: Color, size: Dp = 20.dp) {
    val context = LocalContext.current
    val has = remember(mark) { mark.isNotEmpty() && Drawings.of(context, "brand-$mark") != null }
    if (has) Icon("brand-$mark", color, size) else if (icon.isNotEmpty()) Icon(icon, color, size)
}

@Composable
fun Logo(size: Dp, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val logo = remember {
        context.assets.open("logo.png").use { BitmapFactory.decodeStream(it).asImageBitmap() }
    }
    Image(logo, null, modifier.size(size), filterQuality = FilterQuality.High)
}
