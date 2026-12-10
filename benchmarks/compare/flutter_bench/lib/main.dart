// Flutter twin of `scion bench` (crates/scion-ui/src/bench.rs): the same four scenarios, the same
// frame-interval statistics, printed as one `SCION_COMPARE {json}` line.
//
//   flutter run --profile --dart-define=SCION_BENCH=virtual_list_1000
//
// Scenarios: virtual_list_1000, theme_rebuild, hero_morph, glass_shader_scroll.

import 'dart:async';
import 'dart:convert';
import 'dart:io' show Platform, ProcessInfo, stderr;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/scheduler.dart';

/// The scenario: the `SCION_BENCH` launch environment (one build serves every scenario on a
/// device), else `--dart-define=SCION_BENCH=...`.
final String scenarioName = Platform.environment['SCION_BENCH'] ?? const String.fromEnvironment('SCION_BENCH', defaultValue: 'virtual_list_1000');
final int measuredSeconds = int.tryParse(Platform.environment['SCION_BENCH_REPORT_SECONDS'] ?? '') ?? const int.fromEnvironment('SCION_BENCH_SECONDS', defaultValue: 10);
const int warmupMs = 2000;

/// Same constants as scion_ui::bench.
const double scrollSpeedPtS = 2000.0;
const double rowHeight = 64.0;
const double rowGap = 1.0;

/// A frame interval longer than the budget by this factor is a dropped frame (Scion's JANK_FACTOR).
const double jankFactor = 1.15;

void main() {
  WidgetsFlutterBinding.ensureInitialized();
  Recorder.start(scenarioName);
  runApp(BenchApp(scenario: scenarioName));
}

/// Collects `FrameTiming`s after a warm-up and reports once.
class Recorder {
  static final List<FrameTiming> _frames = <FrameTiming>[];
  static bool _recording = false;

  static void start(String scenario) {
    SchedulerBinding.instance.addTimingsCallback((List<FrameTiming> timings) {
      if (_recording) {
        _frames.addAll(timings);
      }
    });
    Timer(const Duration(milliseconds: warmupMs), () {
      _recording = true;
      Timer(Duration(seconds: measuredSeconds), () => report(scenario));
    });
  }

  static Map<String, Object> summarize(String scenario, List<FrameTiming> frames, double hz) {
    final double budgetMs = 1000.0 / hz;
    final List<int> ends = frames.map((FrameTiming f) => f.timestampInMicroseconds(ui.FramePhase.rasterFinish)).toList()..sort();
    final List<double> intervals = <double>[for (int i = 1; i < ends.length; i++) (ends[i] - ends[i - 1]) / 1000.0];
    final List<double> work = frames.map((FrameTiming f) => (f.buildDuration + f.rasterDuration).inMicroseconds / 1000.0).toList();
    return <String, Object>{
      'framework': 'flutter',
      'scenario': scenario,
      'mode': kReleaseMode ? 'release' : (kProfileMode ? 'profile' : 'debug'),
      'hz': hz,
      'frames': frames.length,
      'interval_ms': percentiles(intervals),
      'work_ms': percentiles(work),
      'dropped': intervals.where((double v) => v > budgetMs * jankFactor).length,
      // Resident set size (Dart cannot read iOS `phys_footprint`, which Scion reports).
      'peak_rss_mb': double.parse((ProcessInfo.maxRss / 1048576).toStringAsFixed(1)),
    };
  }

  static void report(String scenario) {
    _recording = false;
    final double hz = ui.PlatformDispatcher.instance.displays.first.refreshRate;
    final String line = 'SCION_COMPARE ${jsonEncode(summarize(scenario, _frames, hz))}';
    // stdout reaches `flutter run`; stderr reaches a console attached by `devicectl` / `simctl`.
    // ignore: avoid_print
    print(line);
    stderr.writeln(line);
  }
}

/// P50 / P95 / P99 / P99.9 (nearest rank), as `scion bench` reports them.
Map<String, double> percentiles(List<double> values) {
  if (values.isEmpty) {
    return <String, double>{'p50': 0, 'p95': 0, 'p99': 0, 'p999': 0};
  }
  final List<double> sorted = List<double>.of(values)..sort();
  double at(double p) => sorted[((p * sorted.length).ceil() - 1).clamp(0, sorted.length - 1)];
  return <String, double>{'p50': at(0.50), 'p95': at(0.95), 'p99': at(0.99), 'p999': at(0.999)};
}

