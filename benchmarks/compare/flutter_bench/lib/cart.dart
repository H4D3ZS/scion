// Cart business logic in pure Dart (no Flutter import), the twin of
// ../logic/scion_cart/src/lib.rs. `CartModel` is the idiomatic ChangeNotifier-style container:
// listeners run after every event, as a bound widget would.

class Line {
  Line(this.sku, this.priceCents, this.qty);
  final int sku;
  final int priceCents;
  int qty;
}

sealed class CartEvent {
  const CartEvent();
}

class Add extends CartEvent {
  const Add(this.sku, this.priceCents, this.qty);
  final int sku;
  final int priceCents;
  final int qty;
}

class RemoveOne extends CartEvent {
  const RemoveOne(this.sku);
  final int sku;
}

class Coupon extends CartEvent {
  const Coupon(this.code);
  final String code;
}

class Clear extends CartEvent {
  const Clear();
}

class CartModel {
  final List<Line> lines = <Line>[];
  int discountPct = 0;
  final List<void Function()> _listeners = <void Function()>[];

  void addListener(void Function() listener) => _listeners.add(listener);

  int get count => lines.fold(0, (int n, Line l) => n + l.qty);

  int get totalCents {
    final int gross = lines.fold(0, (int n, Line l) => n + l.priceCents * l.qty);
    return gross - gross * discountPct ~/ 100;
  }

  void dispatch(CartEvent event) {
    switch (event) {
      case Add(:final int sku, :final int priceCents, :final int qty):
        final int i = lines.indexWhere((Line l) => l.sku == sku);
        if (i >= 0) {
          lines[i].qty += qty;
        } else {
          lines.add(Line(sku, priceCents, qty));
        }
      case RemoveOne(:final int sku):
        final int i = lines.indexWhere((Line l) => l.sku == sku);
        if (i >= 0) {
          lines[i].qty -= 1;
          if (lines[i].qty == 0) {
            lines.removeAt(i);
          }
        }
      case Coupon(:final String code):
        discountPct = code == 'SAVE10' ? 10 : 0;
      case Clear():
        lines.clear();
        discountPct = 0;
    }
    for (final void Function() listener in _listeners) {
      listener();
    }
  }
}

/// Event `i` of the same deterministic session as the Rust twin.
CartEvent event(int i) {
  final int sku = i * 7 % 50;
  switch (i % 10) {
    case 0 || 1 || 2 || 3 || 4 || 5:
      return Add(sku, 199 + sku * 25, 1);
    case 6 || 7:
      return RemoveOne(sku);
    case 8:
      return Coupon(i % 20 == 8 ? 'SAVE10' : 'NOPE');
    default:
      return i % 1000 == 999 ? const Clear() : Add(sku, 199 + sku * 25, 2);
  }
}
