import 'package:flutter_bench/cart.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('adding merges lines and totals', () {
    final CartModel cart = CartModel()
      ..dispatch(const Add(1, 500, 2))
      ..dispatch(const Add(1, 500, 1))
      ..dispatch(const Add(2, 250, 1));
    expect(cart.lines.length, 2);
    expect(cart.count, 4);
    expect(cart.totalCents, 1750);
  });

  test('coupons and removal', () {
    final CartModel cart = CartModel()
      ..dispatch(const Add(3, 1000, 1))
      ..dispatch(const Coupon('SAVE10'));
    expect(cart.totalCents, 900);
    cart.dispatch(const RemoveOne(3));
    expect(cart.lines, isEmpty);
    cart.dispatch(const Coupon('NOPE'));
    expect(cart.discountPct, 0);
  });

  test('the session matches the Rust twin', () {
    final CartModel cart = CartModel();
    for (int i = 0; i < 9500; i++) {
      cart.dispatch(event(i));
    }
    expect(cart.count, 400);
    expect(cart.totalCents, 318350);
  });
}
