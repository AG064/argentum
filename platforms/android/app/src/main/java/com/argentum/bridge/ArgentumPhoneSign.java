// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

package com.argentum.bridge;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.os.SystemClock;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.WindowManager;
import android.widget.TextView;

/**
 * Shows that Argentum uses the phone: a red frame around the screen, a ring on the
 * control in use, a cursor that goes from control to control and says what the agent
 * does, and a Stop button in the status bar. All but the button let every touch
 * through. All methods are for the main thread.
 */
final class ArgentumPhoneSign {
    static final String FRAME = "Argentum phone use frame";
    private static final int RED = Color.rgb(0xD2, 0x20, 0x2E);
    private static final long RING_MS = 900;
    /** How long the cursor takes to the next control. No step waits for it. */
    private static final long GLIDE_MS = 110;

    private final Context context;
    private final Runnable stop;
    private Frame frame;
    private TextView button;

    ArgentumPhoneSign(Context context, Runnable stop) {
        this.context = context;
        this.stop = stop;
    }

    /** Shows the sign. The ring and the cursor go to a place on the screen when one is given. */
    void show(Rect place, String words) {
        if (frame == null) {
            WindowManager windows = context.getSystemService(WindowManager.class);
            Frame newFrame = new Frame(context);
            TextView newButton = button();
            try {
                windows.addView(newFrame, layout(
                        FRAME,
                        WindowManager.LayoutParams.MATCH_PARENT,
                        WindowManager.LayoutParams.MATCH_PARENT,
                        WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE));
                frame = newFrame;
                windows.addView(newButton, layout(
                        "Argentum phone use stop",
                        WindowManager.LayoutParams.WRAP_CONTENT,
                        statusBarHeight(),
                        0));
                button = newButton;
            } catch (RuntimeException exception) {
                hide();
                return;
            }
        }
        frame.say(words);
        if (place != null) {
            frame.ring(place);
        }
    }

    void hide() {
        WindowManager windows = context.getSystemService(WindowManager.class);
        for (View view : new View[] {frame, button}) {
            if (view != null) {
                try {
                    windows.removeViewImmediate(view);
                } catch (RuntimeException exception) {
                    // Android took it away with the service.
                }
            }
        }
        frame = null;
        button = null;
    }

    private static WindowManager.LayoutParams layout(
            String title, int width, int height, int flags) {
        WindowManager.LayoutParams layout = new WindowManager.LayoutParams(
                width,
                height,
                WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
                WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE
                        | WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN
                        | WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS
                        | flags,
                PixelFormat.TRANSLUCENT);
        layout.gravity = Gravity.TOP | Gravity.START;
        layout.setTitle(title);
        layout.layoutInDisplayCutoutMode = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R
                ? WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
                : WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
        return layout;
    }

    /** Over the clock in the status bar, so it covers nothing of an application. */
    private TextView button() {
        TextView view = new TextView(context);
        view.setText(com.argentum.R.string.phone_use_stop);
        view.setContentDescription(context.getString(com.argentum.R.string.phone_use_stop_about));
        view.setTextColor(Color.WHITE);
        view.setTextSize(TypedValue.COMPLEX_UNIT_DIP, 12);
        view.setSingleLine();
        view.setGravity(Gravity.CENTER);
        view.setPadding(dp(14), 0, dp(14), 0);
        GradientDrawable back = new GradientDrawable();
        back.setColor(RED);
        float round = dp(12);
        back.setCornerRadii(new float[] {0, 0, 0, 0, round, round, 0, 0});
        view.setBackground(back);
        view.setOnClickListener(clicked -> stop.run());
        return view;
    }

    private int statusBarHeight() {
        int id = context.getResources().getIdentifier("status_bar_height", "dimen", "android");
        int height = id == 0 ? 0 : context.getResources().getDimensionPixelSize(id);
        return Math.max(height, dp(24));
    }

    private int dp(int value) {
        return Math.round(value * context.getResources().getDisplayMetrics().density);
    }

    private static final class Frame extends View {
        private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final float density;
        private final Path arrow = new Path();
        private Rect ring;
        private long ringUntil;
        private String words = "";
        /** Where the cursor comes from and goes to, on the screen. */
        private float fromX;
        private float fromY;
        private float toX = -1;
        private float toY = -1;
        private long movedAt;

