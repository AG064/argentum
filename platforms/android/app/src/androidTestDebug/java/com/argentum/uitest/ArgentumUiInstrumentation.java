// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum.uitest;

import android.app.Activity;
import android.app.Instrumentation;
import android.app.UiAutomation;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Rect;
import android.os.Build;
import android.os.Bundle;
import android.os.ParcelFileDescriptor;
import android.os.SystemClock;
import android.view.KeyEvent;
import android.view.View;
import android.view.WindowInsets;
import android.view.accessibility.AccessibilityNodeInfo;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.regex.Pattern;

import com.argentum.ArgentumActivity;

/**
 * Emulator UI tests for the debug APK. They read the screen the way a screen reader
 * does and press what it names, so they also show that everything has a name. The Back
 * key goes through Android's real input path. The app knows nothing of the tests.
 *
 * Run with: am instrument -w -r -e fake_endpoint http://127.0.0.1:PORT/v1/
 *   com.argentum.test/com.argentum.uitest.ArgentumUiInstrumentation
 */
public final class ArgentumUiInstrumentation extends Instrumentation {
    private static final long START_TIMEOUT_MS = 120_000;
    private static final long STEP_TIMEOUT_MS = 20_000;
    private static final long REPLY_TIMEOUT_MS = 120_000;
    private static final String MESSAGE = "Hello from the Argentum emulator test";
    private static final String REPLY = "Fixture review from the local test provider";
    private static final Pattern ENDPOINT = Pattern.compile("^http://127\\.0\\.0\\.1:[0-9]{2,5}/v1/$");

    private Bundle arguments;
    private File shots;
    private final Map<String, String> results = new LinkedHashMap<>();

