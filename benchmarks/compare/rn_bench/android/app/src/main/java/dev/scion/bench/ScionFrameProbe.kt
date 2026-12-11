// ScionFrameProbe (benchmarks/compare/android_probe/ScionFrameProbe.kt; keep copies identical)
//
// The presented-frame probe all three Android benchmark apps share: a main-looper
// `Choreographer.FrameCallback` recording the interval between consecutive vsync callbacks, the
// exact same definition as `ios_probe/ScionFrameProbe.swift` and Scion's telemetry
// (`FrameSample::actual_dt_us`; dropped when > 1.15x the median frame budget). A main thread busy
// laying out, mounting, or drawing delays the callback, so framework UI-thread cost is counted the
// same way for every app. Scenario and measured seconds come from the Activity Intent extras
// (`SCION_BENCH` / `scion.bench`, `SCION_BENCH_REPORT_SECONDS` / `scion.bench_seconds`) or process
// environment; after a 2 s warm-up and full measured window, one `SCION_FRAMES {json}` line is
// emitted to logcat (`ScionBench`) and stderr.
package dev.scion.bench

import android.app.Activity
import android.os.Build
import android.util.Log
import android.view.Choreographer
import org.json.JSONObject
import kotlin.math.ceil
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

object ScionFrameProbe {
    private const val TAG = "ScionBench"
    private const val WARMUP_S = 2.0
    private const val JANK_FACTOR = 1.15

    private var activeCallback: Choreographer.FrameCallback? = null

    fun start(
        activity: Activity,
        framework: String,
        scenarioOverride: String? = null,
        secondsOverride: Double? = null,
    ) {
        val intent = activity.intent
        val scenario = scenarioOverride
            ?: intent?.getStringExtra("SCION_BENCH")
            ?: intent?.getStringExtra("scion.bench")
            ?: System.getenv("SCION_BENCH")
            ?: return
        if (scenario.isEmpty()) return

        val secondsStr = intent?.getStringExtra("SCION_BENCH_REPORT_SECONDS")
            ?: intent?.getStringExtra("scion.bench_seconds")
            ?: System.getenv("SCION_BENCH_REPORT_SECONDS")
        val seconds = (secondsOverride ?: secondsStr?.toDoubleOrNull() ?: 10.0)
            .takeIf { it > 0.0 } ?: 10.0

        stop()

        val intervals = ArrayList<Double>(1024)
        val budgets = ArrayList<Double>(1024)
        var startedNanos = -1L
        var lastNanos = -1L
        var done = false

        val callback = object : Choreographer.FrameCallback {
            override fun doFrame(frameTimeNanos: Long) {
                if (done) return
                if (startedNanos < 0L) {
                    startedNanos = frameTimeNanos
                }
                val elapsedS = (frameTimeNanos - startedNanos) / 1_000_000_000.0
                if (elapsedS >= WARMUP_S && lastNanos > 0L) {
                    val intervalMs = (frameTimeNanos - lastNanos) / 1_000_000.0
                    intervals.add(intervalMs)
                    budgets.add(1000.0 / currentRefreshHz(activity))
                }
                lastNanos = frameTimeNanos
                if (elapsedS >= WARMUP_S + seconds) {
                    done = true
                    activeCallback = null
                    report(framework, scenario, intervals, budgets)
                } else {
                    Choreographer.getInstance().postFrameCallback(this)
                }
            }
        }
        activeCallback = callback
        Choreographer.getInstance().postFrameCallback(callback)
    }

    fun stop() {
        val cb = activeCallback ?: return
        activeCallback = null
        Choreographer.getInstance().removeFrameCallback(cb)
    }

    @Suppress("DEPRECATION")
    private fun currentRefreshHz(activity: Activity): Double {
        val display = if (Build.VERSION.SDK_INT >= 30) {
            activity.display
        } else {
            activity.windowManager?.defaultDisplay
        }
        val hz = display?.refreshRate?.toDouble() ?: 60.0
        return if (hz >= 1.0) hz else 60.0
    }

    private fun percentiles(values: List<Double>): JSONObject {
        val sorted = values.sorted()
        fun at(p: Double): Double {
            if (sorted.isEmpty()) return 0.0
            val idx = min(sorted.size - 1, max(0, ceil(p * sorted.size).toInt() - 1))
            return sorted[idx]
        }
        return JSONObject()
            .put("p50", at(0.5))
            .put("p95", at(0.95))
            .put("p99", at(0.99))
            .put("p999", at(0.999))
    }

    private fun report(
        framework: String,
        scenario: String,
        intervals: List<Double>,
        budgets: List<Double>,
    ) {
        val sortedBudgets = budgets.sorted()
        val budget = if (sortedBudgets.isEmpty()) 16.667 else sortedBudgets[sortedBudgets.size / 2]
        val dropped = intervals.count { it > budget * JANK_FACTOR }
        val summary = JSONObject()
            .put("framework", framework)
            .put("scenario", scenario)
            .put("probe", "Choreographer")
            .put("hz", (1000.0 / budget).roundToInt())
            .put("frames", intervals.size)
            .put("interval_ms", percentiles(intervals))
            .put("dropped", dropped)
        val line = "SCION_FRAMES $summary"
        Log.i(TAG, line)
        System.err.println(line)
    }
}
