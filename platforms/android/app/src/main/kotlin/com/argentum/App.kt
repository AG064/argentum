// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

/** From this width on, the list of chats stays beside the chat. */
private val WIDE = 840.dp

/** All of it: the chat, what lies beside it and what lies over it. */
@Composable
fun App() {
    val look = Screen.look
    CompositionLocalProvider(LocalLook provides look) {
        BoxWithConstraints(Modifier.fillMaxSize().background(look.canvas).fields(look)) {
            if (!Screen.ready) return@BoxWithConstraints
            val wide = maxWidth >= WIDE
            val edges = WindowInsets.safeDrawing.union(WindowInsets.ime).asPaddingValues()
            Row(Modifier.under(Screen.sheet != null || Screen.asks != null)) {
                if (wide) {
                    Box(Modifier.width(300.dp).background(look.side())) { SideView(edges) {} }
                }
                Box(Modifier.weight(1f)) {
                    if (wide) Front(edges, null) else Drawered(edges, this@BoxWithConstraints.maxWidth)
                }
            }
            Sheets(edges)
            Questions()
            StrayKeyboard()
        }
    }
}

/**
 * Puts away a keyboard that has nothing to write in. On a slow phone it comes up only after
 * its field is gone, would stay over the next pages, and take the first Back for itself.
 */
@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
private fun StrayKeyboard() {
    if (!WindowInsets.isImeVisible) return
    val view = LocalView.current
    val keyboard = LocalSoftwareKeyboardController.current
    LaunchedEffect(Screen.page?.name, Screen.sheet?.name) {
        // Between two fields there is a moment without one.
        delay(300)
        if (!view.onCheckIsTextEditor()) keyboard?.hide()
    }
}

private fun Look.side() = if (seesThrough) sidebar.copy(alpha = 0.55f) else sidebar

/** Light behind everything, in the four corners. */
private fun Modifier.fields(look: Look): Modifier =
    if (look.fields.size < 4) this else drawBehind { lights(look.fields) }

/** Where each light is, and how far it reaches. */
private val LIGHTS = listOf(
    Rect(0.02f, 0.1f, 1.0f, 0f),
    Rect(1.0f, 0.02f, 1.0f, 0f),
    Rect(0.0f, 0.9f, 1.05f, 0f),
    Rect(0.95f, 0.98f, 1.15f, 0f),
)

internal fun DrawScope.lights(fields: List<Color>) {
    LIGHTS.zip(fields).forEach { (at, color) ->
        val far = size.width * at.right
        val middle = Offset(size.width * at.left, size.height * at.top)
        drawRect(
            Brush.radialGradient(
                0f to color,
                0.45f to color.copy(alpha = color.alpha * 0.55f),
                1f to color.copy(alpha = 0f),
                center = middle,
                radius = far,
            ),
        )
    }
}

/** The list of chats under a finger that moves in from the side. */
@Composable
private fun Drawered(edges: PaddingValues, width: Dp) {
    val look = LocalLook.current
    val focus = LocalFocusManager.current
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current
    val panel = minOf(width * 0.86f, 340.dp)
    val far = with(density) { panel.toPx() }
    // 0 is closed and 1 open.
    val open = remember { Animatable(0f) }
    fun go(to: Float) = scope.launch {
        if (to > 0f) focus.clearFocus()
        open.animateTo(to, tween(if (look.calm) 0 else 230))
    }
    val moves = rememberDraggableState { by ->
        scope.launch { open.snapTo((open.value + by / far).coerceIn(0f, 1f)) }
    }
    val drags = Modifier.draggable(
        moves,
        Orientation.Horizontal,
        enabled = Screen.page == null || open.value > 0f,
        onDragStopped = { speed ->
            go(if (speed > 600 || (speed > -600 && open.value > 0.5f)) 1f else 0f)
        },
    )
    // A page that was opened from the list takes its place.
    val covered = Screen.page != null
    LaunchedEffect(covered) { if (covered && open.value > 0f) go(0f) }
    Box(Modifier.fillMaxSize().then(drags)) {
        Box(Modifier.fillMaxSize().under(open.value > 0f)) {
            Front(edges) { go(1f) }
        }
        if (open.value > 0f) {
            // What lies over the list goes first, and so does a page it is just making room for.
            BackHandler(!covered && Screen.sheet == null && Screen.asks == null) { go(0f) }
            Scrim(open.value) { go(0f) }
            Box(
                Modifier
                    .offset { IntOffset(((open.value - 1f) * far).roundToInt(), 0) }
                    .width(panel)
                    .background(look.sidebar)
                    // Nothing behind it is pressed through it.
                    .pointerInput(Unit) { detectTapGestures { } },
            ) { SideView(edges) { go(0f) } }
        }
    }
}