    @Override
    public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        this.arguments = new Bundle(arguments);
        start();
    }

    @Override
    public void onStart() {
        Bundle report = new Bundle();
        int code = Activity.RESULT_CANCELED;
        Activity activity = null;
        try {
            String endpoint = arguments.getString("fake_endpoint", "");
            if (!ENDPOINT.matcher(endpoint).matches()) {
                throw new TestFailure("setup", "fake_endpoint must be http://127.0.0.1:PORT/v1/");
            }
            prepareShots();
            activity = launch();
            openTest();
            firstRun(endpoint);
            settingsTest();
            backTest(activity);
            messageTest();
            code = results.containsValue("fail") ? Activity.RESULT_CANCELED : Activity.RESULT_OK;
        } catch (TestFailure failure) {
            results.put(failure.test, "fail");
            report.putString("ARGENTUM_UI_failure", failure.test + ": " + failure.getMessage());
        } catch (Throwable error) {
            results.put("instrumentation", "fail");
            report.putString("ARGENTUM_UI_failure", "instrumentation: " + error);
        }
        for (Map.Entry<String, String> entry : results.entrySet()) {
            report.putString("ARGENTUM_UI_" + entry.getKey(), entry.getValue());
        }
        report.putString("ARGENTUM_UI_screen", screen());
        finish(code, report);
    }

    private void prepareShots() throws IOException {
        // The names of controls are in the tree only when they are asked for.
        android.accessibilityservice.AccessibilityServiceInfo info =
                getUiAutomation().getServiceInfo();
        info.flags |= android.accessibilityservice.AccessibilityServiceInfo
                .FLAG_REPORT_VIEW_IDS;
        getUiAutomation().setServiceInfo(info);
        File external = getTargetContext().getExternalFilesDir(null);
        shots = new File(external, "ui-test-shots");
        if (!shots.isDirectory() && !shots.mkdirs()) {
            throw new IOException("cannot create " + shots);
        }
    }

    private Activity launch() {
        Intent intent = new Intent(Intent.ACTION_MAIN);
        intent.addCategory(Intent.CATEGORY_LAUNCHER);
        intent.setClassName(getTargetContext(), ArgentumActivity.class.getName());
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TASK);
        return startActivitySync(intent);
    }

    /** The app opens and shows the first start, or the message box. */
    private void openTest() throws Exception {
        waitFor("open", START_TIMEOUT_MS, () -> isThere("Connect a model")
                || isThere("Message Argentum"));
        screenshot("01-open");
        results.put("open", "pass");
    }

    /** First start: the app's own folder, a server of one's own, the freedom, the look. */
    private void firstRun(String endpoint) throws Exception {
        String test = "first_run";
        if (isThere("Message Argentum")) {
            results.put(test, "skipped");
            return;
        }
        press(test, "More providers and your own server");
        press(test, "Your own server");
        write(test, "Address", endpoint);
        write(test, "Model", "fixture");
        write(test, "Context size", "32000");
        screenshot("02-server");
        press(test, "Add");
        for (int step = 0; step < 6 && !isThere("Message Argentum"); step++) {
            waitFor(test, STEP_TIMEOUT_MS, () -> isThere("Continue") || isThere("Start")
                    || isThere("Message Argentum"));
            screenshot("03-first-run-" + step);
            if (isThere("Continue")) {
                press(test, "Continue");
            } else if (isThere("Start")) {
                press(test, "Start");
            }
            SystemClock.sleep(600);
        }
        waitFor(test, STEP_TIMEOUT_MS, () -> isThere("Message Argentum"));
        results.put(test, "pass");
    }

    /** The settings open from the menu under the app's name. */
    private void settingsTest() throws Exception {
        press("settings", "Chats");
        press("settings", "Argentum");
        press("settings", "Settings");
        waitFor("settings", STEP_TIMEOUT_MS, () -> isThere("General") && isThere("Back"));
        SystemClock.sleep(600);
        screenshot("04-settings");
        results.put("settings", "pass");
    }

    /** Back closes the settings, then the menu, then the drawer, and the app stays open. */
    private void backTest(Activity activity) throws Exception {
        strayKeyboard(activity);
        pressBack(activity);
        waitFor("back", STEP_TIMEOUT_MS, () -> isThere("Message Argentum") && !isThere("General"));
        press("back", "Chats");
        press("back", "Argentum");
        waitFor("back", STEP_TIMEOUT_MS, () -> isThere("Marketplace"));
        SystemClock.sleep(400);
        screenshot("05-drawer");
        pressBack(activity);
        // The drawer still covers the chat.
        waitFor("back", STEP_TIMEOUT_MS, () -> !isThere("Marketplace")
                && !isThere("Message Argentum"));
        pressBack(activity);
        waitFor("back", STEP_TIMEOUT_MS, () -> isThere("Message Argentum"));
        SystemClock.sleep(1000);
        if (activity.isFinishing() || activity.isDestroyed()) {
            throw new TestFailure("back", "Back left the app while something was open");
        }
        results.put("back", "pass");
    }

    /** On a slow phone the keyboard can come up after its field is gone. It goes away again. */
    private void strayKeyboard(Activity activity) throws Exception {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
            return;
        }
        View view = activity.getWindow().getDecorView();
        Look keyboard = () -> view.getRootWindowInsets().isVisible(WindowInsets.Type.ime());
        runOnMainSync(() -> view.getWindowInsetsController().show(WindowInsets.Type.ime()));
        long until = SystemClock.uptimeMillis() + 3_000;
        while (!keyboard.test() && SystemClock.uptimeMillis() < until) {
            SystemClock.sleep(20);
        }
        results.put("stray_keyboard", keyboard.test() ? "came" : "did not come");
        waitFor("back", STEP_TIMEOUT_MS, () -> !keyboard.test());
    }

    /**
     * Sends one Back key once the app's window has input focus. A key sent
     * while the window does not have focus yet (for example right after a
     * panel opened) is dropped by the system, which made this test flaky.
     * Still exactly one key press: a Back that the app ignores fails the test.
     */
    private void pressBack(Activity activity) throws Exception {
        long start = SystemClock.uptimeMillis();
        long deadline = start + STEP_TIMEOUT_MS;
        long nextDismiss = start + 3_000;
        while (!activity.hasWindowFocus()) {
            long now = SystemClock.uptimeMillis();
            if (now > deadline) {
                screenshot("back-no-focus");
                throw new TestFailure("back", "the app window never got input focus; "
                        + focusedWindow());
            }
            if (now >= nextDismiss) {
                // On a slow emulator a system dialog, such as "System UI isn't
                // responding", can take focus from the app. Close it, as a
                // person would, and keep waiting.
                shell("am broadcast -a android.intent.action.CLOSE_SYSTEM_DIALOGS");
                nextDismiss = now + 5_000;
            }
            SystemClock.sleep(100);
        }
        waitForIdleSync();
        sendKeyDownUpSync(KeyEvent.KEYCODE_BACK);
    }

    /** The window that has input focus, from the window manager, for a failure message. */
    private String focusedWindow() {
        for (String line : shell("dumpsys window").split("\n")) {
            if (line.contains("mCurrentFocus=")) {
                return line.trim();
            }
        }
        return "focused window unknown";
    }

    private String shell(String commandLine) {
        try (ParcelFileDescriptor.AutoCloseInputStream in =
                new ParcelFileDescriptor.AutoCloseInputStream(
                        getUiAutomation().executeShellCommand(commandLine))) {
            java.io.ByteArrayOutputStream out = new java.io.ByteArrayOutputStream();
            byte[] buffer = new byte[8192];
            int read;
            while ((read = in.read(buffer)) != -1) {
                out.write(buffer, 0, read);
            }
            return new String(out.toByteArray(), StandardCharsets.UTF_8);
        } catch (IOException | RuntimeException error) {
            return "";
        }
    }

    /** A message reaches the local fake server and its reply is shown. */
    private void messageTest() throws Exception {
        write("message", "Message Argentum", MESSAGE);
        press("message", "Send");
        waitFor("message", REPLY_TIMEOUT_MS, () -> isThere(REPLY) && !isThere("Stop"));
        SystemClock.sleep(800);
        screenshot("06-reply");
        results.put("message", "pass");
    }

    private interface Look {
        boolean test();
    }

    private static boolean says(AccessibilityNodeInfo node, String name) {
        CharSequence about = node.getContentDescription();
        CharSequence text = node.getText();
        return about != null && about.toString().contains(name)
                || text != null && text.toString().contains(name);
    }

    private static boolean is(AccessibilityNodeInfo node, String name) {
        CharSequence about = node.getContentDescription();
        CharSequence text = node.getText();
        return about != null && about.toString().equals(name)
                || text != null && text.toString().equals(name);
    }

    /** What is on screen now. Android would hand out what it read before. */
    private AccessibilityNodeInfo root() {
        UiAutomation automation = getUiAutomation();
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            automation.clearCache();
        } else {
            automation.setServiceInfo(automation.getServiceInfo());
        }
        return automation.getRootInActiveWindow();
    }

    /** The control with exactly this name, or one that says it among other words. */
    private AccessibilityNodeInfo find(String name) {
        AccessibilityNodeInfo root = root();
        if (root == null) {
            return null;
        }
        AccessibilityNodeInfo exact = find(root, name, true);
        return exact != null ? exact : find(root, name, false);
    }

    private static AccessibilityNodeInfo find(
            AccessibilityNodeInfo node, String name, boolean exact) {
        if (node.isVisibleToUser() && (exact ? is(node, name) : says(node, name))) {
            return node;
        }
        for (int index = 0; index < node.getChildCount(); index++) {
            AccessibilityNodeInfo child = node.getChild(index);
            AccessibilityNodeInfo found = child == null ? null : find(child, name, exact);
            if (found != null) {
                return found;
            }
        }
        return null;
    }

    private boolean isThere(String name) {
        return find(name) != null;
    }

    /** Waits for what has this name, and scrolls down to it. A list holds only what is on screen. */
    private void reach(String test, String name) throws Exception {
        long scrollsFrom = SystemClock.uptimeMillis() + 2_000;
        waitFor(test, STEP_TIMEOUT_MS, () -> {
            if (isThere(name)) {
                return true;
            }
            AccessibilityNodeInfo list = SystemClock.uptimeMillis() < scrollsFrom
                    ? null : tallestList(root(), null);
            if (list != null) {
                list.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD);
                SystemClock.sleep(400);
            }
            return false;
        });
    }

    private static AccessibilityNodeInfo tallestList(
            AccessibilityNodeInfo node, AccessibilityNodeInfo tallest) {
        if (node == null) {
            return tallest;
        }
        if (node.isVisibleToUser() && node.getActionList()
                .contains(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_FORWARD)
                && (tallest == null || height(node) > height(tallest))) {
            tallest = node;
        }
        for (int index = 0; index < node.getChildCount(); index++) {
            tallest = tallestList(node.getChild(index), tallest);
        }
        return tallest;
    }

    private static int height(AccessibilityNodeInfo node) {
        Rect place = new Rect();
        node.getBoundsInScreen(place);
        return place.height();
    }

    /** Presses what has this name, or what it stands on. */
    private void press(String test, String name) throws Exception {
        reach(test, name);
        long deadline = SystemClock.uptimeMillis() + STEP_TIMEOUT_MS;
        while (SystemClock.uptimeMillis() < deadline) {
            AccessibilityNodeInfo node = find(name);
            while (node != null && !(node.isClickable() && node.isEnabled())) {
                node = node.getParent();
            }
            if (node != null && node.performAction(AccessibilityNodeInfo.ACTION_CLICK)) {
                SystemClock.sleep(500);
                return;
            }
            SystemClock.sleep(200);
        }
        screenshot("failed-" + test);
        throw new TestFailure(test, "cannot press " + name + "; screen: " + screen());
    }

    private void write(String test, String name, String text) throws Exception {
        waitFor(test, STEP_TIMEOUT_MS, () -> field(name) != null);
        AccessibilityNodeInfo field = field(name);
        field.performAction(AccessibilityNodeInfo.ACTION_FOCUS);
        Bundle value = new Bundle();
        value.putCharSequence(
                AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, text);
        if (!field.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, value)) {
            screenshot("failed-" + test);
            throw new TestFailure(test, "cannot write into " + name);
        }
        SystemClock.sleep(500);
    }

    private AccessibilityNodeInfo field(String name) {
        AccessibilityNodeInfo root = root();
        return root == null ? null : field(root, name);
    }

    private static AccessibilityNodeInfo field(AccessibilityNodeInfo node, String name) {
        // The name of a field stands on a node in it.
        if (node.getActionList().contains(AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_TEXT)
                && find(node, name, false) != null) {
            return node;
        }
        for (int index = 0; index < node.getChildCount(); index++) {
            AccessibilityNodeInfo child = node.getChild(index);
            AccessibilityNodeInfo found = child == null ? null : field(child, name);
            if (found != null) {
                return found;
            }
        }
        return null;
    }

    /** What a screen reader would find, for a failure message. */
    private String screen() {
        AccessibilityNodeInfo root = root();
        if (root == null) {
            return "nothing";
        }
        StringBuilder all = new StringBuilder();
        list(root, all);
        return all.length() > 4000 ? all.substring(0, 4000) : all.toString();
    }

    private static void list(AccessibilityNodeInfo node, StringBuilder all) {
        CharSequence name = node.getContentDescription() != null
                ? node.getContentDescription() : node.getText();
        if (name != null && name.length() > 0) {
            Rect place = new Rect();
            node.getBoundsInScreen(place);
            all.append(name).append(node.isClickable() ? " (button) " : " ")
                    .append(place.toShortString()).append(" | ");
        }
        for (int index = 0; index < node.getChildCount(); index++) {
            AccessibilityNodeInfo child = node.getChild(index);
            if (child != null) {
                list(child, all);
            }
        }
    }

    private void waitFor(String test, long timeoutMs, Look condition) throws TestFailure {
        long deadline = SystemClock.uptimeMillis() + timeoutMs;
        while (SystemClock.uptimeMillis() < deadline) {
            if (condition.test()) {
                return;
            }
            SystemClock.sleep(200);
        }
        screenshot("failed-" + test);
        throw new TestFailure(test, "timed out; screen: " + screen());
    }

    private void screenshot(String name) {
        try {
            Bitmap bitmap = getUiAutomation().takeScreenshot();
            if (bitmap == null) {
                return;
            }
            try (FileOutputStream out = new FileOutputStream(new File(shots, name + ".png"))) {
                bitmap.compress(Bitmap.CompressFormat.PNG, 100, out);
            }
        } catch (IOException | RuntimeException ignored) {
            // A missing screenshot does not change a result.
        }
    }

    private static final class TestFailure extends Exception {
        final String test;

        TestFailure(String test, String message) {
            super(message);
            this.test = test;
        }
    }
}