/// Scion's seven design-system presets exactly as its `theme_rebuild` uses them (light mode),
/// exported from `Preset::light()`: colors, display / title / body sizes, button label size, card
/// and button radii, hairline width. A switch changes fonts on 5 of 7 steps and radii on every one,
/// as in Scion.
class BenchPreset {
  const BenchPreset(this.name, this.surface, this.elevated, this.ink, this.accent, this.accentInk, this.hairline,
      this.display, this.title, this.body, this.radiusCard, this.radiusPill, this.hairlineWidth);
  final String name;
  final Color surface, elevated, ink, accent, accentInk, hairline;
  final double display, title, body, radiusCard, radiusPill, hairlineWidth;
}

const List<BenchPreset> presets = <BenchPreset>[
  BenchPreset('Editorial', Color(0xFFFFFFFF), Color(0xFFFFFFFF), Color(0xFF0F172A), Color(0xFF0F172A), Color(0xFFFFFFFF), Color(0xFFD5DBE3), 36, 22, 16, 6, 4, 0.5),
  BenchPreset('Social', Color(0xFFF0F2F5), Color(0xFFFFFFFF), Color(0xFF050505), Color(0xFF0064E0), Color(0xFFFFFFFF), Color(0xFFD9DBDF), 34, 21, 16, 12, 22, 0.5),
  BenchPreset('Fintech', Color(0xFFF8FAFC), Color(0xFFFFFFFF), Color(0xFF0F172A), Color(0xFF0F766E), Color(0xFFFFFFFF), Color(0xFFE2E8F0), 31, 20, 15, 14, 12, 0.5),
  BenchPreset('Warm', Color(0xFFFAF8F5), Color(0xFFFFFFFF), Color(0xFF292524), Color(0xFFC2410C), Color(0xFFFFFFFF), Color(0xFFE7E0D6), 34, 21, 16, 20, 22, 0.5),
  BenchPreset('Midnight', Color(0xFFF5F5F7), Color(0xFFFFFFFF), Color(0xFF000000), Color(0xFF0066CC), Color(0xFFFFFFFF), Color(0xFFD2D2D7), 34, 21, 16, 18, 22, 0.5),
  BenchPreset('Shadcn', Color(0xFFFFFFFF), Color(0xFFFFFFFF), Color(0xFF09090B), Color(0xFF18181B), Color(0xFFFAFAFA), Color(0xFFE4E4E7), 36, 22, 15, 8, 6, 1),
  BenchPreset('Material 3', Color(0xFFFBF8FF), Color(0xFFF5F2FA), Color(0xFF1D1B20), Color(0xFF6750A4), Color(0xFFFFFFFF), Color(0xFFC9C4D3), 36, 22, 16, 16, 999, 1),
];

class BenchApp extends StatelessWidget {
  const BenchApp({super.key, required this.scenario});

  final String scenario;

  @override
  Widget build(BuildContext context) {
    final Widget home = switch (scenario) {
      'theme_rebuild' => const ThemeRebuild(),
      'hero_morph' => const HeroMorph(),
      'glass_shader_scroll' => const ScrollScenario(rows: 400, glass: true),
      _ => const ScrollScenario(rows: 1000, glass: false),
    };
    return MaterialApp(
      debugShowCheckedModeBanner: false,
      home: Stack(children: <Widget>[home, const Positioned(left: 0, top: 0, child: Pulse())]),
    );
  }
}

/// A 1x1 repaint every vsync, so Flutter keeps producing frames the way Scion's display link keeps
/// ticking while `DevTools` is attached; frame intervals are then comparable.
class Pulse extends StatefulWidget {
  const Pulse({super.key});

  @override
  State<Pulse> createState() => _PulseState();
}

class _PulseState extends State<Pulse> with SingleTickerProviderStateMixin {
  late final AnimationController _controller = AnimationController(vsync: this, duration: const Duration(seconds: 1))..repeat();

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return AnimatedBuilder(
      animation: _controller,
      builder: (BuildContext context, Widget? child) => Opacity(opacity: 0.01 + 0.01 * _controller.value, child: const SizedBox(width: 1, height: 1)),
    );
  }
}

/// `virtual_list_1000` / `glass_shader_scroll`: a recycled list scrolled every frame at
/// 2,000pt/s, ping-ponging between top and bottom.
class ScrollScenario extends StatefulWidget {
  const ScrollScenario({super.key, required this.rows, required this.glass});

  final int rows;
  final bool glass;

  @override
  State<ScrollScenario> createState() => _ScrollScenarioState();
}

