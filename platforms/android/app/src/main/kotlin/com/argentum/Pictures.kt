// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.LruCache
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.unit.Dp

/** The pictures of the core, made as small as they are shown. */
object Pictures {
    private const val KEPT_BYTES = 48 * 1024 * 1024
    private const val WIDEST = 4096
    private val kept = object : LruCache<String, Bitmap>(KEPT_BYTES) {
        override fun sizeOf(key: String, value: Bitmap) = value.allocationByteCount
    }

    /** Not for the main thread. */
    fun read(name: String, most: Dp): ImageBitmap? {
        val key = "$name:${most.value}"
        kept.get(key)?.let { return it.asImageBitmap() }
        val bytes = Core.picture(name) ?: return null
        val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, size)
        if (size.outWidth <= 0 || size.outHeight <= 0) return null
        // Four pixels to a dp is as fine as a screen gets.
        val wanted = (most.value * 4).toInt().coerceAtMost(WIDEST)
        var by = 1
        while (maxOf(size.outWidth, size.outHeight) / (by * 2) >= wanted) by *= 2
        val picture = BitmapFactory.decodeByteArray(
            bytes,
            0,
            bytes.size,
            BitmapFactory.Options().apply { inSampleSize = by },
        ) ?: return null
        kept.put(key, picture)
        return picture.asImageBitmap()
    }
}