@Composable
private fun Scrim(shown: Float, closes: () -> Unit) {
    val says = Screen.say("close")
    Box(
        Modifier
            .fillMaxSize()
            .background(Color.Black.copy(alpha = 0.55f * shown))
            .pointerInput(Unit) { detectTapGestures { closes() } }
            .semantics {
                contentDescription = says
                onClick {
                    closes()
                    true
                }
            },
    )
}

/** The chat, and the pages that come over it. */
@Composable
private fun Front(edges: PaddingValues, menu: (() -> Unit)?) {
    val look = LocalLook.current
    val page = Screen.page
    val depth = Screen.depth
    val focus = LocalFocusManager.current
    BackHandler(page != null || Screen.sheet != null || Screen.asks != null) { Core.back() }
    // What comes over the chat takes its place, and the keyboard belongs to the chat.
    LaunchedEffect(page?.name, depth, Screen.sheet?.name, Screen.asks?.id) {
        if (page != null || Screen.sheet != null || Screen.asks != null) focus.clearFocus()
    }
    Talk(edges, menu)
    // The last page is still drawn while it leaves.
    AnimatedContent(
        page?.let { Pair(depth, it) },
        Modifier.fillMaxSize(),
        transitionSpec = {
            val deeper = (targetState?.first ?: 0) >= (initialState?.first ?: 0)
            when {
                look.calm -> EnterTransition.None togetherWith ExitTransition.None
                deeper -> slideInHorizontally(tween(240)) { it / 5 } + fadeIn(tween(180)) togetherWith
                    fadeOut(tween(120))
                else -> fadeIn(tween(180)) togetherWith
                    slideOutHorizontally(tween(220)) { it / 5 } + fadeOut(tween(160))
            }
        },
        contentKey = { it?.let { (depth, page) -> "$depth:${page.name}" } },
        label = "",
    ) { shown ->
        if (shown == null) return@AnimatedContent
        Box(
            Modifier
                .fillMaxSize()
                .background(look.canvas)
                .fields(look)
                .pointerInput(Unit) { detectTapGestures { } },
        ) {
            // The first start has its way back at the lower edge.
            PageView(shown.second, edges, back = shown.second.step == null)
        }
    }
    Toasts(edges)
}

/** The conversation with its head and the message box, which the chat runs under. */
@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
private fun Talk(edges: PaddingValues, menu: (() -> Unit)?) {
    val look = LocalLook.current
    val head = Screen.head
    val behind = rememberBehind()
    val density = LocalDensity.current
    var dockHeight by remember { mutableIntStateOf(0) }
    val below = with(density) { dockHeight.toDp() }
    val top = edges.calculateTopPadding() + 52.dp
    val bottom = edges.calculateBottomPadding()
    Box(Modifier.fillMaxSize().under(Screen.page != null)) {
        Box(Modifier.fillMaxSize().isBehind(behind, look)) {
            if (blurs(look)) Box(Modifier.fillMaxSize().background(look.canvas).fields(look))
            when {
                head.closed != null -> Closed(head.closed)
                head.home -> Box(
                    Modifier.fillMaxSize().padding(top = top, bottom = below),
                    Alignment.Center,
                ) { Home() }
                head.loading && Screen.chat.isEmpty() ->
                    Box(Modifier.fillMaxSize(), Alignment.Center) { Turning(24.dp) }
                else -> Box(Modifier.fades(look, top, below)) {
                    ChatList(PaddingValues(top = top + 8.dp, bottom = below + 14.dp))
                }
            }
        }
        Melt(look, top + 14.dp, Modifier.align(Alignment.TopCenter), up = true)
        TopRow(edges, menu)
        Melt(look, below + 18.dp, Modifier.align(Alignment.BottomCenter), up = false)
        if (head.closed == null) {
            Box(
                Modifier
                    .align(Alignment.BottomCenter)
                    .onSizeChanged { dockHeight = it.height }
                    .padding(bottom = bottom),
            ) {
                Dock(behind, WindowInsets.isImeVisible)
                if (!head.home && !Screen.scroll.isAtEnd) {
                    ToEnd(behind, Modifier.align(Alignment.TopEnd).offset(x = (-10).dp, y = (-54).dp))
                }
            }
        }
    }
}