        Frame(Context context) {
            super(context);
            density = context.getResources().getDisplayMetrics().density;
            paint.setStyle(Paint.Style.STROKE);
            paint.setColor(RED);
            paint.setTextSize(12 * density);
            paint.setTypeface(Typeface.DEFAULT_BOLD);
            float[] points = {0, 0, 0, 20, 4.9f, 15.6f, 8.4f, 23, 11.8f, 21.4f, 8.4f, 14.2f, 14.8f, 14.2f};
            arrow.moveTo(points[0], points[1]);
            for (int index = 2; index < points.length; index += 2) {
                arrow.lineTo(points[index] * density, points[index + 1] * density);
            }
            arrow.close();
            setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
        }

        void say(String text) {
            words = text;
            invalidate();
        }

        /** How much of the way the cursor has gone. Fast at first and soft at the end. */
        private float gone() {
            float left = 1 - Math.min(1f, (SystemClock.uptimeMillis() - movedAt) / (float) GLIDE_MS);
            return 1 - left * left * left;
        }

        private void cursor(Canvas canvas, int left, int top) {
            float x = fromX + (toX - fromX) * gone() - left;
            float y = fromY + (toY - fromY) * gone() - top;
            canvas.save();
            canvas.translate(x, y);
            paint.setStyle(Paint.Style.STROKE);
            paint.setStrokeJoin(Paint.Join.ROUND);
            paint.setStrokeWidth(3 * density);
            paint.setColor(Color.WHITE);
            canvas.drawPath(arrow, paint);
            paint.setStyle(Paint.Style.FILL);
            paint.setColor(RED);
            canvas.drawPath(arrow, paint);
            canvas.restore();
            if (!words.isEmpty()) {
                float room = getWidth() - 16 * density;
                String shown = words;
                int count = paint.breakText(words, true, room - 20 * density, null);
                if (count < words.length()) {
                    shown = words.substring(0, Math.max(0, count - 1)) + "\u2026";
                }
                float wide = paint.measureText(shown) + 20 * density;
                float high = 24 * density;
                // Counted for the goal, so the words do not change side on the way.
                float shiftX = Math.min(14 * density,
                        getWidth() - 8 * density - wide - (toX - left));
                float shiftY = toY - top + 28 * density + high > getHeight()
                        ? -high - 6 * density : 26 * density;
                canvas.drawRoundRect(x + shiftX, y + shiftY, x + shiftX + wide, y + shiftY + high,
                        high / 2, high / 2, paint);
                paint.setColor(Color.WHITE);
                canvas.drawText(shown, x + shiftX + 10 * density,
                        y + shiftY + high / 2 - (paint.ascent() + paint.descent()) / 2, paint);
                paint.setColor(RED);
            }
            paint.setStyle(Paint.Style.STROKE);
            if (gone() < 1) {
                postInvalidateOnAnimation();
            }
        }

        void ring(Rect place) {
            ring = place;
            float part = gone();
            boolean first = toX < 0;
            fromX = first ? place.exactCenterX() : fromX + (toX - fromX) * part;
            fromY = first ? place.exactCenterY() : fromY + (toY - fromY) * part;
            toX = place.exactCenterX();
            toY = place.exactCenterY();
            movedAt = SystemClock.uptimeMillis();
            ringUntil = SystemClock.uptimeMillis() + RING_MS;
            invalidate();
            postInvalidateDelayed(RING_MS + 1);
        }

        @Override
        protected void onDraw(Canvas canvas) {
            float wide = 3 * density;
            paint.setStrokeWidth(wide);
            canvas.drawRect(
                    wide / 2, wide / 2, getWidth() - wide / 2, getHeight() - wide / 2, paint);
            int[] at = new int[2];
            getLocationOnScreen(at);
            if (ring != null && SystemClock.uptimeMillis() < ringUntil) {
                float out = 2 * density;
                paint.setStrokeWidth(2 * density);
                canvas.drawRoundRect(
                        ring.left - at[0] - out, ring.top - at[1] - out,
                        ring.right - at[0] + out, ring.bottom - at[1] + out,
                        6 * density, 6 * density, paint);
            }
            if (toX >= 0) {
                cursor(canvas, at[0], at[1]);
            }
        }
    }
}
