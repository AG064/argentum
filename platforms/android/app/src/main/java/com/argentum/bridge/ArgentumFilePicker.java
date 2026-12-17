// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum.bridge;

import android.app.Activity;
import android.content.ClipData;
import android.content.ContentResolver;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.provider.OpenableColumns;

import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.List;

/**
 * Attach files to a message. Opens the system document picker, which grants
 * Argentum read access only to the files the owner chooses. Each chosen file
 * is copied once, bounded, into Argentum's private cache with its own name, and
 * Rust reads it from there and deletes it. No grant is kept.
 */
public final class ArgentumFilePicker {
    static final int REQUEST_FILES = 4109;
    /** One file over this is skipped. Rust applies the same limits again. */
    private static final long MAX_FILE_BYTES = 5L * 1024 * 1024;
    private static final int MAX_FILES = 8;
    private static final String CACHE_DIRECTORY = "attach";

    private static final Object LOCK = new Object();
    private static String pickedFiles;

    private ArgentumFilePicker() {}

    /** Opens the picker. Files left from an earlier pick are removed first. */
    public static boolean requestFiles(Activity activity) {
        File directory = new File(activity.getCacheDir(), CACHE_DIRECTORY);
        deleteTree(directory);
        synchronized (LOCK) {
            pickedFiles = null;
        }
        try {
            Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
            intent.addCategory(Intent.CATEGORY_OPENABLE);
            intent.setType("*/*");
            intent.putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true);
            activity.startActivityForResult(intent, REQUEST_FILES);
            return true;
        } catch (RuntimeException exception) {
            return false;
        }
    }

    /** Handles only this class's own request. Other results return false. */
    public static boolean onActivityResult(
            Activity activity, int requestCode, int resultCode, Intent data) {
        if (requestCode != REQUEST_FILES) {
            return false;
        }
        final List<Uri> uris = new ArrayList<>();
        if (resultCode == Activity.RESULT_OK && data != null) {
            ClipData clip = data.getClipData();
            if (clip != null) {
                for (int index = 0; index < clip.getItemCount() && uris.size() < MAX_FILES; index++) {
                    uris.add(clip.getItemAt(index).getUri());
                }
            } else if (data.getData() != null) {
                uris.add(data.getData());
            }
        }
        if (uris.isEmpty()) {
            synchronized (LOCK) {
                pickedFiles = "cancel";
            }
            return true;
        }
        final ContentResolver resolver = activity.getContentResolver();
        final File directory = new File(activity.getCacheDir(), CACHE_DIRECTORY);
        Thread copier = new Thread(() -> {
            StringBuilder result = new StringBuilder("ok");
            int slot = 0;
            for (Uri uri : uris) {
                File copied = copyOne(resolver, uri, new File(directory, Integer.toString(slot)));
                if (copied != null) {
                    result.append('\n').append(copied.getAbsolutePath());
                }
                slot++;
            }
            synchronized (LOCK) {
                pickedFiles = result.toString();
            }
        }, "argentum-file-copy");
        copier.start();
        return true;
    }

    private static File copyOne(ContentResolver resolver, Uri uri, File slot) {
        String name = displayName(resolver, uri);
        if (!slot.mkdirs() && !slot.isDirectory()) {
            return null;
        }
        File target = new File(slot, name);
        long copied = 0;
        try (InputStream in = resolver.openInputStream(uri);
                OutputStream out = new FileOutputStream(target)) {
            if (in == null) {
                return null;
            }
            byte[] buffer = new byte[64 * 1024];
            int read;
            while ((read = in.read(buffer)) >= 0) {
                copied += read;
                if (copied > MAX_FILE_BYTES) {
                    // Too large: keep the first bytes so Rust can name the size
                    // limit, but never copy more than one byte past it.
                    out.write(buffer, 0, read);
                    break;
                }
                out.write(buffer, 0, read);
            }
            return target;
        } catch (java.io.IOException | RuntimeException exception) {
            target.delete();
            return null;
        }
    }

    /** The file's own name, reduced to a safe single path component. */
    private static String displayName(ContentResolver resolver, Uri uri) {
        String name = null;
        try (Cursor cursor = resolver.query(
                uri, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (cursor != null && cursor.moveToFirst()) {
                name = cursor.getString(0);
            }
        } catch (RuntimeException ignored) {
            // The name is only for display.
        }
        if (name == null) {
            name = "file";
        }
        name = name.replace('/', '_').replace('\\', '_').replace('\0', '_').trim();
        if (name.isEmpty() || name.equals(".") || name.equals("..")) {
            name = "file";
        }
        return name.length() > 120 ? name.substring(0, 120) : name;
    }

    /**
     * Returns and clears the last result: null while none is waiting,
     * "cancel", or "ok" followed by one copied file path per line.
     */
    public static String takePickedFiles() {
        synchronized (LOCK) {
            String result = pickedFiles;
            pickedFiles = null;
            return result;
        }
    }

    private static void deleteTree(File file) {
        File[] children = file.listFiles();
        if (children != null) {
            for (File child : children) {
                deleteTree(child);
            }
        }
        file.delete();
    }
}