@Composable
private fun ToEnd(behind: Behind, modifier: Modifier) {
    val look = LocalLook.current
    Box(modifier.floats(behind, look.corner(24f), look.overlay) { }) {
        IconButton("arrow-down", Screen.say("to-end"), size = 19.dp, seen = 44.dp) {
            Screen.scroll.toEnd()
        }
    }
}

/** Where the chat runs out of sight. Glass has no colour of its own to run into. */
@Composable
private fun Melt(look: Look, height: Dp, modifier: Modifier, up: Boolean) {
    if (look.seesThrough) return
    val solid = look.canvas
    val clear = solid.copy(alpha = 0f)
    val stops = if (up) {
        arrayOf(0f to solid, 0.72f to solid, 1f to clear)
    } else {
        arrayOf(0f to clear, 0.3f to solid, 1f to solid)
    }
    Box(modifier.fillMaxWidth().height(height).drawBehind { drawRect(Brush.verticalGradient(*stops)) })
}

/** On glass the chat itself fades: under the title, and halfway behind the message box. */
private fun Modifier.fades(look: Look, top: Dp, below: Dp): Modifier {
    if (!look.seesThrough) return this
    return graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }.drawWithContent {
        drawContent()
        val start = size.height - below.toPx()
        val stops = arrayOf(
            0f to Color.Transparent,
            (top - 14.dp).toPx() / size.height to Color.Transparent,
            (top + 10.dp).toPx() / size.height to Color.Black,
            start / size.height to Color.Black,
            (start + below.toPx() * 0.6f) / size.height to Color.Transparent,
            1f to Color.Transparent,
        )
        drawRect(Brush.verticalGradient(*stops), blendMode = BlendMode.DstIn)
    }
}

@Composable
private fun TopRow(edges: PaddingValues, menu: (() -> Unit)?) {
    val look = LocalLook.current
    val head = Screen.head
    Row(
        Modifier
            .fillMaxWidth()
            .padding(top = edges.calculateTopPadding())
            .height(52.dp)
            .padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (menu != null) {
            Box {
                IconButton("panel-left", Screen.say("menu"), size = 21.dp, does = menu)
                if (head.waits) {
                    Spot(look.warn, Modifier.align(Alignment.TopEnd).offset((-10).dp, 10.dp))
                }
            }
        }
        val opens = if (head.menu) {
            Modifier
                .clip(look.corner(10f))
                .press { Core.act("show", "what" to "menu") }
        } else {
            Modifier
        }
        Box(Modifier.weight(1f)) {
            Row(
                opens.heightIn(min = TOUCH).padding(horizontal = 8.dp),
                Arrangement.spacedBy(6.dp),
                Alignment.CenterVertically,
            ) {
                Say(head.title, look.type(16.5f, weight = 600), Modifier.weight(1f, false), 1)
                if (head.menu) Icon("chevron-down", look.text3, 16.dp)
            }
        }
        if (head.closed == null) {
            IconButton("panel-right", Screen.say("panel"), size = 21.dp) {
                Core.act("show", "what" to "panel")
            }
            if (!head.home) {
                IconButton("square-pen", Screen.say("new-chat"), size = 20.dp) {
                    Core.act("show", "what" to "new")
                }
            }
        }
    }
}

/** The project is being opened, or could not be. */
@Composable
private fun Closed(why: String) {
    val look = LocalLook.current
    Box(Modifier.fillMaxSize().padding(24.dp), Alignment.Center) {
        if (why.isEmpty()) {
            Turning(24.dp)
            return@Box
        }
        androidx.compose.foundation.layout.Column(
            Modifier.widthIn(max = 420.dp),
            Arrangement.spacedBy(16.dp),
            Alignment.CenterHorizontally,
        ) {
            Icon("triangle-alert", look.danger, 28.dp)
            Say(
                why,
                look.type(16f).copy(textAlign = androidx.compose.ui.text.style.TextAlign.Center),
            )
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                PushButton(Screen.say("projects")) { Core.act("show", "what" to "projects") }
                PushButton(Screen.say("again"), Tone.Main) { Core.act("show", "what" to "again") }
            }
        }
    }
}

