import 'package:flutter/widgets.dart';
import 'package:flutter_bench/main.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('percentiles use nearest rank like scion bench', () {
    final List<double> values = <double>[for (int i = 1; i <= 100; i++) i.toDouble()];
    final Map<String, double> p = percentiles(values);
    expect(p['p50'], 50);
    expect(p['p95'], 95);
    expect(p['p99'], 99);
    expect(p['p999'], 100);
    expect(percentiles(<double>[])['p99'], 0);
  });

  for (final String scenario in <String>['virtual_list_1000', 'theme_rebuild', 'hero_morph']) {
    testWidgets('$scenario builds and animates', (WidgetTester tester) async {
      await tester.pumpWidget(BenchApp(scenario: scenario));
      for (int i = 0; i < 90; i++) {
        await tester.pump(const Duration(milliseconds: 16));
      }
      expect(tester.takeException(), isNull);
      await tester.pumpWidget(const SizedBox());
    });
  }
}
