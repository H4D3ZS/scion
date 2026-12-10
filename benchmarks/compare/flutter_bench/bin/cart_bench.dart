// `dart compile exe bin/cart_bench.dart`: the AOT twin of scion_cart's cart_bench.
import 'package:flutter_bench/cart.dart';

void main(List<String> args) {
  final int n = args.isEmpty ? 1000000 : int.parse(args.first);
  final CartModel cart = CartModel();
  int total = 0;
  cart.addListener(() => total = cart.totalCents);
  double best = double.infinity;
  for (int round = 0; round < 5; round++) {
    cart.dispatch(const Clear());
    final Stopwatch watch = Stopwatch()..start();
    for (int i = 0; i < n; i++) {
      cart.dispatch(event(i));
    }
    final double s = watch.elapsedMicroseconds / 1e6;
    if (s < best) {
      best = s;
    }
  }
  print('SCION_LOGIC {"framework":"dart","events":$n,"best_ms":${(best * 1e3).toStringAsFixed(2)},"ns_per_event":${(best * 1e9 / n).toStringAsFixed(1)},"total":$total}');
}
