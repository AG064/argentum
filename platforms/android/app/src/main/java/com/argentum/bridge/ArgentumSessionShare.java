// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum.bridge;

import android.app.Activity;
import android.content.ClipData;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;

import java.io.File;

/**
 * Opens the share sheet for a chat that was written to a file. Only the latest file is
 * kept. Nothing leaves the phone until the owner picks where it goes.
 */
public final class ArgentumSessionShare {
    private ArgentumSessionShare() {}

    /** Where the chats are written to. */
    public static File folder(Context context) {
        return ArgentumExportProvider.folder(context);
    }

    public static boolean share(Activity activity, File file) {
        String name = file.getName();
        File folder = folder(activity);
        if (!ArgentumExportProvider.isExportName(name)
                || !new File(folder, name).equals(file) || !file.isFile()) {
            return false;
        }
        File[] all = folder.listFiles();
        if (all != null) {
            for (File other : all) {
                if (!other.equals(file)) {
                    other.delete();
                }
            }
        }
        Uri uri = ArgentumExportProvider.uriFor(activity, name);
        Intent send = new Intent(Intent.ACTION_SEND)
                .setType(ArgentumExportProvider.MIME_TYPE)
                .putExtra(Intent.EXTRA_STREAM, uri)
                .putExtra(Intent.EXTRA_TITLE, name)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        send.setClipData(ClipData.newRawUri(name, uri));
        try {
            activity.startActivity(Intent.createChooser(send, null)
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION));
            return true;
        } catch (RuntimeException exception) {
            return false;
        }
    }
}
