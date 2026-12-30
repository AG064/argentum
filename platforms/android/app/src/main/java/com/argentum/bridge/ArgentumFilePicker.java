// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum.bridge;

import android.content.ContentResolver;
import android.content.Context;
import android.database.Cursor;
import android.net.Uri;
import android.provider.OpenableColumns;

import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.Consumer;

/**
 * Files for a message. The pickers of Android grant read access only to what the owner
 * chooses. Each file is copied once, with a limit, into Argentum's private cache with
 * its own name, and Rust reads it from there and deletes it. No grant is kept.
 */
public final class ArgentumFilePicker {
    public static final int MAX_FILES = 8;
    /** One file over this is refused. Rust applies the same limits again. */
    private static final long MAX_FILE_BYTES = 5L * 1024 * 1024;
    private static final String CACHE_DIRECTORY = "attach";
    private static final AtomicInteger NEXT = new AtomicInteger();

    private ArgentumFilePicker() {}

    /** Copies the files on a thread of its own and hands over where they are. */
    public static void copy(Context context, List<Uri> chosen, Consumer<List<String>> done) {
        ContentResolver resolver = context.getContentResolver();
        File directory = new File(context.getCacheDir(), CACHE_DIRECTORY);
        List<Uri> uris = chosen.subList(0, Math.min(chosen.size(), MAX_FILES));
        new Thread(() -> {
            // Folders are left when a file was not read, for example after a crash.
            if (NEXT.get() == 0) {
                deleteTree(directory);
            }
            List<String> copied = new ArrayList<>();
            for (Uri uri : uris) {
                File slot = new File(directory, Integer.toString(NEXT.incrementAndGet()));
                File file = copyOne(resolver, uri, slot);
                if (file != null) {
                    copied.add(file.getAbsolutePath());
                }
            }
            done.accept(copied);
        }, "argentum-file-copy").start();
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
