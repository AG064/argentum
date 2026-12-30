// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum.bridge;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.Environment;
import android.provider.Settings;

/**
 * Folders of the phone's own storage. Argentum works in its own private folder unless
 * the owner turns on All files access and picks a folder. This class only reports the
 * permission and opens Android's settings for it. Rust maps the picked folder to a path
 * and checks it before anything uses it.
 */
public final class ArgentumSharedStorage {
    public static final int ACCESS_UNSUPPORTED = 0;
    public static final int ACCESS_OFF = 1;
    public static final int ACCESS_ON = 2;

    private ArgentumSharedStorage() {}

    /** Whether All files access is on. Android 10 and older have no such setting. */
    public static int allFilesAccess() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
            return ACCESS_UNSUPPORTED;
        }
        return Environment.isExternalStorageManager() ? ACCESS_ON : ACCESS_OFF;
    }

    /** Opens Android's All files access screen for Argentum. */
    public static boolean openAllFilesSettings(Activity activity) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
            return false;
        }
        try {
            activity.startActivity(new Intent(
                    Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                    Uri.parse("package:" + activity.getPackageName())));
            return true;
        } catch (RuntimeException exception) {
            try {
                activity.startActivity(
                        new Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION));
                return true;
            } catch (RuntimeException ignored) {
                return false;
            }
        }
    }

    /** The real path of primary shared storage, such as /storage/emulated/0. */
    public static String primaryRoot() {
        java.io.File root = Environment.getExternalStorageDirectory();
        return root == null ? null : root.getAbsolutePath();
    }
}
