// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp

/** The chats, and the ways to everything else. */
@Composable
fun SideView(edges: PaddingValues, modifier: Modifier = Modifier, done: () -> Unit) {
    val look = LocalLook.current
    val side = Screen.side
    val place = remember { Place("dock") }
    fun show(what: String) {
        Core.act("show", "what" to what)
        done()
    }
    Column(
        modifier
            .fillMaxHeight()
            .padding(top = edges.calculateTopPadding(), bottom = edges.calculateBottomPadding()),
    ) {
        Row(
            Modifier.height(56.dp).padding(start = 18.dp, end = 4.dp),
            Arrangement.spacedBy(10.dp),
            Alignment.CenterVertically,
        ) {
            Logo(26.dp)
            Say(Screen.say("app"), look.type(18f, weight = 600), Modifier.weight(1f), 1)
        }
        Project(side.project) { show("projects") }
        Entry("square-pen", Screen.say("new-chat")) { show("new") }
        Entry("search", Screen.say("search")) { show("search") }
        Entry("boxes", Screen.say("market")) { show("market") }
        LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(bottom = 12.dp)) {
            itemsIndexed(
                side.lines,
                { ix, line -> if (line is SideLine.Chat) line.id else "heading:$ix" },
            ) { _, line ->
                when (line) {
                    is SideLine.Heading -> Say(
                        line.text,
                        look.type(13.5f, look.text3, 500),
                        Modifier
                            .padding(start = 18.dp, top = 18.dp, bottom = 5.dp)
                            .semantics { heading() },
                    )
                    is SideLine.Chat -> ChatEntry(line, done)
                }
            }
            side.archived?.let { count ->
                item("archived") {
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 8.dp)
                            .clip(look.corner(10f))
                            .press(open = side.unfolded) {
                                Core.act("show", "what" to "archived")
                            }
                            .heightIn(min = TOUCH)
                            .padding(horizontal = 10.dp),
                        Arrangement.spacedBy(10.dp),
                        Alignment.CenterVertically,
                    ) {
                        Icon("archive", look.text3, 17.dp)
                        Say(Screen.say("all-chats"), look.note, Modifier.weight(1f), 1)
                        Say(count, look.type(13f, look.text3), lines = 1)
                        Fold(side.unfolded)
                    }
                }
                itemsIndexed(side.away, { _, chat -> chat.id }) { _, chat -> ChatEntry(chat, done) }
            }
            itemsIndexed(Screen.beside, { _, card -> "card:${card.id}" }) { _, card ->
                CardBox(card, place, Modifier.padding(horizontal = 12.dp).padding(top = 12.dp))
            }
        }
        Rule(Modifier.fillMaxWidth())
        WithActs(
            Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
            {
                Row(
                    Modifier
                        .fillMaxWidth()
                        .clip(look.corner(10f))
                        .press { show("settings") }
                        .heightIn(min = 52.dp)
                        .padding(horizontal = 10.dp),
                    Arrangement.spacedBy(13.dp),
                    Alignment.CenterVertically,
                ) {
                    Icon("settings", look.text2, 20.dp)
                    Say(Screen.say("settings"), look.row, lines = 1)
                }
            },
        ) {
            side.used?.let { UsedUp(it) { show("usage") } }
        }
    }
}

@Composable
private fun Project(name: String, does: () -> Unit) {
    val look = LocalLook.current
    val shape = look.corner(13f)
    Row(
        Modifier
            .padding(horizontal = 12.dp)
            .padding(bottom = 8.dp)
            .fillMaxWidth()
            .clip(shape)
            .background(look.panel)
            .border(1.dp, look.line, shape)
            .press(does = does)
            .heightIn(min = 54.dp)
            .padding(horizontal = 14.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Icon("folder", look.text2, 19.dp)
        Say(name, look.type(16f, weight = 500), Modifier.weight(1f), 1)
        Icon("chevron-right", look.text3, 17.dp)
    }
}

@Composable
private fun Entry(icon: String, name: String, does: () -> Unit) {
    val look = LocalLook.current
    Row(
        Modifier
            .padding(horizontal = 8.dp)
            .fillMaxWidth()
            .clip(look.corner(10f))
            .press(does = does)
            .heightIn(min = TOUCH)
            .padding(horizontal = 10.dp),
        Arrangement.spacedBy(13.dp),
        Alignment.CenterVertically,
    ) {
        Icon(icon, look.text2, 20.dp)
        Say(name, look.row, lines = 1)
    }
}

@Composable
private fun ChatEntry(chat: SideLine.Chat, done: () -> Unit) {
    val look = LocalLook.current
    Row(
        Modifier
            .padding(horizontal = 8.dp)
            .fillMaxWidth()
            .clip(look.corner(10f))
            .then(if (chat.open) Modifier.background(look.chosen) else Modifier)
            .press(
                held = { Core.act("chat-menu", "id" to chat.id) },
                does = {
                    Core.act("chat", "id" to chat.id)
                    done()
                },
            )
            .heightIn(min = TOUCH)
            .padding(horizontal = 10.dp),
        Arrangement.spacedBy(9.dp),
        Alignment.CenterVertically,
    ) {
        val color = if (chat.open || chat.state != "quiet") look.text else look.text2
        Say(chat.name, look.type(15.5f, color), Modifier.weight(1f), 1)
        when (chat.state) {
            "live" -> Turning(14.dp)
            "needs-you" -> Say(Screen.say("needs-you"), look.type(13f, look.warn, 500), lines = 1)
            else -> Say(chat.ago, look.small, lines = 1)
        }
    }
}

/** The limit that is nearest, and what is left to pay with. */
@Composable
private fun UsedUp(used: Used, does: () -> Unit) {
    val look = LocalLook.current
    Row(
        Modifier
            .clip(look.corner(10f))
            .press(does = does)
            .clearAndSetSemantics { contentDescription = used.about }
            .heightIn(min = 52.dp)
            .padding(horizontal = 10.dp),
        Arrangement.spacedBy(10.dp),
        Alignment.CenterVertically,
    ) {
        used.part?.let { Ring(it, 19.dp, if (used.full) look.danger else look.silver) }
        Column {
            used.lines.forEachIndexed { ix, line ->
                Say(line, look.type(12.5f, if (ix == 0) look.text2 else look.text3), lines = 1)
            }
        }
    }
}
