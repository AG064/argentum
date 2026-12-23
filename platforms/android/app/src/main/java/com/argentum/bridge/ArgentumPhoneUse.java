// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum.bridge;

import android.accessibilityservice.AccessibilityService;
import android.accessibilityservice.AccessibilityServiceInfo;
import android.accessibilityservice.GestureDescription;
import android.app.KeyguardManager;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.graphics.Path;
import android.graphics.Rect;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.provider.Settings;
import android.view.ViewConfiguration;
import android.view.accessibility.AccessibilityEvent;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction;
import android.view.accessibility.AccessibilityWindowInfo;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicLong;

/**
 * The hands of phone use. The Rust side (argentum-extensions, phone.rs) decides
 * what is read, pressed and refused, and asks one thing at a time as JSON. This
 * service checks again that the application and the control are still the ones
 * that were read. It runs only while the owner has it on in Android settings, it
 * has no way in for other applications, and it reads nothing unless a run asks.
 */
public final class ArgentumPhoneUse extends AccessibilityService {
    private static final int MAX_NODES = 2_000;
    private static final int MAX_DEPTH = 60;
    private static final int MAX_TEXT = 1_000;
    /** How many parts of a control are compared before it is pressed. */
    private static final int MAX_COMPARED = 30;

    private static final int CLICK = 1;
    private static final int CHECKABLE = 1 << 1;
    private static final int CHECKED = 1 << 2;
    private static final int EDIT = 1 << 3;
    private static final int SCROLL = 1 << 4;
    private static final int ENABLED = 1 << 5;
    private static final int FOCUSED = 1 << 6;
    private static final int SELECTED = 1 << 7;
    private static final int VISIBLE = 1 << 8;
    private static final int PASSWORD = 1 << 9;
    private static final int EXPAND = 1 << 10;
    private static final int COLLAPSE = 1 << 11;
    private static final int SHOW = 1 << 12;

    private static volatile ArgentumPhoneUse running;

    private final Handler main = new Handler(Looper.getMainLooper());
    private final AtomicLong changes = new AtomicLong();
    private ArgentumPhoneSign sign;
    private boolean using;
    private long serial;
    private List<Seen> seen = new ArrayList<>();

    private static native void nativeOnStop();

    /** One control of the last reading. */
    private static final class Seen {
        final AccessibilityNodeInfo node;
        final int depth;
        final String words;

        Seen(AccessibilityNodeInfo node, int depth) {
            this.node = node;
            this.depth = depth;
            this.words = words(node);
        }
    }

    /** Answers a request, or null while the service is off. Not for the main thread. */
    public static String call(String request) {
        ArgentumPhoneUse service = running;
        if (service == null) {
            return null;
        }
        try {
            return service.answer(new JSONObject(request)).toString();
        } catch (JSONException | RuntimeException exception) {
            return "{\"error\":\"failed\"}";
        }
    }

    public static boolean isOn() {
        return running != null;
    }

    /** Opens the page where the owner turns the service on. */
    public static boolean openSettings(Context context) {
        try {
            String name = new ComponentName(context, ArgentumPhoneUse.class).flattenToString();
            Bundle extras = new Bundle();
            extras.putString(":settings:fragment_args_key", name);
            context.startActivity(new Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS)
                    .putExtra(":settings:fragment_args_key", name)
                    .putExtra(":settings:show_fragment_args", extras)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            return true;
        } catch (RuntimeException exception) {
            return false;
        }
    }

    @Override
    protected void onServiceConnected() {
        super.onServiceConnected();
        sign = new ArgentumPhoneSign(this, ArgentumPhoneUse::stopPressed);
        listen(false);
        running = this;
    }

    @Override
    public boolean onUnbind(Intent intent) {
        close();
        return super.onUnbind(intent);
    }

    @Override
    public void onDestroy() {
        close();
        super.onDestroy();
    }

    private void close() {
        if (running == this) {
            running = null;
        }
        if (sign != null) {
            sign.hide();
        }
    }

    private static void stopPressed() {
        try {
            nativeOnStop();
        } catch (UnsatisfiedLinkError error) {
            // The app is not running, so no run is either.
        }
        ArgentumPhoneUse service = running;
        if (service != null && service.sign != null) {
            service.sign.hide();
        }
    }

    /** Counts that something changed. What the event says is not read. */
    @Override
    public void onAccessibilityEvent(AccessibilityEvent event) {
        changes.incrementAndGet();
    }

    @Override
    public void onInterrupt() {
    }

