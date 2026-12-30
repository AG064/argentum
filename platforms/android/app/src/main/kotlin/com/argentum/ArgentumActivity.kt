// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum

import android.content.ClipData
import android.content.ClipboardManager
import android.content.res.Configuration
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.LocaleList
import android.provider.DocumentsContract
import android.view.View
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.LaunchedEffect
import com.argentum.bridge.ArgentumFilePicker
import com.argentum.bridge.ArgentumPhoneUse
import com.argentum.bridge.ArgentumSessionShare
import com.argentum.bridge.ArgentumSharedStorage
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.TimeZone

/** The one screen of the app, and what only a screen can ask of Android. */
class ArgentumActivity : ComponentActivity() {
    /** The folder that is chosen now is to hold a skill. */
    private var forSkill = false

    /** The settings for all files are open. Afterwards a folder is chosen. */
    private var waitsForFiles = false

    private val folder =
        registerForActivityResult(ActivityResultContracts.OpenDocumentTree()) { tree ->
            if (tree != null) took(tree)
        }

    private val files =
        registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments(), ::attach)

    private val pictures = registerForActivityResult(
        ActivityResultContracts.PickMultipleVisualMedia(ArgentumFilePicker.MAX_FILES),
        ::attach,
    )

    private val notices =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) { }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (savedInstanceState != null) {
            forSkill = savedInstanceState.getBoolean(FOR_SKILL)
            waitsForFiles = savedInstanceState.getBoolean(WAITS)
        }
        Screen.activity = this
        bars(light = false)
        Core.wake(this)
        tellSystem()
        setContent {
            val look = Screen.look
            LaunchedEffect(look.light) { bars(look.light) }
            val asked = Screen.ask != null || Screen.asks != null || Screen.sheet?.trust == true
            LaunchedEffect(asked) { guard(asked) }
            val awake = Screen.box.dictates != null || Screen.box.talks
            LaunchedEffect(awake) { stayAwake(awake) }
            App()
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean(FOR_SKILL, forSkill)
        outState.putBoolean(WAITS, waitsForFiles)
    }

    override fun onStart() {
        super.onStart()
        Screen.activity = this
        Background.isSeen = true
        tellSystem()
        Core.act("front", "is" to true)
        if (waitsForFiles) {
            waitsForFiles = false
            if (ArgentumSharedStorage.allFilesAccess() == ArgentumSharedStorage.ACCESS_ON) pick()
        }
    }

    override fun onStop() {
        // A turned phone makes a new screen at once.
        if (!isChangingConfigurations) Background.isSeen = false
        Core.act("front", "is" to false)
        super.onStop()
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        tellSystem()
    }

    /** The icons of the system stand on the color of the theme. */
    private fun bars(light: Boolean) {
        val style = if (light) {
            SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT)
        } else {
            SystemBarStyle.dark(Color.TRANSPARENT)
        }
        enableEdgeToEdge(style, style)
    }

    /** While something is asked, a touch through another app's window does not count. */
    private fun guard(asked: Boolean) {
        findViewById<View>(android.R.id.content).filterTouchesWhenObscured = asked
    }

    private fun tellSystem() {
        val locales = LocaleList.getDefault()
        val languages = JSONArray(List(locales.size()) { locales[it].toLanguageTag() })
        val offset = TimeZone.getDefault().getOffset(System.currentTimeMillis()) / 1000
        Core.act(
            "system",
            "languages" to languages,
            "offset" to offset,
            "speech" to true,
            "control" to ArgentumPhoneUse.isOn(),
            "exports" to ArgentumSessionShare.folder(this).absolutePath,
        )
    }

    /** What the core cannot do itself. */
    fun want(what: JSONObject) {
        when (what.word("kind")) {
            "open" -> openPage(this, what.word("address"))
            "copy" -> copy(what.word("text"))
            "share" -> ArgentumSessionShare.share(this, File(what.word("path")))
            "message" -> Screen.scroll.toMessage(what.word("run"))
            "control" -> ArgentumPhoneUse.openSettings(this)
            "files" -> files.launch(arrayOf("*/*"))
            "pictures" -> pictures.launch(
                PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly),
            )
            "folder" -> {
                forSkill = what.word("for") == "skill"
                when (val access = ArgentumSharedStorage.allFilesAccess()) {
                    ArgentumSharedStorage.ACCESS_ON -> pick()
                    else -> Core.act(
                        "folders",
                        "ever" to (access == ArgentumSharedStorage.ACCESS_OFF),
                        "skill" to forSkill,
                    )
                }
            }
            "all-files" -> {
                forSkill = what.word("for") == "skill"
                waitsForFiles = ArgentumSharedStorage.openAllFilesSettings(this)
            }
        }
    }

    private fun pick() {
        try {
            folder.launch(null)
        } catch (_: RuntimeException) {
            // This phone has no picker for folders.
            Core.act("folders", "ever" to false)
        }
    }

    private fun took(tree: Uri) {
        val id = try {
            DocumentsContract.getTreeDocumentId(tree)
        } catch (_: RuntimeException) {
            ""
        }
        Core.folder(tree.authority.orEmpty(), id, forSkill)
    }

    private fun attach(chosen: List<Uri>) {
        if (chosen.isEmpty()) return
        ArgentumFilePicker.copy(this, chosen) { paths ->
            val all = JSONArray(paths.map { JSONObject().put("path", it) })
            Core.act("files", "files" to all)
        }
    }

    /** Android shows on its own that something was copied, since version 13. */
    fun copy(text: String) {
        val clipboard = getSystemService(ClipboardManager::class.java) ?: return
        clipboard.setPrimaryClip(ClipData.newPlainText(getString(R.string.app_name), text))
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
            Core.act("told", "text" to Screen.say("copied"))
        }
    }

    /** Asked once, when the first work begins that can go on without the screen. */
    fun askForNotices() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            notices.launch(android.Manifest.permission.POST_NOTIFICATIONS)
        }
    }

    /** The screen stays on while the agent speaks and listens. */
    fun stayAwake(awake: Boolean) {
        if (awake) {
            window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        } else {
            window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
    }

    private companion object {
        const val FOR_SKILL = "for-skill"
        const val WAITS = "waits-for-files"
    }
}
