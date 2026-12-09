package dev.scion.runner;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.RectF;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.hardware.Sensor;
import android.hardware.SensorEvent;
import android.hardware.SensorEventListener;
import android.hardware.SensorManager;
import android.os.Build;
import android.os.Debug;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.SystemClock;
import android.view.Display;
import android.view.FrameMetrics;
import android.view.Gravity;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;

/**
 * Debug / {@code devtools} builds only: frame telemetry, the {@code ScionPerfOverlay} HUD and
 * tap-to-inspect for Android. Installed by {@link ScionActivity} when the Rust library reports
 * {@code nativeDevtoolsEnabled()}, so release apps never construct it.
 *
 * <ul>
 *   <li>Every {@code Choreographer} frame closes one Rust frame sample: the budget is the display
 *       refresh period, the interval is the time since the previous frame, memory is native heap
 *       plus used Java heap.
 *   <li>{@code Window.OnFrameMetricsAvailableListener} (API 24+) adds the hardware
 *       {@code TOTAL_DURATION}, {@code LAYOUT_MEASURE_DURATION} and {@code DRAW_DURATION}.
 *   <li>The HUD is a draggable view on the decor view, outside the Rust-managed root, toggled by
 *       a shake, a three-finger tap, {@code scion devtools}, or the {@code scion.perf_overlay}
 *       launch extra.
 * </ul>
 */
final class ScionDevtools implements SensorEventListener {
    private static final long HUD_REFRESH_MS = 250;
    private static final float SHAKE_G = 2.6f;

    private final ScionActivity activity;
    private final ScionViewMounter mounter;
    private final FrameLayout decor;
    private final float density;
    private final Handler main;
    private HandlerThread metricsThread;
    private Object metricsListener;
    private HudView hud;
    private long lastFrameNanos;
    private long lastHudMs;
    private long lastShakeMs;
    private long lastThreeFingerMs;
    private long rss;
    private int frames;
    private long highlighted;
    private View[] highlight;

    ScionDevtools(ScionActivity activity, ScionViewMounter mounter, Handler main) {
        this.activity = activity;
        this.mounter = mounter;
        this.main = main;
        this.decor = (FrameLayout) activity.getWindow().getDecorView();
        this.density = activity.getResources().getDisplayMetrics().density;
    }

    void resume() {
        SensorManager sensors = (SensorManager) activity.getSystemService(Context.SENSOR_SERVICE);
        if (sensors != null) {
            Sensor accel = sensors.getDefaultSensor(Sensor.TYPE_ACCELEROMETER);
            if (accel != null) {
                sensors.registerListener(this, accel, SensorManager.SENSOR_DELAY_UI);
            }
        }
        if (Build.VERSION.SDK_INT >= 24 && metricsListener == null) {
            metricsThread = new HandlerThread("scion-frame-metrics");
            metricsThread.start();
            android.view.Window.OnFrameMetricsAvailableListener listener =
                    (window, metrics, dropped) -> {
                        long total = metrics.getMetric(FrameMetrics.TOTAL_DURATION);
                        long layout = metrics.getMetric(FrameMetrics.LAYOUT_MEASURE_DURATION);
                        long draw = metrics.getMetric(FrameMetrics.DRAW_DURATION);
                        long sync = metrics.getMetric(FrameMetrics.SYNC_DURATION);
                        // Telemetry is recorded on the UI thread (it closes the frame being built).
                        main.post(() -> activity.nativeFrameMetrics(total, layout, draw, sync));
                    };
            activity.getWindow().addOnFrameMetricsAvailableListener(listener, new Handler(metricsThread.getLooper()));
            metricsListener = listener;
        }
    }

    void pause() {
        SensorManager sensors = (SensorManager) activity.getSystemService(Context.SENSOR_SERVICE);
        if (sensors != null) {
            sensors.unregisterListener(this);
        }
        if (Build.VERSION.SDK_INT >= 24 && metricsListener != null) {
            activity.getWindow().removeOnFrameMetricsAvailableListener(
                    (android.view.Window.OnFrameMetricsAvailableListener) metricsListener);
            metricsListener = null;
            metricsThread.quitSafely();
        }
        lastFrameNanos = 0;
    }

    /** The pump restarted after an idle stop: the next interval is not a dropped frame. */
    void resetClock() {
        lastFrameNanos = 0;
    }