    /** Android tells the service about changes only while a run uses the phone. */
    private void listen(boolean on) {
        AccessibilityServiceInfo info = getServiceInfo();
        if (info != null) {
            info.eventTypes = on
                    ? AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED
                            | AccessibilityEvent.TYPE_WINDOWS_CHANGED
                            | AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED
                            | AccessibilityEvent.TYPE_VIEW_SCROLLED
                            | AccessibilityEvent.TYPE_VIEW_TEXT_CHANGED
                            | AccessibilityEvent.TYPE_VIEW_FOCUSED
                            | AccessibilityEvent.TYPE_VIEW_SELECTED
                            | AccessibilityEvent.TYPE_VIEW_CLICKED
                    : 0;
            setServiceInfo(info);
        }
    }

    private synchronized JSONObject answer(JSONObject request) throws JSONException {
        String op = request.getString("op");
        if (op.equals("changes")) {
            return new JSONObject().put("changes", changes.get());
        }
        if (op.equals("sign")) {
            return showSign(request);
        }
        KeyguardManager keyguard = getSystemService(KeyguardManager.class);
        if (keyguard != null && keyguard.isKeyguardLocked()) {
            return error("locked");
        }
        switch (op) {
            case "apps":
                return apps();
            case "look":
                return look();
            case "open":
                return open(request.getString("app"));
            case "argentum":
                return open(getPackageName());
            case "act":
                return act(request);
            case "tap": {
                JSONArray at = request.getJSONArray("at");
                return tap(request.getString("app"), at.getInt(0), at.getInt(1));
            }
            case "key":
                return key(request.getString("app"), request.getString("key"));
            default:
                return error("failed");
        }
    }

    private static JSONObject error(String what) throws JSONException {
        return new JSONObject().put("error", what);
    }

    private static JSONObject done(boolean worked) throws JSONException {
        return worked ? new JSONObject() : error("refused");
    }

    private JSONObject showSign(JSONObject request) throws JSONException {
        boolean on = request.getBoolean("on");
        if (on != using) {
            using = on;
            listen(on);
            seen = new ArrayList<>();
        }
        JSONArray place = request.optJSONArray("place");
        Rect rect = place == null ? null : new Rect(
                place.getInt(0), place.getInt(1), place.getInt(2), place.getInt(3));
        String words = request.optString("words", "");
        main.post(() -> {
            if (on) {
                sign.show(rect, words);
            } else {
                sign.hide();
            }
        });
        return new JSONObject();
    }

