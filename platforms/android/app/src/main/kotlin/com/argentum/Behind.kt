// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum

import android.os.Build
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.IndicationNodeFactory
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.BlurEffect
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.TileMode
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.layer.GraphicsLayer
import androidx.compose.ui.graphics.layer.drawLayer
import androidx.compose.ui.graphics.rememberGraphicsLayer
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp

/**
 * What lies behind a panel that can be seen through. Android blurs since version 12;
 * before that, and for themes of one color, panels are nearly solid.
 */
class Behind(val layer: GraphicsLayer) {
    var at by mutableStateOf(Offset.Zero)
}

fun blurs(look: Look) =
    look.material != Look.Material.Solid && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S

@Composable
fun rememberBehind(): Behind {
    val layer = rememberGraphicsLayer()
    return remember(layer) { Behind(layer) }
}

/** Keeps a drawing of this, so that glass over it can show it. */
fun Modifier.isBehind(behind: Behind, look: Look): Modifier =
    if (!blurs(look)) {
        this
    } else {
        onPlaced { behind.at = it.positionInRoot() }.drawWithContent {
            behind.layer.record { this@drawWithContent.drawContent() }
            drawLayer(behind.layer)
        }
    }

/**
 * A panel that floats over the chat. `watches` reads what moves behind it, so that it is
 * drawn anew together with that.
 */
@Composable
fun Modifier.floats(
    behind: Behind,
    shape: Shape,
    color: Color,
    watches: () -> Unit,
): Modifier {
    val look = LocalLook.current
    if (!blurs(look)) {
        return clip(shape).background(look.lit(color)).border(1.dp, look.strongLine, shape)
    }
    val blurred = rememberGraphicsLayer()
    var at by remember { mutableStateOf(Offset.Zero) }
    val glass = look.isGlass
    val tint = color.copy(alpha = if (glass) 0.44f else 0.76f)
    val rim = Brush.verticalGradient(
        listOf(
            Color.White.copy(alpha = if (look.light) 0.8f else 0.26f),
            Color.White.copy(alpha = if (look.light) 0.3f else 0.07f),
        ),
    )
    return onPlaced { at = it.positionInRoot() }
        .clip(shape)
        .drawBehind {
            watches()
            blurred.renderEffect = (if (glass) 14.dp else 24.dp).toPx().let {
                BlurEffect(it, it, TileMode.Clamp)
            }
            blurred.record {
                drawRect(look.canvas)
                translate(behind.at.x - at.x, behind.at.y - at.y) { drawLayer(behind.layer) }
            }
            drawLayer(blurred)
            drawRect(tint)
        }
        .border(1.dp, rim, shape)
}

@OptIn(ExperimentalFoundationApi::class)
internal fun Modifier.heldOrPressed(
    source: MutableInteractionSource,
    glow: IndicationNodeFactory,
    enabled: Boolean,
    says: String?,
    role: Role?,
    held: () -> Unit,
    does: () -> Unit,
): Modifier = combinedClickable(source, glow, enabled, says, role, null, held, null, does)
