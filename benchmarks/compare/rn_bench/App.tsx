/**
 * React Native twin of `scion bench` (crates/scion-ui/src/bench.rs) for benchmarks/compare.
 * Scenario from the launch argument `-SCION_BENCH <name>` (read through `Settings`); after a 2s
 * warm-up it measures `requestAnimationFrame` intervals for SCION_BENCH_SECONDS (default 10) and
 * POSTs one `SCION_COMPARE` JSON line to http://127.0.0.1:9898 (the Simulator shares the Mac's
 * loopback), also logging it.
 *
 * glass_shader_scroll is not implemented: core React Native has no blur or custom shaders (it
 * needs third-party native modules), so it is reported as unsupported.
 */
import React, { useEffect, useRef, useState } from 'react';
import { Animated, FlatList, Pressable, ScrollView, Settings, StyleSheet, Text, View, useWindowDimensions } from 'react-native';

const SCENARIO: string = Settings.get('SCION_BENCH') ?? 'virtual_list_1000';
const SECONDS: number = Number(Settings.get('SCION_BENCH_SECONDS') ?? 10);
const WARMUP_MS = 2000;
const SCROLL_SPEED = 2000;
const ROW = 64;
const GAP = 1;
const JANK = 1.15;
const now = (): number => (globalThis as any).performance?.now?.() ?? Date.now();

function percentiles(values: number[]) {
  const s = [...values].sort((a, b) => a - b);
  const at = (p: number) => (s.length ? s[Math.min(s.length - 1, Math.max(0, Math.ceil(p * s.length) - 1))] : 0);
  return { p50: at(0.5), p95: at(0.95), p99: at(0.99), p999: at(0.999) };
}

/** Records rAF intervals and JS work per frame, then reports once. */
function useRecorder(scenario: string, supported: boolean) {
  useEffect(() => {
    let raf = 0;
    let last = 0;
    let recording = false;
    const intervals: number[] = [];
    const work: number[] = [];
    const tick = (t: number) => {
      const start = now();
      if (recording && last) intervals.push(t - last);
      last = t;
      raf = requestAnimationFrame(tick);
      if (recording) work.push(now() - start);
    };
    raf = requestAnimationFrame(tick);
    const begin = setTimeout(() => (recording = true), WARMUP_MS);
    const end = setTimeout(() => {
      recording = false;
      const sorted = [...intervals].sort((a, b) => a - b);
      const budget = sorted.length ? sorted[Math.floor(sorted.length / 2)] : 16.667;
      const hz = Math.round(1000 / budget);
      const heap = (globalThis as any).HermesInternal?.getInstrumentedStats?.()?.js_heapSize ?? 0;
      const report = {
        framework: 'react-native',
        scenario,
        mode: __DEV__ ? 'debug' : 'release',
        supported,
        hz,
        frames: intervals.length,
        interval_ms: percentiles(intervals),
        work_ms: percentiles(work),
        dropped: intervals.filter((v) => v > (1000 / hz) * JANK).length,
        js_heap_mb: Math.round((heap / 1048576) * 10) / 10,
      };
      const line = `SCION_COMPARE ${JSON.stringify(report)}`;
      console.log(line);
      fetch('http://127.0.0.1:9898/', { method: 'POST', body: line }).catch(() => {});
    }, WARMUP_MS + SECONDS * 1000);
    return () => {
      cancelAnimationFrame(raf);
      clearTimeout(begin);
      clearTimeout(end);
    };
  }, [scenario, supported]);
}

const ACCENT = '#8B5CF6';
const INK = '#F5F5F7';

function ScrollScenario({ rows }: { rows: number }) {
  const list = useRef<FlatList<number>>(null);
  const data = useRef(Array.from({ length: rows }, (_, i) => i)).current;
  const { height } = useWindowDimensions();
  useEffect(() => {
    let raf = 0;
    let t0 = 0;
    const max = Math.max(1, rows * (ROW + GAP) - height);
    const step = (t: number) => {
      if (!t0) t0 = t;
      const lap = ((SCROLL_SPEED * (t - t0)) / 1000) % (2 * max);
      list.current?.scrollToOffset({ offset: lap <= max ? lap : 2 * max - lap, animated: false });
      raf = requestAnimationFrame(step);
    };
    raf = requestAnimationFrame(step);
    return () => cancelAnimationFrame(raf);
  }, [rows, height]);
  return (
    <FlatList
      ref={list}
      style={{ backgroundColor: '#000' }}
      data={data}
      keyExtractor={(i) => String(i)}
      getItemLayout={(_, index) => ({ length: ROW + GAP, offset: (ROW + GAP) * index, index })}
      windowSize={5}
      renderItem={({ item }) => (
        <View style={styles.row}>
          <View style={styles.avatar} />
          <Text style={styles.rowText}>Row {item + 1}</Text>
          <Text style={styles.price}>${(item * 37) % 500}.00</Text>
        </View>
      )}
    />
  );
}

