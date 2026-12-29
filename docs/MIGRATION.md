# Coming to Scion from React Native or Flutter

Scion renders **real native views** (UIKit on iOS, Android Views on Android) from plain Rust. There is
no JS bridge, no widget tree that gets rebuilt every frame, and no Dart VM. Two ideas carry over from
everything you know, and two are different:

- **Same:** components are functions, state lives in reactive values, and layout is flexbox.
- **Different:** your build closure **runs once**. Changing state does not re-render the screen; it
  re-runs only the small closures that *read* that state (`reactive_text`, `.reactive`,
  `use_derived`, `use_effect`) and patches those native views directly.
- **Different:** nothing nests in the type system. `Row::new(cx, |cx| { ... })` writes children
  straight into a flat arena, and every builder returns the same `NodeBuilder`.

Every Rust snippet on this page compiles: it is run as a test of the `scion` crate.

```toml
# Cargo.toml: one dependency, everything included
[dependencies]
scion = { path = "../scion/crates/scion" }
```

## Cheat sheet

| React Native | Flutter | Scion |
|---|---|---|
| `useState` | `StatefulWidget` + `setState` | `let n = cx.use_state(0); n.set(1)` |
| `useMemo` | computed getter | `cx.use_derived(move \|\| ..)` |
| `useEffect` | `initState` / `didUpdateWidget` | `cx.use_effect(move \|\| ..)` (deps tracked for you) |
| `<View style={{flexDirection:'row'}}>` | `Row` | `Row::new(cx, \|cx\| ..)` |
| `<View>` | `Column` | `Column::new(cx, \|cx\| ..)` |
| `position: 'absolute'` layers | `Stack` | `Stack::new(cx, \|cx\| ..)` |
| `flex: 1` spacer | `Spacer` / `Expanded` | `Spacer::new(cx)` / `.flex_grow(1.0)` |
| `<Pressable>` | `GestureDetector` / `InkWell` | `Pressable::new(cx, ..).on_tap(..)` |
| `<ScrollView>` | `SingleChildScrollView` | `ScrollView::vertical(cx, ..)` |
| `<FlatList>` | `ListView.builder` | `VirtualList::builder(count, extent).build(cx, ..)` |
| `numColumns` | `GridView.builder` | `VirtualGrid::builder(count, cols, extent)` |
| `StyleSheet.create` | `ThemeData` | `Theme` tokens + `Preset::resolve(cx)` |
| Reanimated `withSpring` | `AnimationController` | `animate_to(node, to, Spring::spatial())` |
| Shared element transition | `Hero` | `.hero("key")` |
| React Navigation | `Navigator` / GoRouter | `Router<R>`: `push`, `pop`, `present_sheet` |
| `<Modal>` | `showDialog` | `Modal::new(theme).mount(cx, open, ..)` |
| `@gorhom/bottom-sheet` | `showModalBottomSheet` | `BottomSheet::new(theme).mount(cx, open, ..)` |
| `useWindowDimensions` | `MediaQuery` | `cx.viewport()` |
| `<SafeAreaView>` | `SafeArea` | automatic in `PageScaffold` / `cx.screen` |

## State: `useState` / `StatefulWidget`

```tsx
// React Native
const [count, setCount] = useState(0);
<Pressable onPress={() => setCount(count + 1)}><Text>Count: {count}</Text></Pressable>
```

```dart
// Flutter
int count = 0;
TextButton(onPressed: () => setState(() => count++), child: Text('Count: $count'))
```

```rust
// Scion: `count` is a Copy handle; closures capture it without Rc or clone.
use scion::prelude::*;

fn counter(cx: &mut UiContext<'_>, theme: Theme) {
    let count = cx.use_state(0);
    Pressable::new(cx, move |cx| {
        cx.reactive_text(move || format!("Count: {}", count.get()))
            .text_style(TextStyle::title(theme));
    })
    .on_tap(move || count.update(|n| *n += 1));
}
```

Only the `reactive_text` closure re-runs on tap. There is no `setState` and no diffing of the rest of
the screen.

## Derived values and effects: `useMemo` / `useEffect`

```tsx
// React Native
const total = useMemo(() => qty * price, [qty, price]);
useEffect(() => { analytics.track('qty', qty); }, [qty]);
```

```rust
use scion::prelude::*;

fn cart(cx: &mut UiContext<'_>) {
    let qty = cx.use_state(1u32);
    let price = cx.use_state(24u32);
    let total = cx.use_derived(move || qty.get() * price.get());
    // No dependency array: the effect re-runs when any signal it read changes.
    cx.use_effect(move || println!("qty changed to {}", qty.get()));
    cx.reactive_text(move || format!("${}.00", total.get()));
}
```

## Layout: `Row` / `Column` / `Stack` / flexbox

Scion uses flexbox (via `taffy`) just like React Native, and Flutter's widget names are provided.

```dart
// Flutter
Row(children: [Text('Total'), Spacer(), Text('\$42.00')])
```

```rust
use scion::prelude::*;

fn total_row(cx: &mut UiContext<'_>, theme: Theme) {
    Row::new(cx, |cx| {
        cx.text("Total");
        Spacer::new(cx);
        cx.text("$42.00");
    })
    .gap(theme.s)
    .padding(Theme::inset(theme.m));
}
```

Styling is chained on the builder instead of a `StyleSheet` or widget wrappers: `.padding`,
`.background`, `.corner_radius`, `.border`, `.width(Dimension::Percent(100.0))`, `.flex_grow`.

