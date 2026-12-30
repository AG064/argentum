// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum

import android.graphics.Rect as Area
import android.view.ActionMode
import android.view.Menu
import android.view.MenuItem
import android.view.View
import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.ClipboardManager
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalTextToolbar
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.TextToolbar
import androidx.compose.ui.platform.TextToolbarStatus
import androidx.compose.ui.text.AnnotatedString

/** Takes the marked words in place of the clipboard while they are to be quoted. */
private class Catcher(private val real: ClipboardManager) : ClipboardManager by real {
    var takes: ((String) -> Unit)? = null

    override fun setText(annotatedString: AnnotatedString) {
        val takes = takes
        if (takes == null) real.setText(annotatedString) else takes(annotatedString.text)
    }
}

/** The menu over marked words: copy, quote and a question of its own. */
private class MarkedMenu(private val view: View, private val catcher: Catcher) : TextToolbar {
    private var mode: ActionMode? = null

    /** Something is marked, and Back takes that away first. */
    var marks by mutableStateOf(false)
        private set
    private var place = Rect.Zero
    private var copies: (() -> Unit)? = null
    private var all: (() -> Unit)? = null

    override val status: TextToolbarStatus
        get() = if (mode == null) TextToolbarStatus.Hidden else TextToolbarStatus.Shown

    override fun hide() {
        mode?.finish()
        mode = null
        marks = false
    }

    override fun showMenu(
        rect: Rect,
        onCopyRequested: (() -> Unit)?,
        onPasteRequested: (() -> Unit)?,
        onCutRequested: (() -> Unit)?,
        onSelectAllRequested: (() -> Unit)?,
    ) {
        place = rect
        copies = onCopyRequested
        all = onSelectAllRequested
        marks = true
        val open = mode
        if (open == null) {
            mode = view.startActionMode(Does(), ActionMode.TYPE_FLOATING)
        } else {
            open.invalidate()
        }
    }

    private fun quote(aside: Boolean) {
        catcher.takes = { Core.act("quote", "text" to it, "aside" to aside) }
        copies?.invoke()
        catcher.takes = null
    }

    private inner class Does : ActionMode.Callback2() {
        override fun onCreateActionMode(mode: ActionMode, menu: Menu) = fill(menu)

        override fun onPrepareActionMode(mode: ActionMode, menu: Menu) = fill(menu)

        private fun fill(menu: Menu): Boolean {
            menu.clear()
            if (copies != null) {
                menu.add(0, COPY, COPY, Screen.say("copy"))
                menu.add(0, QUOTE, QUOTE, Screen.say("quote"))
                menu.add(0, ASIDE, ASIDE, Screen.say("ask-more"))
            }
            if (all != null) menu.add(0, ALL, ALL, view.context.getString(android.R.string.selectAll))
            return menu.size() > 0
        }

        override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean {
            when (item.itemId) {
                COPY -> copies?.invoke()
                QUOTE -> quote(aside = false)
                ASIDE -> quote(aside = true)
                ALL -> {
                    all?.invoke()
                    return true
                }
            }
            mode.finish()
            return true
        }

        override fun onDestroyActionMode(mode: ActionMode) {
            this@MarkedMenu.mode = null
            marks = false
        }

        override fun onGetContentRect(mode: ActionMode, view: View, area: Area) {
            area.set(
                place.left.toInt(),
                place.top.toInt(),
                place.right.toInt(),
                place.bottom.toInt(),
            )
        }
    }

    private companion object {
        const val COPY = 1
        const val QUOTE = 2
        const val ASIDE = 3
        const val ALL = 4
    }
}

@Composable
fun QuoteToolbar(content: @Composable () -> Unit) {
    val view = LocalView.current
    val real = LocalClipboardManager.current
    val catcher = remember(real) { Catcher(real) }
    val menu = remember(view, catcher) { MarkedMenu(view, catcher) }
    val focus = LocalFocusManager.current
    CompositionLocalProvider(
        LocalClipboardManager provides catcher,
        LocalTextToolbar provides menu,
        content = content,
    )
    BackHandler(menu.marks) { focus.clearFocus() }
}
