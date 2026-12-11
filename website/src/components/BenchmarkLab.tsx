import { useState } from 'react';
import data from '../data/benchmarks.json';

type MetricTab = 'ios-frames' | 'ios-memory' | 'android-apk' | 'android-jni';

const METRIC_TABS: { key: MetricTab; label: string; badge: string }[] = [
  { key: 'ios-frames', label: 'iOS Frame Pacing', badge: 'iPhone XR A12' },
  { key: 'ios-memory', label: 'iOS Memory (MB)', badge: '6–9× lower' },
  { key: 'android-apk', label: 'Android APK Size', badge: '941 KB' },
  { key: 'android-jni', label: 'Android JNI Wire', badge: '1 call/frame' },
];

function barColor(name: string): string {
  if (name === 'Scion') return 'var(--scion-emerald)';
  if (name === 'Flutter') return 'var(--scion-sky)';
  return 'var(--scion-accent)';
}

export default function BenchmarkLab() {
  const [tab, setTab] = useState<MetricTab>('ios-frames');
  const [scenarioIdx, setScenarioIdx] = useState(0);

  const selectedScenario =
    data.iosDevice.scenarios[scenarioIdx] ?? data.iosDevice.scenarios[0];

  return (
    <div className="space-y-6">
      {/* Metric Switcher */}
      <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2 lg:grid-cols-4">
        {METRIC_TABS.map((t) => {
          const active = tab === t.key;
          return (
            <button
              key={t.key}
              type="button"
              onClick={() => setTab(t.key)}
              className="scion-card cursor-pointer p-3.5 text-left transition-colors"
              style={{
                borderColor: active ? 'var(--scion-accent)' : 'var(--scion-border)',
                background: active ? 'var(--scion-surface-2)' : 'var(--scion-surface)',
              }}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-semibold" style={{ color: 'var(--scion-ink)' }}>
                  {t.label}
                </span>
                <span
                  className="scion-mono text-[11px]"
                  style={{ color: active ? 'var(--scion-accent)' : 'var(--scion-ink-muted)' }}
                >
                  {t.badge}
                </span>
              </div>
            </button>
          );
        })}
      </div>

      {/* Panel 1: iOS Frame Pacing */}
      {tab === 'ios-frames' && (
        <div className="scion-card p-6 space-y-5">
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div>
              <div className="flex flex-wrap items-center gap-2">
                <span className="scion-pill scion-pill-verified">VERIFIED HARDWARE</span>
                <span className="scion-mono text-xs" style={{ color: 'var(--scion-ink-muted)' }}>
                  {data.iosDevice.deviceModel} · {data.iosDevice.os}
                </span>
              </div>
              <h2 className="mt-2 mb-1 text-xl font-bold">
                Dropped Frames &amp; P99 Frame Intervals (60 Hz)
              </h2>
              <p className="m-0 text-xs" style={{ color: 'var(--scion-ink-muted)' }}>
                {selectedScenario.description}
              </p>
            </div>

            <div className="flex flex-wrap gap-1.5">
              {data.iosDevice.scenarios.map((sc, idx) => (
                <button
                  key={sc.id}
                  type="button"
                  onClick={() => setScenarioIdx(idx)}
                  className="scion-mono cursor-pointer rounded px-2.5 py-1 text-xs"
                  style={{
                    border:
                      idx === scenarioIdx
                        ? '1px solid var(--scion-accent)'
                        : '1px solid var(--scion-border)',
                    background:
                      idx === scenarioIdx
                        ? 'var(--scion-accent-soft)'
                        : 'var(--scion-surface-2)',
                    color:
                      idx === scenarioIdx
                        ? 'var(--scion-accent)'
                        : 'var(--scion-ink-muted)',
                  }}
                >
                  {sc.id}
                </button>
              ))}
            </div>
          </div>

          <div className="space-y-4">
            {selectedScenario.frameworks.map((fw) => {
              const dropsText =
                fw.droppedRuns.length > 0 ? fw.droppedRuns.join(' / ') : 'n/a (empty screen)';
              const maxDrops = 8;
              const widthPct =
                fw.droppedAvg === null
                  ? 0
                  : fw.droppedAvg === 0
                    ? 4
                    : Math.min(100, Math.round((fw.droppedAvg / maxDrops) * 100));

              return (
                <div key={fw.name} className="space-y-1.5">
                  <div className="flex flex-wrap items-baseline justify-between gap-2 text-xs">
                    <span className="font-semibold" style={{ color: 'var(--scion-ink)' }}>
                      {fw.name}
                    </span>
                    <div className="scion-mono flex flex-wrap gap-3" style={{ color: 'var(--scion-ink-muted)' }}>
                      <span>
                        Dropped:{' '}
                        <strong style={{ color: fw.droppedAvg === 0 ? 'var(--scion-emerald)' : 'var(--scion-ink)' }}>
                          {dropsText}
                        </strong>
                      </span>
                      <span>Interval P99: {fw.p99Ms} ms</span>
                      <span>Work P99: {fw.workP99Ms} ms</span>
                    </div>
                  </div>
                  <div
                    className="h-3 w-full overflow-hidden rounded"
                    style={{ background: 'var(--scion-surface-2)', border: '1px solid var(--scion-border)' }}
                  >
                    {fw.droppedAvg !== null && (
                      <div
                        className="h-full rounded transition-all duration-300"
                        style={{
                          width: `${widthPct}%`,
                          background: fw.droppedAvg === 0 ? 'var(--scion-emerald)' : 'var(--scion-rose)',
                        }}
                      />
                    )}
                  </div>
                </div>
              );
            })}
          </div>

          <div
            className="rounded-lg p-3.5 text-xs leading-relaxed"
            style={{
              background: 'var(--scion-surface-2)',
              border: '1px solid var(--scion-border)',
              color: 'var(--scion-ink-muted)',
            }}
          >
            <strong style={{ color: 'var(--scion-ink)' }}>Honest engineering note:</strong>{' '}
            {data.iosDevice.caveat}
          </div>
        </div>
      )}

      {/* Panel 2: iOS Memory Footprint */}
      {tab === 'ios-memory' && (
        <div className="scion-card p-6 space-y-5">
          <div>
            <div className="flex flex-wrap items-center gap-2">
              <span className="scion-pill scion-pill-verified">VERIFIED HARDWARE</span>
              <span className="scion-mono text-xs" style={{ color: 'var(--scion-ink-muted)' }}>
                {data.iosDevice.deviceModel} · Lower is better
              </span>
            </div>
            <h2 className="mt-2 mb-1 text-xl font-bold">iOS Memory Footprint Across All 4 Scenarios</h2>
            <p className="m-0 text-xs" style={{ color: 'var(--scion-ink-muted)' }}>
              {data.iosDevice.memoryNote}
            </p>
          </div>

          <div className="space-y-5">
            {data.iosDevice.scenarios.map((sc) => {
              const scion = sc.frameworks.find((f) => f.name === 'Scion');
              const flutter = sc.frameworks.find((f) => f.name === 'Flutter');
              const ratio =
                scion?.memoryMb && flutter?.memoryMb
                  ? (flutter.memoryMb / scion.memoryMb).toFixed(1)
                  : null;

              return (
                <div key={sc.id} className="space-y-2">
                  <div className="flex items-center justify-between text-xs">
                    <span className="scion-mono font-semibold" style={{ color: 'var(--scion-ink)' }}>
                      {sc.id}
                    </span>
                    {ratio && (
                      <span className="scion-pill scion-pill-verified">{ratio}× lower than Flutter</span>
                    )}
                  </div>
                  {[scion, flutter].map((fw) => {
                    if (!fw || fw.memoryMb === null) return null;
                    const pct = Math.min(100, Math.round((fw.memoryMb / 100) * 100));
                    return (
                      <div key={fw.name} className="grid grid-cols-[90px_1fr_92px] items-center gap-3 text-xs">
                        <span style={{ color: 'var(--scion-ink-muted)' }}>{fw.name}</span>
                        <div
                          className="h-3 overflow-hidden rounded"
                          style={{ background: 'var(--scion-surface-2)', border: '1px solid var(--scion-border)' }}
                        >
                          <div
                            className="h-full rounded"
                            style={{ width: `${pct}%`, background: barColor(fw.name) }}
                          />
                        </div>
                        <span className="scion-mono text-right font-medium" style={{ color: 'var(--scion-ink)' }}>
                          {fw.memoryLabel}
                        </span>
                      </div>
                    );
                  })}
                </div>
              );
            })}
          </div>
        </div>
      )}

      {/* Panel 3: Android Release APK Size */}
      {tab === 'android-apk' && (
        <div className="scion-card p-6 space-y-5">
          <div>
            <div className="flex flex-wrap items-center gap-2">
              <span className="scion-pill scion-pill-verified">VERIFIED BUILD ARTIFACT</span>
              <span className="scion-mono text-xs" style={{ color: 'var(--scion-ink-muted)' }}>
                {data.androidApk.abi} · {data.androidApk.buildMode}
              </span>
            </div>
            <h2 className="mt-2 mb-1 text-xl font-bold">Android Release APK Size (`arm64-v8a`)</h2>
            <p className="m-0 text-xs" style={{ color: 'var(--scion-ink-muted)' }}>
              Scion ships a direct native binary and precompiled <code className="scion-mono">ScionActivity.aar</code> with zero Gradle daemon, zero Skia/Impeller engine, and zero Hermes JS VM.
            </p>
          </div>

          <div className="space-y-4">
            {data.androidApk.entries.map((e) => {
              const pct = Math.max(5, Math.round((e.sizeKb / 18432) * 100));
              return (
                <div key={e.name} className="space-y-1.5">
                  <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
                    <span className="font-semibold" style={{ color: 'var(--scion-ink)' }}>
                      {e.name}
                    </span>
                    <div className="scion-mono flex items-center gap-3">
                      <span style={{ color: 'var(--scion-ink-muted)' }}>{e.delta}</span>
                      <strong style={{ color: e.name === 'Scion' ? 'var(--scion-emerald)' : 'var(--scion-ink)' }}>
                        {e.label}
                      </strong>
                    </div>
                  </div>
                  <div
                    className="h-3.5 w-full overflow-hidden rounded"
                    style={{ background: 'var(--scion-surface-2)', border: '1px solid var(--scion-border)' }}
                  >
                    <div
                      className="h-full rounded transition-all duration-300"
                      style={{ width: `${pct}%`, background: barColor(e.name) }}
                    />
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      )}

      {/* Panel 4: Android JNI Wire Protocol */}
      {tab === 'android-jni' && (
        <div className="scion-card p-6 space-y-5">
          <div>
            <div className="flex flex-wrap items-center gap-2">
              <span className="scion-pill scion-pill-verified">VERIFIED WIRE AUDIT</span>
              <span className="scion-mono text-xs" style={{ color: 'var(--scion-ink-muted)' }}>
                {data.androidJniWire.tool}
              </span>
            </div>
            <h2 className="mt-2 mb-1 text-xl font-bold">
              Android Direct-<code className="scion-mono">ByteBuffer</code> JNI Batching (Before vs. After)
            </h2>
            <p className="m-0 text-xs" style={{ color: 'var(--scion-ink-muted)' }}>
              Replaced multi-array JNI allocations with a single little-endian direct-<code className="scion-mono">ByteBuffer</code> flush decoded in Java (<code className="scion-mono">ScionWireDecoder.java</code>) with per-view skip caches.
            </p>
          </div>

          <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
            {data.androidJniWire.scenarios.map((sc) => (
              <div
                key={sc.id}
                className="rounded-lg p-4 space-y-3"
                style={{ background: 'var(--scion-surface-2)', border: '1px solid var(--scion-border)' }}
              >
                <div className="flex items-center justify-between">
                  <span className="scion-mono text-sm font-semibold">{sc.id}</span>
                  <span className="scion-pill scion-pill-verified">{sc.avgWireBytes} B/frame avg</span>
                </div>

                <div className="space-y-2 text-xs">
                  <div className="space-y-1">
                    <div className="flex justify-between scion-mono">
                      <span style={{ color: 'var(--scion-ink-muted)' }}>Before (array JNI worst frame)</span>
                      <span style={{ color: 'var(--scion-rose)' }}>{sc.beforeWorstJniCalls} JNI calls</span>
                    </div>
                    <div className="h-2.5 rounded overflow-hidden" style={{ background: 'var(--scion-surface)' }}>
                      <div className="h-full rounded" style={{ width: '100%', background: 'var(--scion-rose)' }} />
                    </div>
                  </div>

                  <div className="space-y-1">
                    <div className="flex justify-between scion-mono">
                      <span style={{ color: 'var(--scion-ink-muted)' }}>After (ByteBuffer wire)</span>
                      <span style={{ color: 'var(--scion-emerald)' }}>{sc.afterBusyFrameJniCalls} JNI call / busy frame</span>
                    </div>
                    <div className="h-2.5 rounded overflow-hidden" style={{ background: 'var(--scion-surface)' }}>
                      <div
                        className="h-full rounded"
                        style={{
                          width: `${Math.max(7, Math.round((sc.afterBusyFrameJniCalls / sc.beforeWorstJniCalls) * 100))}%`,
                          background: 'var(--scion-emerald)',
                        }}
                      />
                    </div>
                  </div>
                </div>

                <div className="scion-mono grid grid-cols-2 gap-2 pt-2 text-[11px]" style={{ borderTop: '1px solid var(--scion-border)', color: 'var(--scion-ink-muted)' }}>
                  <div>Worst payload: <strong style={{ color: 'var(--scion-ink)' }}>{sc.worstWireBytes} B</strong></div>
                  <div>Duplicate SetFrames: <strong style={{ color: 'var(--scion-emerald)' }}>{sc.duplicateSetFrames}</strong></div>
                  <div>Unchanged SetFrames: <strong style={{ color: 'var(--scion-emerald)' }}>{sc.unchangedSetFrames}</strong></div>
                  <div>Busy frames / 600: <strong style={{ color: 'var(--scion-ink)' }}>{sc.busyFrames}</strong></div>
                </div>
              </div>
            ))}
          </div>
        </div>
      )}

      {/* Explicit Pending Physical Android Hardware Capture Card */}
      <div
        className="scion-card p-5"
        style={{ borderColor: 'rgba(245, 158, 11, 0.4)', background: 'var(--scion-surface)' }}
      >
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <span className="scion-pill scion-pill-pending">
              PENDING PHYSICAL-DEVICE CAPTURE ({data.androidDeviceFramePacing.targetRelease})
            </span>
            <span className="text-sm font-semibold">
              Android Hardware <code className="scion-mono">Choreographer</code> Frame Timings
            </span>
          </div>
          <span className="scion-mono text-xs" style={{ color: 'var(--scion-ink-muted)' }}>
            {data.androidDeviceFramePacing.script}
          </span>
        </div>
        <p className="mt-2.5 mb-0 text-xs leading-relaxed" style={{ color: 'var(--scion-ink-muted)' }}>
          {data.androidDeviceFramePacing.note} The shared probe ({data.androidDeviceFramePacing.probe}) and runner script are already wired for Scion, Flutter, and React Native so contributors with physical ARM64 Android hardware can run like-for-like captures directly.
        </p>
      </div>

      {/* Methodology & Reproducibility */}
      <div className="scion-card p-6 space-y-3">
        <h3 className="m-0 text-base font-semibold">Methodology &amp; Reproducible Commands</h3>
        <p className="m-0 text-xs leading-relaxed" style={{ color: 'var(--scion-ink-muted)' }}>
          All iOS numbers come from <code className="scion-mono">{data.source}</code> (verified {data.lastVerifiedDate}) using a single main-run-loop <code className="scion-mono">CADisplayLink</code> probe across Scion, Flutter, and React Native. A frame is counted as dropped when its vsync interval exceeds the median frame budget by 15%.
        </p>
        <pre className="scion-code-block m-0 text-xs">
{`# Reproduce iOS physical-device three-way comparison (10 s per scenario)
SCION_IOS_P12=/path/to/dev.p12 \\
SCION_IOS_P12_PASSWORD='...' \\
SCION_BENCH_PROFILE=/path/to/dev.mobileprovision \\
benchmarks/compare/run_device.sh 10

# Reproduce Android wire & JNI crossing audit on host
cargo test -p scion-android --test frame_audit -- --nocapture

# Reproduce Android physical-device Choreographer comparison (v0.1.1 target)
benchmarks/compare/run_android_device.sh 10`}
        </pre>
      </div>
    </div>
  );
}