/** A list from below. It goes with a finger that moves down. */
@Composable
private fun Sheets(edges: PaddingValues) {
    val look = LocalLook.current
    val page = Screen.sheet
    // What was shown stays while it leaves.
    var last by remember { mutableStateOf(page) }
    if (page != null) last = page
    AnimatedVisibility(
        page != null,
        enter = if (look.calm) EnterTransition.None else fadeIn(tween(160)),
        exit = if (look.calm) ExitTransition.None else fadeOut(tween(180)),
        label = "",
    ) {
        Box(Modifier.fillMaxSize().under(Screen.asks != null)) {
            Scrim(1f) { Core.act("close-sheet") }
            val shown = last ?: return@Box
            var down by remember(shown.name) { mutableFloatStateOf(0f) }
            var height by remember { mutableIntStateOf(1) }
            fun leaves(speed: Float) {
                if (down > height * 0.35f || speed > 1400) Core.act("close-sheet") else down = 0f
            }
            val list = key(shown.name) { rememberLazyListState() }
            val pulls = remember(shown.name) {
                object : NestedScrollConnection {
                    override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
                        if (down <= 0f || available.y >= 0) return Offset.Zero
                        val back = maxOf(available.y, -down)
                        down += back
                        return Offset(0f, back)
                    }

                    override fun onPostScroll(
                        consumed: Offset,
                        available: Offset,
                        source: NestedScrollSource,
                    ): Offset {
                        if (available.y <= 0 || source != NestedScrollSource.UserInput) {
                            return Offset.Zero
                        }
                        down += available.y
                        return available.copy(x = 0f)
                    }

                    override suspend fun onPreFling(available: Velocity): Velocity {
                        if (down <= 0f) return Velocity.Zero
                        leaves(available.y)
                        return available
                    }
                }
            }
            Box(
                Modifier
                    .align(Alignment.BottomCenter)
                    .animateEnterExit(
                        slideInVertically(tween(240)) { it / 3 },
                        slideOutVertically(tween(180)) { it / 3 },
                    )
                    .padding(top = edges.calculateTopPadding() + 28.dp)
                    .widthIn(max = 640.dp)
                    .fillMaxWidth()
                    .onSizeChanged { height = it.height.coerceAtLeast(1) }
                    .graphicsLayer { translationY = down }
                    .clip(
                        RoundedCornerShape(topStart = look.round(24f), topEnd = look.round(24f)),
                    )
                    .background(if (shown.trust) Screen.trust.surface else look.overlay)
                    .pointerInput(Unit) { detectTapGestures { } }
                    .draggable(
                        rememberDraggableState { down = (down + it).coerceAtLeast(0f) },
                        Orientation.Vertical,
                        onDragStopped = { leaves(it) },
                    )
                    .nestedScroll(pulls)
                    .padding(bottom = edges.calculateBottomPadding()),
            ) { SheetView(shown, list) }
        }
    }
}

@Composable
private fun Questions() {
    val asked = Screen.asks ?: return
    Box(
        Modifier
            .fillMaxSize()
            .background(Color.Black.copy(alpha = 0.62f))
            .pointerInput(Unit) { detectTapGestures { } },
        Alignment.Center,
    ) { key(asked.id) { AskedView(asked) } }
}

/** A short message with the way back, when there is one. */
@Composable
private fun Toasts(edges: PaddingValues) {
    val look = LocalLook.current
    val toast = Screen.toast
    var last by remember { mutableStateOf(toast) }
    if (toast != null) last = toast
    Box(Modifier.fillMaxSize(), Alignment.TopCenter) {
        AnimatedVisibility(
            toast != null,
            enter = if (look.calm) {
                EnterTransition.None
            } else {
                fadeIn(tween(150)) + slideInVertically(tween(200)) { -it / 2 }
            },
            exit = if (look.calm) ExitTransition.None else fadeOut(tween(200)),
            label = "",
        ) {
            val shown = last ?: return@AnimatedVisibility
            val shape = look.corner(16f)
            Row(
                Modifier
                    .padding(top = edges.calculateTopPadding() + 56.dp, start = 14.dp, end = 14.dp)
                    .widthIn(max = 520.dp)
                    .clip(shape)
                    .background(look.lit(look.overlay))
                    .border(1.dp, look.strongLine, shape)
                    .heightIn(min = 52.dp)
                    .padding(start = 18.dp, end = 6.dp)
                    .semantics { liveRegion = LiveRegionMode.Polite },
                Arrangement.spacedBy(8.dp),
                Alignment.CenterVertically,
            ) {
                Say(shown.text, look.type(15f), Modifier.weight(1f, false).padding(vertical = 12.dp))
                if (shown.act != null) {
                    PushButton(shown.act, Tone.Quiet) { Core.act("toast-act", "id" to shown.id) }
                } else {
                    Box(Modifier.width(10.dp))
                }
            }
        }
    }
}
