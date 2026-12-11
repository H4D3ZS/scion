package dev.scion.bench.flutter_bench

import android.os.Bundle
import android.system.ErrnoException
import android.system.Os
import dev.scion.bench.ScionFrameProbe
import io.flutter.embedding.android.FlutterActivity

class MainActivity : FlutterActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        val bench = intent?.getStringExtra("SCION_BENCH") ?: intent?.getStringExtra("scion.bench")
        val seconds = intent?.getStringExtra("SCION_BENCH_REPORT_SECONDS")
            ?: intent?.getStringExtra("scion.bench_seconds")
        try {
            if (!bench.isNullOrEmpty()) {
                Os.setenv("SCION_BENCH", bench, true)
            }
            if (!seconds.isNullOrEmpty()) {
                Os.setenv("SCION_BENCH_REPORT_SECONDS", seconds, true)
            }
        } catch (_: ErrnoException) {
            // Fall back to Dart compile-time defaults.
        }
        super.onCreate(savedInstanceState)
        ScionFrameProbe.start(this, "flutter", bench, seconds?.toDoubleOrNull())
    }

    override fun onDestroy() {
        ScionFrameProbe.stop()
        super.onDestroy()
    }
}