## Lists: `FlatList` / `ListView.builder`

```tsx
// React Native
<FlatList data={contacts} renderItem={({ item }) => <Text>{item.name}</Text>} />
```

```rust
use scion::prelude::*;

fn contacts(cx: &mut UiContext<'_>, names: Vec<String>) {
    let len = names.len();
    VirtualList::builder(move || len, 56.0)
        .gap(1.0)
        .build(cx, move |cx, index| {
            let names = names.clone();
            cx.reactive_text(move || names.get(index.get()).cloned().unwrap_or_default());
        });
}
```

Only the visible rows (plus overscan) exist as native views. Rows are recycled: each row reads its
current `index` signal, exactly like `renderItem` receiving a new item.

## Theming: `StyleSheet` / `ThemeData`

```dart
// Flutter
ThemeData(colorScheme: ColorScheme.fromSeed(seedColor: Color(0xFF6750A4)))
```

```rust
use scion::prelude::*;

fn themed(cx: &mut UiContext<'_>) {
    // Seven curated systems, each WCAG-checked in light and dark; `resolve` follows dark mode.
    let theme = Preset::Shadcn.resolve(cx);
    // Material 3 from any seed color, like ColorScheme.fromSeed:
    let brand = Theme::material3(0x6750_A4FF);
    button(cx, "Shadcn", ButtonVariant::Primary, theme);
    button(cx, "Material", ButtonVariant::Primary, brand);
}
```

## Animation: Reanimated / `AnimationController` / `Hero`

```tsx
// Reanimated
offset.value = withSpring(open ? 120 : 0);
```

```rust
use scion::prelude::*;

fn slide(cx: &mut UiContext<'_>, theme: Theme) {
    let dot = cx.view(|_| {}).width(Dimension::Px(44.0)).height(Dimension::Px(44.0))
        .corner_radius(22.0).background(theme.accent).id();
    let open = cx.use_state(false);
    button(cx, "Move", ButtonVariant::Primary, theme).on_tap(move || {
        open.update(|o| *o = !*o);
        let x = if open.get_untracked() { 120.0 } else { 0.0 };
        // Runs on the native compositor (Core Animation / ValueAnimator), not per-frame Rust.
        animate_to(dot, MotionTransform { translate_x: x, ..MotionTransform::IDENTITY }, Spring::spatial());
    });
}

fn product_thumbnail(cx: &mut UiContext<'_>) {
    // Flutter `Hero(tag: 'shoe-42')`: the same key on the detail screen morphs between them.
    cx.view(|_| {}).width(Dimension::Px(120.0)).height(Dimension::Px(120.0)).hero("shoe-42");
}
```

## Navigation: React Navigation / `Navigator`

```rust
use scion::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq)]
enum AppRoute {
    Home,
    Product(u32),
}

impl Route for AppRoute {
    fn route_id(&self) -> String {
        match self {
            Self::Home => "home".into(),
            Self::Product(id) => format!("product/{id}"),
        }
    }
}

fn home(cx: &mut UiContext<'_>, theme: Theme) {
    let router = Router::create(cx, AppRoute::Home);
    // navigation.navigate('Product', { id: 42 }) / Navigator.push(...)
    button(cx, "Open", ButtonVariant::Primary, theme).on_tap(move || router.push(AppRoute::Product(42)));
    // navigation.goBack() / Navigator.pop()
    button(cx, "Back", ButtonVariant::Ghost, theme).on_tap(move || router.pop());
}
```

The router holds the stack; it does not draw it. Build the screen from `router.select_current()` and
show a back button. `router.flush_to_runtime(&mut rt)` only tells the host that the route changed: it
does not put your screen in a `UINavigationController`, so do not expect native push transitions.

## Modals and bottom sheets

```rust
use scion::prelude::*;

fn sheets(cx: &mut UiContext<'_>, theme: Theme) {
    let (filters, confirm) = (cx.use_state(false), cx.use_state(false));
    button(cx, "Filters", ButtonVariant::Secondary, theme).on_tap(move || filters.set(true));
    BottomSheet::new(theme).title("Filters").mount(cx, filters, move |cx| {
        cx.text("Price, size, color").text_style(TextStyle::body(theme));
    });
    Modal::new(theme).mount(cx, confirm, move |cx| {
        cx.text("Discard changes?").text_style(TextStyle::title(theme));
        button(cx, "Discard", ButtonVariant::Destructive, theme).on_tap(move || confirm.set(false));
    });
}
```

## Removed: `.shared_element` and `.keyboard_docked`

Both compiled and did nothing: no host read what they stored.

| Was | Use |
| --- | --- |
| `.shared_element("photo")` on both ends | `.hero("photo")` and `.hero("detail")`, then `hero::morph("photo", "detail")` after the change that reveals the second one |
| `shared_element_delta(..)` | `scion_core::flip_delta_centered(from, to)`, which is what the engine flies with |
| `.keyboard_docked()` on a bar | `.avoid_keyboard(KeyboardBehavior::PadBottom)` on the screen, with the bar at its bottom |
| `keyboard_docked_offset(keyboard, safe_bottom)` | `(keyboard - safe_bottom).max(0.0)` |

## Where to go next

- `scion new my-app --template social` (also `commerce`, `dashboard`, `blank`) scaffolds a working app.
- `scion ui list` / `scion ui eject <component>` copies any kit component into your app to restyle.
- `examples/scion-gallery` shows every widget, preset, animation and shader live.
- The `scion::cookbook` docs have a short recipe for each major widget and domain block.
