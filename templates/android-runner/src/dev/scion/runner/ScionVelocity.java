package dev.scion.runner;

import android.os.Build;
import android.view.MotionEvent;

/**
 * Release velocity from every touch sample, mirroring {@code scion_layout::motion::VelocityTracker}
 * (same window, gap and sample constants; the runner contract tests keep them in sync).
 *
 * <p>Android batches several digitizer samples into each {@code ACTION_MOVE} on 120Hz-360Hz touch
 * panels; {@link #addMovement} drains that history ({@code getHistoricalX/Y} with each sample's
 * own timestamp, in nanoseconds on API 34+) before the current position. The velocity is the
 * slope of a least-squares line through the last {@link #HORIZON_S} seconds, so a flick reads
 * the same at any display or touch rate and one noisy sample cannot spike it.
 */
final class ScionVelocity {
    static final double HORIZON_S = 0.100;
    static final double STOP_GAP_S = 0.040;
    static final int MAX_SAMPLES = 32;

    private final double[] times = new double[MAX_SAMPLES];
    private final float[] xs = new float[MAX_SAMPLES];
    private final float[] ys = new float[MAX_SAMPLES];
    private int count;

    void reset() {
        count = 0;
    }

    int size() {
        return count;
    }

    void add(double timeS, float x, float y) {
        if (count > 0) {
            double last = times[count - 1];
            if (timeS < last) {
                return;
            }
            if (timeS - last > STOP_GAP_S) {
                count = 0;
            }
        }
        if (count == MAX_SAMPLES) {
            drop(1);
        }
        times[count] = timeS;
        xs[count] = x;
        ys[count] = y;
        count++;
        int stale = 0;
        while (stale < count && times[stale] < timeS - HORIZON_S) {
            stale++;
        }
        drop(stale);
    }

    private void drop(int n) {
        if (n <= 0) {
            return;
        }
        System.arraycopy(times, n, times, 0, count - n);
        System.arraycopy(xs, n, xs, 0, count - n);
        System.arraycopy(ys, n, ys, 0, count - n);
        count -= n;
    }

    /**
     * Adds every historical sample of {@code e}, then its current one. With {@code raw}, positions
     * are in screen coordinates (stable while the touched view itself moves).
     */
    void addMovement(MotionEvent e, boolean raw) {
        addMovement(e, raw, 0);
    }

    /** The same for the finger at {@code index}. */
    void addMovement(MotionEvent e, boolean raw, int index) {
        // The screen and the view are as far from each other for every finger.
        float dx = raw ? e.getRawX() - e.getX() : 0f;
        float dy = raw ? e.getRawY() - e.getY() : 0f;
        for (int i = 0; i < e.getHistorySize(); i++) {
            double t = Build.VERSION.SDK_INT >= 34
                    ? e.getHistoricalEventTimeNanos(i) / 1e9
                    : e.getHistoricalEventTime(i) / 1e3;
            add(t, e.getHistoricalX(index, i) + dx, e.getHistoricalY(index, i) + dy);
        }
        double now = Build.VERSION.SDK_INT >= 34 ? e.getEventTimeNanos() / 1e9 : e.getEventTime() / 1e3;
        add(now, e.getX(index) + dx, e.getY(index) + dy);
    }

    /** {@code [vx, vy]} in pixels per second; zero with fewer than two samples. */
    float[] velocity() {
        if (count < 2) {
            return new float[] {0f, 0f};
        }
        double t0 = times[count - 1];
        double meanT = 0;
        for (int i = 0; i < count; i++) {
            meanT += times[i] - t0;
        }
        meanT /= count;
        double varT = 0;
        for (int i = 0; i < count; i++) {
            double d = times[i] - t0 - meanT;
            varT += d * d;
        }
        if (varT <= 1e-12) {
            return new float[] {0f, 0f};
        }
        return new float[] {slope(xs, t0, meanT, varT), slope(ys, t0, meanT, varT)};
    }

    private float slope(float[] pos, double t0, double meanT, double varT) {
        double mean = 0;
        for (int i = 0; i < count; i++) {
            mean += pos[i];
        }
        mean /= count;
        double cov = 0;
        for (int i = 0; i < count; i++) {
            cov += (times[i] - t0 - meanT) * (pos[i] - mean);
        }
        return (float) (cov / varT);
    }
}