    private JSONObject apps() throws JSONException {
        PackageManager packages = getPackageManager();
        Intent launcher = new Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER);
        JSONArray apps = new JSONArray();
        for (ResolveInfo app : packages.queryIntentActivities(launcher, 0)) {
            apps.put(new JSONObject()
                    .put("name", String.valueOf(app.loadLabel(packages)))
                    .put("package", app.activityInfo.packageName));
        }
        AccessibilityNodeInfo root = front();
        return new JSONObject()
                .put("apps", apps)
                .put("front", root == null ? "" : text(root.getPackageName()));
    }

    /**
     * The window the owner sees in front: the one in use, or the highest one of an
     * application. The keyboard and the sign are never it.
     */
    private AccessibilityNodeInfo front() {
        AccessibilityWindowInfo highest = null;
        for (AccessibilityWindowInfo window : getWindows()) {
            int type = window.getType();
            if (type == AccessibilityWindowInfo.TYPE_ACCESSIBILITY_OVERLAY
                    || type == AccessibilityWindowInfo.TYPE_INPUT_METHOD) {
                continue;
            }
            if (window.isFocused()) {
                return window.getRoot();
            }
            if (type == AccessibilityWindowInfo.TYPE_APPLICATION
                    && (highest == null || window.getLayer() > highest.getLayer())) {
                highest = window;
            }
        }
        return highest == null ? null : highest.getRoot();
    }

    private boolean inFront(String app) {
        AccessibilityNodeInfo root = front();
        return root != null && app.equals(text(root.getPackageName()));
    }

    private JSONObject look() throws JSONException {
        long at = changes.get();
        AccessibilityNodeInfo root = front();
        if (root == null) {
            return error("nothing");
        }
        List<Seen> read = new ArrayList<>();
        walk(root, 0, read, MAX_NODES);
        serial += 1;
        seen = read;
        JSONArray nodes = new JSONArray();
        for (Seen one : read) {
            nodes.put(describe(one));
        }
        String app = text(root.getPackageName());
        return new JSONObject()
                .put("app", app)
                .put("name", label(app))
                .put("serial", serial)
                .put("changes", at)
                .put("nodes", nodes);
    }

    private String label(String app) {
        PackageManager packages = getPackageManager();
        try {
            return String.valueOf(
                    packages.getApplicationLabel(packages.getApplicationInfo(app, 0)));
        } catch (PackageManager.NameNotFoundException exception) {
            return app;
        }
    }

    private static void walk(
            AccessibilityNodeInfo node, int depth, List<Seen> into, int most) {
        if (node == null || into.size() >= most || depth > MAX_DEPTH) {
            return;
        }
        into.add(new Seen(node, depth));
        for (int index = 0; index < node.getChildCount(); index++) {
            walk(node.getChild(index), depth + 1, into, most);
        }
    }

    private static JSONObject describe(Seen seen) throws JSONException {
        AccessibilityNodeInfo node = seen.node;
        boolean password = node.isPassword();
        int flags = (node.isClickable() ? CLICK : 0)
                | (node.isCheckable() ? CHECKABLE : 0)
                | (node.isChecked() ? CHECKED : 0)
                | (node.isEditable() ? EDIT : 0)
                | (node.isScrollable() ? SCROLL : 0)
                | (node.isEnabled() ? ENABLED : 0)
                | (node.isFocused() ? FOCUSED : 0)
                | (node.isSelected() ? SELECTED : 0)
                | (node.isVisibleToUser() ? VISIBLE : 0)
                | (password ? PASSWORD : 0)
                | (can(node, AccessibilityAction.ACTION_EXPAND) ? EXPAND : 0)
                | (can(node, AccessibilityAction.ACTION_COLLAPSE) ? COLLAPSE : 0)
                | (can(node, AccessibilityAction.ACTION_SHOW_ON_SCREEN) ? SHOW : 0);
        Rect place = new Rect();
        node.getBoundsInScreen(place);
        return new JSONObject()
                .put("depth", seen.depth)
                .put("class", text(node.getClassName()))
                .put("text", password ? "" : ownText(node))
                .put("about", text(node.getContentDescription()))
                .put("hint", text(node.getHintText()))
                .put("id", text(node.getViewIdResourceName()))
                .put("flags", flags)
                .put("place", new JSONArray()
                        .put(place.left).put(place.top).put(place.right).put(place.bottom));
    }

    private static boolean can(AccessibilityNodeInfo node, AccessibilityAction action) {
        return node.getActionList().contains(action);
    }

    private static String text(CharSequence text) {
        if (text == null) {
            return "";
        }
        String all = text.toString();
        return all.length() > MAX_TEXT ? all.substring(0, MAX_TEXT) : all;
    }

    /** The text of a control. An empty field reports its hint as its text. */
    private static String ownText(AccessibilityNodeInfo node) {
        return node.isShowingHintText() ? "" : text(node.getText());
    }

    private static String words(AccessibilityNodeInfo node) {
        if (node.isPassword()) {
            return "password";
        }
        return ownText(node) + '\n' + text(node.getContentDescription())
                + '\n' + text(node.getClassName());
    }

    /**
     * Whether a control still says what it said when it was read. Lists use the same
     * row again for something else, so what is inside it counts too.
     */
    private boolean unchanged(int index) {
        Seen one = seen.get(index);
        if (!one.node.refresh()) {
            return false;
        }
        if (one.node.isEditable() || one.node.isScrollable()) {
            return true;
        }
        List<Seen> now = new ArrayList<>();
        walk(one.node, one.depth, now, MAX_COMPARED);
        for (int offset = 0; offset < now.size(); offset++) {
            if (index + offset >= seen.size()
                    || !seen.get(index + offset).words.equals(now.get(offset).words)) {
                return false;
            }
        }
        int next = index + now.size();
        return now.size() >= MAX_COMPARED
                || next >= seen.size()
                || seen.get(next).depth <= one.depth;
    }

    private JSONObject open(String app) throws JSONException {
        Intent intent = getPackageManager().getLaunchIntentForPackage(app);
        if (intent == null) {
            return error("refused");
        }
        startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        return new JSONObject();
    }

    private JSONObject act(JSONObject request) throws JSONException {
        String app = request.getString("app");
        int index = request.getInt("index");
        if (request.getLong("serial") != serial || index < 0 || index >= seen.size()
                || !inFront(app)) {
            return error("changed");
        }
        AccessibilityNodeInfo node = seen.get(index).node;
        if (!unchanged(index) || !app.equals(text(node.getPackageName()))) {
            return error("changed");
        }
        if (node.isPassword() || !node.isEnabled()) {
            return error("refused");
        }
        String wanted = request.getString("text");
        switch (request.getString("action")) {
            case "press":
                return done(node.performAction(AccessibilityNodeInfo.ACTION_CLICK));
            case "tap": {
                Rect place = new Rect();
                node.getBoundsInScreen(place);
                return tap(app, place.centerX(), place.centerY());
            }
            case "set":
                return done(write(node, wanted));
            case "add":
                return done(write(node, ownWhole(node) + wanted));
            case "show":
                return done(node.performAction(
                        AccessibilityAction.ACTION_SHOW_ON_SCREEN.getId()));
            case "expand":
                return done(node.performAction(AccessibilityAction.ACTION_EXPAND.getId()));
            case "collapse":
                return done(node.performAction(AccessibilityAction.ACTION_COLLAPSE.getId()));
            case "up":
                return done(scroll(node, AccessibilityAction.ACTION_SCROLL_UP, false));
            case "down":
                return done(scroll(node, AccessibilityAction.ACTION_SCROLL_DOWN, true));
            case "left":
                return done(scroll(node, AccessibilityAction.ACTION_SCROLL_LEFT, false));
            case "right":
                return done(scroll(node, AccessibilityAction.ACTION_SCROLL_RIGHT, true));
            default:
                return error("failed");
        }
    }

    private static String ownWhole(AccessibilityNodeInfo node) {
        CharSequence text = node.isShowingHintText() ? null : node.getText();
        return text == null ? "" : text.toString();
    }

    private static boolean write(AccessibilityNodeInfo node, String text) {
        Bundle arguments = new Bundle();
        arguments.putCharSequence(
                AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, text);
        return node.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, arguments);
    }

    private static boolean scroll(
            AccessibilityNodeInfo node, AccessibilityAction action, boolean forward) {
        if (can(node, action)) {
            return node.performAction(action.getId());
        }
        return node.performAction(forward
                ? AccessibilityNodeInfo.ACTION_SCROLL_FORWARD
                : AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD);
    }

    /** Taps a point, when nothing but the application lies there. */
    private JSONObject tap(String app, int x, int y) throws JSONException {
        if (!inFront(app)) {
            return error("changed");
        }
        AccessibilityWindowInfo top = null;
        for (AccessibilityWindowInfo window : getWindows()) {
            Rect place = new Rect();
            window.getBoundsInScreen(place);
            // The frame of the sign lets every touch through. Its Stop button does not.
            boolean frame = window.getType() == AccessibilityWindowInfo.TYPE_ACCESSIBILITY_OVERLAY
                    && ArgentumPhoneSign.FRAME.contentEquals(text(window.getTitle()));
            if (!frame && place.contains(x, y)
                    && (top == null || window.getLayer() > top.getLayer())) {
                top = window;
            }
        }
        AccessibilityNodeInfo root = top == null ? null : top.getRoot();
        if (root == null || !app.equals(text(root.getPackageName()))) {
            return error("covered");
        }
        Path path = new Path();
        path.moveTo(x, y);
        GestureDescription gesture = new GestureDescription.Builder()
                .addStroke(new GestureDescription.StrokeDescription(
                        path, 0, ViewConfiguration.getTapTimeout() / 2))
                .build();
        AtomicBoolean completed = new AtomicBoolean();
        CountDownLatch over = new CountDownLatch(1);
        boolean sent = dispatchGesture(gesture, new GestureResultCallback() {
            @Override
            public void onCompleted(GestureDescription description) {
                completed.set(true);
                over.countDown();
            }

            @Override
            public void onCancelled(GestureDescription description) {
                over.countDown();
            }
        }, main);
        try {
            return done(sent && over.await(1, TimeUnit.SECONDS) && completed.get());
        } catch (InterruptedException exception) {
            Thread.currentThread().interrupt();
            return error("failed");
        }
    }

    private JSONObject key(String app, String key) throws JSONException {
        if (!inFront(app)) {
            return error("changed");
        }
        switch (key) {
            case "back":
                return done(performGlobalAction(GLOBAL_ACTION_BACK));
            case "home":
                return done(performGlobalAction(GLOBAL_ACTION_HOME));
            case "enter": {
                AccessibilityNodeInfo root = front();
                AccessibilityNodeInfo field = root == null
                        ? null : root.findFocus(AccessibilityNodeInfo.FOCUS_INPUT);
                return done(Build.VERSION.SDK_INT >= Build.VERSION_CODES.R
                        && field != null
                        && !field.isPassword()
                        && field.performAction(
                                AccessibilityAction.ACTION_IME_ENTER.getId()));
            }
            default:
                return error("failed");
        }
    }
}
