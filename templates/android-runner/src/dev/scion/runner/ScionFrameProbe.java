package dev.scion.runner;

import android.app.Activity;
import android.os.Build;
import android.util.Log;
import android.view.Choreographer;
import android.view.Display;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Locale;

/**
 * Java port of {@code benchmarks/compare/android_probe/ScionFrameProbe.kt} for the zero-Gradle
 * Android runner: a main-looper {@link Choreographer.FrameCallback} recording consecutive vsync
 * intervals over the exact same 2 s warm-up + measured window and JSON schema as
 * {@code ScionFrameProbe.kt} (Flutter / React Native) and {@code ScionFrameProbe.swift} (iOS).
 */
final class ScionFrameProbe {
    private static final String TAG = "ScionBench";
    private static final double WARMUP_S = 2.0;
    private static final double JANK_FACTOR = 1.15;

    private static Choreographer.FrameCallback activeCallback;

    private ScionFrameProbe() {}

    static void start(
            final Activity activity,
            final String framework,
            final String scenario,
            final double seconds) {
        if (scenario == null || scenario.isEmpty()) {
            return;
        }
        final double measuredSeconds = seconds > 0.0 ? seconds : 10.0;
        stop();

        final ArrayList<Double> intervals = new ArrayList<>(1024);
        final ArrayList<Double> budgets = new ArrayList<>(1024);
        final long[] state = new long[] {-1L, -1L}; // [startedNanos, lastNanos]
        final boolean[] done = new boolean[] {false};

        Choreographer.FrameCallback cb =
                new Choreographer.FrameCallback() {
                    @Override
                    public void doFrame(long frameTimeNanos) {
                        if (done[0]) {
                            return;
                        }
                        if (state[0] < 0L) {
                            state[0] = frameTimeNanos;
                        }
                        double elapsedS = (frameTimeNanos - state[0]) / 1_000_000_000.0;
                        if (elapsedS >= WARMUP_S && state[1] > 0L) {
                            double intervalMs = (frameTimeNanos - state[1]) / 1_000_000.0;
                            intervals.add(intervalMs);
                            budgets.add(1000.0 / currentRefreshHz(activity));
                        }
                        state[1] = frameTimeNanos;
                        if (elapsedS >= WARMUP_S + measuredSeconds) {
                            done[0] = true;
                            activeCallback = null;
                            report(framework, scenario, intervals, budgets);
                        } else {
                            Choreographer.getInstance().postFrameCallback(this);
                        }
                    }
                };
        activeCallback = cb;
        Choreographer.getInstance().postFrameCallback(cb);
    }

    static void stop() {
        if (activeCallback != null) {
            Choreographer.getInstance().removeFrameCallback(activeCallback);
            activeCallback = null;
        }
    }

    @SuppressWarnings("deprecation")
    private static double currentRefreshHz(Activity activity) {
        Display display =
                Build.VERSION.SDK_INT >= 30
                        ? activity.getDisplay()
                        : activity.getWindowManager().getDefaultDisplay();
        float hz = display != null ? display.getRefreshRate() : 60f;
        return hz >= 1f ? hz : 60.0;
    }

    private static double at(ArrayList<Double> sorted, double p) {
        if (sorted.isEmpty()) {
            return 0.0;
        }
        int idx = Math.min(sorted.size() - 1, Math.max(0, (int) Math.ceil(p * sorted.size()) - 1));
        return sorted.get(idx);
    }

    private static void report(
            String framework,
            String scenario,
            ArrayList<Double> intervals,
            ArrayList<Double> budgets) {
        ArrayList<Double> sortedBudgets = new ArrayList<>(budgets);
        Collections.sort(sortedBudgets);
        double budget =
                sortedBudgets.isEmpty() ? 16.667 : sortedBudgets.get(sortedBudgets.size() / 2);
        ArrayList<Double> sortedIntervals = new ArrayList<>(intervals);
        Collections.sort(sortedIntervals);
        int dropped = 0;
        double threshold = budget * JANK_FACTOR;
        for (double v : intervals) {
            if (v > threshold) {
                dropped++;
            }
        }
        String safeScenario = scenario.replace("\"", "").replace("\\", "");
        String json =
                String.format(
                        Locale.US,
                        "{\"framework\":\"%s\",\"scenario\":\"%s\",\"probe\":\"Choreographer\","
                                + "\"hz\":%d,\"frames\":%d,"
                                + "\"interval_ms\":{\"p50\":%.3f,\"p95\":%.3f,\"p99\":%.3f,\"p999\":%.3f},"
                                + "\"dropped\":%d}",
                        framework,
                        safeScenario,
                        Math.round(1000.0 / budget),
                        intervals.size(),
                        at(sortedIntervals, 0.5),
                        at(sortedIntervals, 0.95),
                        at(sortedIntervals, 0.99),
                        at(sortedIntervals, 0.999),
                        dropped);
        String line = "SCION_FRAMES " + json;
        Log.i(TAG, line);
        System.err.println(line);
    }
}