class _ScrollScenarioState extends State<ScrollScenario> with SingleTickerProviderStateMixin {
  final ScrollController _scroll = ScrollController();
  late final Ticker _ticker = createTicker(_tick)..start();
  ui.FragmentProgram? _program;

  @override
  void initState() {
    super.initState();
    if (widget.glass) {
      ui.FragmentProgram.fromAsset('shaders/aurora.frag').then((ui.FragmentProgram p) => setState(() => _program = p));
    }
  }

  void _tick(Duration elapsed) {
    if (!_scroll.hasClients) {
      return;
    }
    final double max = _scroll.position.maxScrollExtent;
    if (max <= 0) {
      return;
    }
    final double travelled = scrollSpeedPtS * elapsed.inMicroseconds / 1e6;
    final double lap = travelled % (2 * max);
    _scroll.jumpTo(lap <= max ? lap : 2 * max - lap);
  }

  @override
  void dispose() {
    _ticker.dispose();
    _scroll.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    const Color accent = Color(0xFF8B5CF6);
    const Color surface = Color(0xFF000000);
    const Color ink = Color(0xFFF5F5F7);
    return ColoredBox(
      color: surface,
      child: ListView.builder(
        controller: _scroll,
        itemCount: widget.rows,
        itemExtent: rowHeight + rowGap,
        itemBuilder: (BuildContext context, int index) {
          Widget row = Padding(
            padding: const EdgeInsets.all(8),
            child: Row(
              children: <Widget>[
                Container(width: 40, height: 40, decoration: const BoxDecoration(color: accent, shape: BoxShape.circle)),
                const SizedBox(width: 12),
                Expanded(child: Text('Row ${index + 1}', style: const TextStyle(color: ink, fontSize: 17))),
                Text(
                  '\$${(index * 37) % 500}.00',
                  style: const TextStyle(color: ink, fontSize: 13, fontFeatures: <ui.FontFeature>[ui.FontFeature.tabularFigures()]),
                ),
              ],
            ),
          );
          if (widget.glass) {
            row = ClipRRect(
              borderRadius: BorderRadius.circular(18),
              child: Stack(
                fit: StackFit.expand,
                children: <Widget>[
                  if (_program != null) CustomPaint(painter: AuroraPainter(_program!, accent, const Color(0xFF6366F1), const Color(0xFF38BDF8))),
                  BackdropFilter(filter: ui.ImageFilter.blur(sigmaX: 20, sigmaY: 20), child: const SizedBox.expand()),
                  row,
                ],
              ),
            );
          }
          return Padding(padding: const EdgeInsets.only(bottom: rowGap), child: row);
        },
      ),
    );
  }
}

/// The aurora shader, animated from the frame clock.
class AuroraPainter extends CustomPainter {
  AuroraPainter(this.program, this.a, this.b, this.highlight);

  final ui.FragmentProgram program;
  final Color a;
  final Color b;
  final Color highlight;

  @override
  void paint(Canvas canvas, Size size) {
    final ui.FragmentShader shader = program.fragmentShader();
    final double t = SchedulerBinding.instance.currentFrameTimeStamp.inMicroseconds / 1e6;
    int i = 0;
    void f(double v) => shader.setFloat(i++, v);
    void color(Color c) {
      f(c.r);
      f(c.g);
      f(c.b);
      f(c.a);
    }

    f(size.width);
    f(size.height);
    f(t * 0.85);
    f(1.0);
    color(a);
    color(b);
    color(highlight);
    canvas.drawRect(Offset.zero & size, Paint()..shader = shader);
  }

  @override
  bool shouldRepaint(covariant CustomPainter oldDelegate) => true;
}

/// `theme_rebuild`: a product page (title + responsive grid of 24 cards) fully rebuilt in the
/// next of seven presets every 400ms.
class ThemeRebuild extends StatefulWidget {
  const ThemeRebuild({super.key});

  @override
  State<ThemeRebuild> createState() => _ThemeRebuildState();
}

class _ThemeRebuildState extends State<ThemeRebuild> {
  int _step = 0;
  late final Timer _timer = Timer.periodic(const Duration(milliseconds: 400), (_) => setState(() => _step++));

  @override
  void initState() {
    super.initState();
    _timer.isActive;
  }