const PRESETS: [string, string, string][] = [
  ['#FFFFFF', '#0F172A', '#0F172A'],
  ['#F0F2F5', '#1877F2', '#050505'],
  ['#F8FAFC', '#0F766E', '#0F172A'],
  ['#FAF8F5', '#B45309', '#292524'],
  ['#000000', '#8B5CF6', '#F5F5F7'],
  ['#FFFFFF', '#18181B', '#09090B'],
  ['#FEF7FF', '#6750A4', '#1D1B20'],
];

function ThemeRebuild() {
  const [step, setStep] = useState(0);
  const { width } = useWindowDimensions();
  useEffect(() => {
    const id = setInterval(() => setStep((s) => s + 1), 400);
    return () => clearInterval(id);
  }, []);
  const [surface, accent, ink] = PRESETS[step % PRESETS.length];
  const columns = Math.max(1, Math.floor((width - 32) / 150));
  const card = (width - 32 - 12 * (columns - 1)) / columns;
  return (
    <ScrollView style={{ backgroundColor: surface }} contentContainerStyle={{ padding: 16, paddingTop: 60 }}>
      <Text style={{ color: ink, fontSize: 34, fontWeight: '700' }}>Preset {step % PRESETS.length}</Text>
      <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: 12, marginTop: 16 }}>
        {Array.from({ length: 24 }, (_, i) => (
          <View key={i} style={{ width: card, height: card / 0.9, borderRadius: 16, borderWidth: 1, borderColor: ink + '1F', padding: 12, backgroundColor: surface }}>
            <Text style={{ color: ink, fontSize: 20, fontWeight: '600' }}>Product {i}</Text>
            <Text style={{ color: ink, fontSize: 17, fontVariant: ['tabular-nums'] }}>${20 + i * 7}.00</Text>
            <View style={{ flex: 1 }} />
            <Pressable style={{ backgroundColor: accent, borderRadius: 20, paddingVertical: 10, alignItems: 'center' }}>
              <Text style={{ color: '#fff', fontWeight: '600' }}>Add</Text>
            </Pressable>
          </View>
        ))}
      </View>
    </ScrollView>
  );
}

const PHOTOS = ['#1E3A8A', '#7C3AED', '#0F766E', '#B45F06'];

/** Core React Native has no shared-element transition; a native-driver scale + translate of the
 * tapped tile to full width is the closest built-in equivalent. */
function HeroMorph() {
  const { width, height } = useWindowDimensions();
  const progress = useRef(new Animated.Value(0)).current;
  const [photo, setPhoto] = useState(0);
  useEffect(() => {
    let open = false;
    const id = setInterval(() => {
      if (!open) setPhoto((p) => (p + 1) % PHOTOS.length);
      Animated.timing(progress, { toValue: open ? 0 : 1, duration: 300, useNativeDriver: true }).start();
      open = !open;
    }, 700);
    return () => clearInterval(id);
  }, [progress]);
  const tile = (width - 36) / 2;
  const col = photo % 2;
  const rowIdx = Math.floor(photo / 2);
  const x = 16 + col * (tile + 4);
  const y = 120 + rowIdx * (tile + 4);
  const scale = progress.interpolate({ inputRange: [0, 1], outputRange: [1, width / tile] });
  const translateX = progress.interpolate({ inputRange: [0, 1], outputRange: [0, width / 2 - (x + tile / 2)] });
  const translateY = progress.interpolate({ inputRange: [0, 1], outputRange: [0, height / 2 - (y + tile / 2)] });
  return (
    <View style={{ flex: 1, backgroundColor: '#F0F2F5', paddingTop: 60, paddingHorizontal: 16 }}>
      <Text style={{ fontSize: 34, fontWeight: '700' }}>Hero morph</Text>
      <View style={{ flexDirection: 'row', flexWrap: 'wrap', gap: 4, marginTop: 16 }}>
        {PHOTOS.map((c, i) => (
          <View key={i} style={{ width: tile, height: tile, borderRadius: 12, backgroundColor: c }} />
        ))}
      </View>
      <Animated.View
        pointerEvents="none"
        style={{ position: 'absolute', left: x, top: y, width: tile, height: tile, borderRadius: 12, backgroundColor: PHOTOS[photo], transform: [{ translateX }, { translateY }, { scale }] }}
      />
    </View>
  );
}

export default function App() {
  const supported = SCENARIO !== 'glass_shader_scroll';
  useRecorder(SCENARIO, supported);
  switch (SCENARIO) {
    case 'theme_rebuild':
      return <ThemeRebuild />;
    case 'hero_morph':
      return <HeroMorph />;
    case 'glass_shader_scroll':
      return <View style={{ flex: 1, backgroundColor: '#000' }} />;
    default:
      return <ScrollScenario rows={1000} />;
  }
}

const styles = StyleSheet.create({
  row: { height: ROW, marginBottom: GAP, flexDirection: 'row', alignItems: 'center', padding: 8, gap: 12 },
  avatar: { width: 40, height: 40, borderRadius: 20, backgroundColor: ACCENT },
  rowText: { flex: 1, color: INK, fontSize: 17 },
  price: { color: INK, fontSize: 13, fontVariant: ['tabular-nums'] },
});