    /** One {@code Choreographer} frame: closes the Rust frame, then refreshes HUD / highlight. */
    void onFrame(long frameTimeNanos) {
        // The budget is the refresh rate of the mode this frame ran in, whatever the panel.
        Display display = activity.getWindowManager().getDefaultDisplay();
        float hz = display != null ? display.getRefreshRate() : ScionViewMounter.maxHz;
        long budget = (long) (1_000_000_000L / Math.max(hz, 1f));
        long dt = lastFrameNanos > 0 ? frameTimeNanos - lastFrameNanos : 0;
        lastFrameNanos = frameTimeNanos;
        if (frames++ % 30 == 0) {
            Runtime rt = Runtime.getRuntime();
            rss = Debug.getNativeHeapAllocatedSize() + (rt.totalMemory() - rt.freeMemory());
        }
        activity.nativeFrameTelemetry(frameTimeNanos, dt, budget, rss);
        long now = SystemClock.uptimeMillis();
        if (now - lastHudMs >= HUD_REFRESH_MS) {
            lastHudMs = now;
            refreshHud();
            refreshHighlight();
        }
    }

    private void refreshHud() {
        float[] s = activity.nativeHudSnapshot();
        boolean visible = s.length > 0 && s[0] > 0.5f;
        if (!visible) {
            if (hud != null) {
                decor.removeView(hud);
                hud = null;
            }
            return;
        }
        if (hud == null) {
            hud = new HudView(activity, density);
            FrameLayout.LayoutParams lp =
                    new FrameLayout.LayoutParams(
                            (int) (240 * density), (int) (86 * density), Gravity.TOP | Gravity.START);
            int top = 0;
            if (Build.VERSION.SDK_INT >= 23 && decor.getRootWindowInsets() != null) {
                top = decor.getRootWindowInsets().getStableInsetTop();
            }
            lp.setMargins((int) (12 * density), top + (int) (6 * density), 0, 0);
            hud.setLayoutParams(lp);
            hud.setContentDescription("Scion performance overlay");
            decor.addView(hud);
        }
        hud.update(s);
        hud.bringToFront();
    }

    private void refreshHighlight() {
        long selected = activity.nativeInspectMode() ? activity.nativeSelectedNode() : 0;
        if (selected == 0) {
            clearHighlight();
            return;
        }
        if (selected != highlighted) {
            View view = mounter.viewForNode(selected);
            if (view != null) {
                float[] boxes = activity.nativeInspectNode(selected, view.getClass().getName());
                showHighlight(selected, view, boxes);
            }
        }
    }

    /** Consumes three-finger taps (HUD toggle) and, in inspect mode, single taps. */
    boolean interceptTouch(MotionEvent ev) {
        if (ev.getActionMasked() == MotionEvent.ACTION_POINTER_DOWN && ev.getPointerCount() == 3) {
            long now = SystemClock.uptimeMillis();
            if (now - lastThreeFingerMs > 600) {
                lastThreeFingerMs = now;
                activity.nativeToggleOverlay();
                lastHudMs = 0;
            }
            return false;
        }
        if (!activity.nativeInspectMode()) {
            return false;
        }
        if (hud != null && isInside(hud, ev.getRawX(), ev.getRawY())) {
            return false;
        }
        if (ev.getActionMasked() == MotionEvent.ACTION_UP) {
            long node = mounter.nodeAt(ev.getRawX(), ev.getRawY());
            View view = node != 0 ? mounter.viewForNode(node) : null;
            if (view != null) {
                float[] boxes = activity.nativeInspectNode(node, view.getClass().getName());
                showHighlight(node, view, boxes);
            }
        }
        return true;
    }

    private static boolean isInside(View v, float rawX, float rawY) {
        int[] at = new int[2];
        v.getLocationOnScreen(at);
        return rawX >= at[0] && rawX < at[0] + v.getWidth() && rawY >= at[1] && rawY < at[1] + v.getHeight();
    }

    private View box(int color) {
        View v = new View(activity);
        GradientDrawable d = new GradientDrawable();
        d.setColor((color & 0x00FFFFFF) | 0x22000000);
        d.setStroke((int) Math.max(1, 1.5f * density), color);
        v.setBackground(d);
        v.setClickable(false);
        v.setFocusable(false);
        return v;
    }

    private void showHighlight(long node, View view, float[] boxes) {
        clearHighlight();
        int[] at = new int[2];
        int[] origin = new int[2];
        view.getLocationOnScreen(at);
        decor.getLocationOnScreen(origin);
        float x = at[0] - origin[0], y = at[1] - origin[1], w = view.getWidth(), h = view.getHeight();
        float d = density;
        float[] p = boxes.length >= 8 ? boxes : new float[8];
        highlight = new View[] {box(0xFFFF9F0A), box(0xFF0A84FF), box(0xFF34C759)};
        place(highlight[0], x - p[7] * d, y - p[4] * d, w + (p[5] + p[7]) * d, h + (p[4] + p[6]) * d);
        place(highlight[1], x, y, w, h);
        place(highlight[2], x + p[3] * d, y + p[0] * d, w - (p[1] + p[3]) * d, h - (p[0] + p[2]) * d);
        highlighted = node;
        if (hud != null) {
            hud.bringToFront();
        }
    }