  @override
  void dispose() {
    _timer.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final BenchPreset p = presets[_step % presets.length];
    const List<ui.FontFeature> tabular = <ui.FontFeature>[ui.FontFeature.tabularFigures()];
    return ColoredBox(
      color: p.surface,
      child: SafeArea(
        child: LayoutBuilder(
          builder: (BuildContext context, BoxConstraints constraints) {
            // Scion's ResponsiveGrid: auto-fit columns of at least 150pt, 12pt gaps, at most 6.
            final double inner = constraints.maxWidth - 32;
            final int columns = ((inner + 12) / (150 + 12)).floor().clamp(1, 6);
            final double cardWidth = (inner - 12 * (columns - 1)) / columns;
            return ListView(
              padding: const EdgeInsets.all(16),
              children: <Widget>[
                Text(p.name, style: TextStyle(color: p.ink, fontSize: p.display, fontWeight: FontWeight.w800)),
                const SizedBox(height: 12),
                Wrap(
                  spacing: 12,
                  runSpacing: 12,
                  children: <Widget>[
                    for (int i = 0; i < 24; i++)
                      SizedBox(
                        width: cardWidth,
                        child: DecoratedBox(
                          decoration: BoxDecoration(
                            color: p.elevated,
                            borderRadius: BorderRadius.circular(p.radiusCard),
                            border: Border.all(color: p.hairline, width: p.hairlineWidth),
                          ),
                          child: Padding(
                            padding: const EdgeInsets.all(16),
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.stretch,
                              children: <Widget>[
                                Text('Product $i', style: TextStyle(color: p.ink, fontSize: p.title, fontWeight: FontWeight.w700)),
                                const SizedBox(height: 12),
                                Text('\$${20 + i * 7}.00', style: TextStyle(color: p.ink, fontSize: p.body, fontFeatures: tabular)),
                                const SizedBox(height: 12),
                                FilledButton(
                                  style: FilledButton.styleFrom(
                                    backgroundColor: p.accent,
                                    foregroundColor: p.accentInk,
                                    minimumSize: const Size(0, 44),
                                    padding: const EdgeInsets.symmetric(vertical: 8, horizontal: 16),
                                    shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(p.radiusPill)),
                                    textStyle: TextStyle(fontSize: p.body, fontWeight: FontWeight.w700),
                                  ),
                                  onPressed: () {},
                                  child: const Text('Add'),
                                ),
                              ],
                            ),
                          ),
                        ),
                      ),
                  ],
                ),
              ],
            );
          },
        ),
      ),
    );
  }
}

/// `hero_morph`: a four-photo collage whose lightbox hero flight opens / closes every 700ms.
class HeroMorph extends StatefulWidget {
  const HeroMorph({super.key});

  @override
  State<HeroMorph> createState() => _HeroMorphState();
}

class _HeroMorphState extends State<HeroMorph> {
  static const List<Color> photos = <Color>[Color(0xFF1E3A8A), Color(0xFF7C3AED), Color(0xFF0F766E), Color(0xFFB45F06)];
  final GlobalKey<NavigatorState> _navigator = GlobalKey<NavigatorState>();
  bool _open = false;
  int _photo = 0;
  late final Timer _timer = Timer.periodic(const Duration(milliseconds: 700), (_) => _toggle());

  @override
  void initState() {
    super.initState();
    _timer.isActive;
  }

  void _toggle() {
    final NavigatorState? nav = _navigator.currentState;
    if (nav == null) {
      return;
    }
    if (_open) {
      nav.pop();
    } else {
      _photo = (_photo + 1) % photos.length;
      final int photo = _photo;
      nav.push(PageRouteBuilder<void>(
        opaque: false,
        pageBuilder: (BuildContext context, Animation<double> a, Animation<double> b) => ColoredBox(
          color: Colors.black,
          child: Center(child: Hero(tag: photo, child: Container(height: 420, color: photos[photo]))),
        ),
      ));
    }
    _open = !_open;
  }

  @override
  void dispose() {
    _timer.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return Navigator(
      key: _navigator,
      onGenerateRoute: (RouteSettings settings) => MaterialPageRoute<void>(
        builder: (BuildContext context) => ColoredBox(
          color: const Color(0xFFF0F2F5),
          child: SafeArea(
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: <Widget>[
                  const Text('Hero morph', style: TextStyle(fontSize: 34, fontWeight: FontWeight.w700)),
                  const SizedBox(height: 16),
                  Expanded(
                    child: GridView.count(
                      crossAxisCount: 2,
                      mainAxisSpacing: 4,
                      crossAxisSpacing: 4,
                      children: <Widget>[
                        for (int i = 0; i < photos.length; i++)
                          Hero(tag: i, child: ClipRRect(borderRadius: BorderRadius.circular(12), child: ColoredBox(color: photos[i]))),
                      ],
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}
