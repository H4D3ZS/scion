package com.rnbench

import android.os.Bundle
import com.facebook.react.ReactActivity
import com.facebook.react.ReactActivityDelegate
import com.facebook.react.defaults.DefaultReactActivityDelegate
import dev.scion.bench.ScionFrameProbe

class MainActivity : ReactActivity() {

  override fun getMainComponentName(): String = "RNBench"

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    ScionFrameProbe.start(this, "react-native")
  }

  override fun onDestroy() {
    ScionFrameProbe.stop()
    super.onDestroy()
  }

  override fun createReactActivityDelegate(): ReactActivityDelegate =
      object : DefaultReactActivityDelegate(this, mainComponentName) {
        override fun getLaunchOptions(): Bundle? {
          val extras = intent ?: return null
          val scenario =
              extras.getStringExtra("SCION_BENCH")
                  ?: extras.getStringExtra("scion.bench")
          val seconds =
              extras.getStringExtra("SCION_BENCH_REPORT_SECONDS")
                  ?: extras.getStringExtra("scion.bench_seconds")
          if (scenario.isNullOrEmpty() && seconds.isNullOrEmpty()) {
            return null
          }
          return Bundle().apply {
            if (!scenario.isNullOrEmpty()) {
              putString("SCION_BENCH", scenario)
            }
            if (!seconds.isNullOrEmpty()) {
              putString("SCION_BENCH_SECONDS", seconds)
            }
          }
        }
      }
}