    private void place(View v, float x, float y, float w, float h) {
        FrameLayout.LayoutParams lp =
                new FrameLayout.LayoutParams(Math.max(0, Math.round(w)), Math.max(0, Math.round(h)));
        lp.leftMargin = Math.round(x);
        lp.topMargin = Math.round(y);
        decor.addView(v, lp);
    }

    private void clearHighlight() {
        if (highlight != null) {
            for (View v : highlight) {
                decor.removeView(v);
            }
            highlight = null;
        }
        highlighted = 0;
    }

    @Override
    public void onSensorChanged(SensorEvent event) {
        float gx = event.values[0] / SensorManager.GRAVITY_EARTH;
        float gy = event.values[1] / SensorManager.GRAVITY_EARTH;
        float gz = event.values[2] / SensorManager.GRAVITY_EARTH;
        double g = Math.sqrt(gx * gx + gy * gy + gz * gz);
        long now = SystemClock.uptimeMillis();
        if (g > SHAKE_G && now - lastShakeMs > 1000) {
            lastShakeMs = now;
            activity.nativeToggleOverlay();
            lastHudMs = 0;
        }
    }

    @Override
    public void onAccuracyChanged(Sensor sensor, int accuracy) {}

    /** The HUD pill: FPS, drops, RAM, a 60-frame sparkline and the Rust / mount stage times. */
    static final class HudView extends View {
        private static final int[] HEALTH = {0xFF34C759, 0xFFFF9F0A, 0xFFFF453A};
        private final Paint bg = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint text = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint small = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint bar = new Paint();
        private final RectF rect = new RectF();
        private final float d;
        private float[] snapshot = new float[0];
        private float downX, downY, startX, startY;

        HudView(Context context, float density) {
            super(context);
            d = density;
            bg.setColor(0xD00B0B0F);
            text.setColor(Color.WHITE);
            text.setTypeface(Typeface.MONOSPACE);
            text.setTextSize(12 * d);
            small.setColor(Color.WHITE);
            small.setTypeface(Typeface.MONOSPACE);
            small.setTextSize(10 * d);
            setElevation(12 * d);
        }

        void update(float[] s) {
            snapshot = s;
            invalidate();
        }

        @Override
        protected void onDraw(Canvas c) {
            rect.set(0, 0, getWidth(), getHeight());
            c.drawRoundRect(rect, 16 * d, 16 * d, bg);
            float[] s = snapshot;
            if (s.length < 11) {
                return;
            }
            float active = s[9] > 0 ? s[9] : s[8];
            float budgetMs = 1000f / Math.max(active, 1f);
            c.drawText(String.format(java.util.Locale.US, "%.0f / %.0f Hz  %d drop  %.0fMB", s[2], s[8], (int) s[3], s[7]), 10 * d, 19 * d, text);
            c.drawText(String.format(java.util.Locale.US, "budget %.2fms  jank >%.2fms", budgetMs, budgetMs * 1.15f), 10 * d, 63 * d, small);
            String detail = s[4] < 1
                    ? "Rust+Taffy idle  Mount idle"
                    : String.format(java.util.Locale.US, "Rust+Taffy %.0fµs  Mount %.2fms", s[5], s[6]);
            c.drawText(detail, 10 * d, 78 * d, small);
            int n = (int) s[10];
            float left = 10 * d, top = 26 * d, w = getWidth() - 20 * d, h = 24 * d, slot = w / 60f;
            for (int i = 0; i < n && 11 + n + i < s.length; i++) {
                float height = s[11 + i] * h;
                bar.setColor(HEALTH[Math.min(2, Math.max(0, (int) s[11 + n + i]))]);
                float x = left + (60 - n + i) * slot;
                c.drawRect(x, top + h - height, x + Math.max(slot - d, 1), top + h, bar);
            }
        }

        @Override
        public boolean onTouchEvent(MotionEvent ev) {
            switch (ev.getActionMasked()) {
                case MotionEvent.ACTION_DOWN:
                    downX = ev.getRawX();
                    downY = ev.getRawY();
                    startX = getTranslationX();
                    startY = getTranslationY();
                    return true;
                case MotionEvent.ACTION_MOVE:
                    setTranslationX(startX + ev.getRawX() - downX);
                    setTranslationY(startY + ev.getRawY() - downY);
                    return true;
                default:
                    return true;
            }
        }
    }
}
