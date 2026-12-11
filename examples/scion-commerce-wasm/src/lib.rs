//! Interactive Scion Commerce storefront & checkout demo compiled to `wasm32-unknown-unknown`.
//!
//! 100% Safe Rust using `scion::prelude::*`:
//! - Pure `CartBloc` state reducer (`Add`, `Remove`, `TogglePromo`, `PlaceOrder`, `Clear`)
//! - Category filter pills driven by a `Copy` `Signal<usize>`
//! - Live quantity steppers, `SAVE10` coupon discount math, and one-tap order confirmation
//! - Reactive Light / Dark design tokens via `Preset::Shadcn.theme(dark_mode)`

#![deny(unsafe_code)]

use scion::prelude::*;

/// Storefront product entry.
#[derive(Clone, Copy, Debug)]
pub struct Product {
    /// Product display title.
    pub title: &'static str,
    /// Category index (`1` = Audio, `2` = Wearables, `3` = Desk).
    pub category: usize,
    /// Short hardware spec subtitle.
    pub spec: &'static str,
    /// Unit price in USD cents.
    pub price_cents: u64,
    /// Accent badge tint (`0xRRGGBBAA`).
    pub badge_color: u32,
}

/// Curated storefront catalog rendered in the interactive demo.
pub const CATALOG: [Product; 4] = [
    Product {
        title: "Scion Studio Buds",
        category: 1,
        spec: "Lossless USB-C · 36h battery",
        price_cents: 14_900,
        badge_color: 0xF59E_0BFF,
    },
    Product {
        title: "Aether Titanium Watch",
        category: 2,
        spec: "Dual-band GPS · 120 Hz OLED",
        price_cents: 32_900,
        badge_color: 0x10B9_81FF,
    },
    Product {
        title: "Carbon Mechanical Pad",
        category: 3,
        spec: "Hot-swap tactile · CNC frame",
        price_cents: 18_900,
        badge_color: 0x38BD_F8FF,
    },
    Product {
        title: "MagDock GaN 100W",
        category: 3,
        spec: "3x USB-C PD · Quiet thermal",
        price_cents: 7_900,
        badge_color: 0x8B5C_F6FF,
    },
];

/// Filter bar categories.
pub const CATEGORIES: [&str; 4] = ["All", "Audio", "Wearables", "Desk"];

/// Cart state managed by [`CartBloc`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CartState {
    /// Quantity per catalog SKU.
    pub quantities: [u32; 4],
    /// Whether the `SAVE10` 10% coupon is applied.
    pub promo_applied: bool,
    /// Number of placed orders in this session.
    pub orders_placed: u32,
    /// Last placed order total in cents (for confirmation banner).
    pub last_order_cents: u64,
}

impl Default for CartState {
    fn default() -> Self {
        Self {
            quantities: [1, 0, 1, 0],
            promo_applied: false,
            orders_placed: 0,
            last_order_cents: 0,
        }
    }
}

impl CartState {
    /// Total unit count across all catalog SKUs.
    #[must_use]
    pub fn item_count(&self) -> u32 {
        self.quantities.iter().sum()
    }

    /// Subtotal before promo discount, in cents.
    #[must_use]
    pub fn subtotal_cents(&self) -> u64 {
        self.quantities
            .iter()
            .enumerate()
            .map(|(i, &qty)| u64::from(qty) * CATALOG[i].price_cents)
            .sum()
    }

    /// Discount amount in cents (`10%` when `SAVE10` is active).
    #[must_use]
    pub fn discount_cents(&self) -> u64 {
        if self.promo_applied {
            self.subtotal_cents() / 10
        } else {
            0
        }
    }

    /// Final payable total in cents.
    #[must_use]
    pub fn total_cents(&self) -> u64 {
        self.subtotal_cents().saturating_sub(self.discount_cents())
    }
}

/// Events dispatched into [`CartBloc`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CartEvent {
    /// Increment quantity for SKU `idx`.
    Add(usize),
    /// Decrement quantity for SKU `idx`.
    Remove(usize),
    /// Toggle the `SAVE10` 10% coupon.
    TogglePromo,
    /// Place the current order if cart is non-empty.
    PlaceOrder,
    /// Reset cart back to initial state.
    Reset,
}

/// Pure Scion `Bloc` reducer powering the storefront cart.
pub struct CartBloc;

impl Bloc for CartBloc {
    type State = CartState;
    type Event = CartEvent;

    fn reduce(state: &mut CartState, event: CartEvent) -> Effect<CartEvent> {
        match event {
            CartEvent::Add(idx) => {
                if let Some(slot) = state.quantities.get_mut(idx) {
                    *slot = slot.saturating_add(1).min(99);
                }
            }
            CartEvent::Remove(idx) => {
                if let Some(slot) = state.quantities.get_mut(idx) {
                    *slot = slot.saturating_sub(1);
                }
            }
            CartEvent::TogglePromo => {
                state.promo_applied = !state.promo_applied;
            }
            CartEvent::PlaceOrder => {
                let total = state.total_cents();
                if total > 0 {
                    state.orders_placed = state.orders_placed.saturating_add(1);
                    state.last_order_cents = total;
                    state.quantities = [0; 4];
                    state.promo_applied = false;
                }
            }
            CartEvent::Reset => {
                *state = CartState::default();
            }
        }
        Effect::none()
    }
}

/// Formats USD cents (`14900` -> `"$149.00"`).
#[must_use]
pub fn format_usd(cents: u64) -> String {
    format!("${}.{:02}", cents / 100, cents % 100)
}

/// Builds the interactive Scion Commerce storefront into `rt`.
pub fn build_commerce(rt: &mut Runtime) {
    let vp = rt.viewport();
    let theme = Preset::Shadcn
        .theme(vp.dark_mode)
        .with_accent(0xF59E_0BFF);

    rt.build(move |cx| {
        let store = cx.create_store::<CartBloc>(CartState::default());
        let active_cat = cx.use_state(0usize);
        let note = cx.use_state(String::new());

        cx.screen(move |cx| {
            cx.scroll_view(ScrollAxis::Vertical, move |cx| {
                cx.vstack(move |cx| {
                    // Header bar
                    cx.hstack(move |cx| {
                        cx.vstack(move |cx| {
                            cx.text("SCION STOREFRONT")
                                .font_size(11.0)
                                .font_weight(700)
                                .text_color(theme.accent);
                            cx.text("Hardware Drop")
                                .font_size(22.0)
                                .font_weight(700)
                                .text_color(theme.ink);
                        })
                        .gap(2.0)
                        .flex_grow(1.0);

                        cx.reactive_text(move || {
                            let count = store.with_state(CartState::item_count);
                            format!("Bag ({count})")
                        })
                        .tag("bag_badge")
                        .font_size(12.0)
                        .font_weight(700)
                        .text_color(theme.accent_ink)
                        .background(theme.accent)
                        .corner_radius(999.0)
                        .padding(Insets {
                            top: 6.0,
                            bottom: 6.0,
                            left: 12.0,
                            right: 12.0,
                        });
                    })
                    .width_pct(100.0)
                    .align_items(Align::Center)
                    .gap(8.0);

                    // Order confirmation banner (visible after Place Order)
                    cx.vstack(move |cx| {
                        cx.reactive_text(move || {
                            store.with_state(|s| {
                                format!(
                                    "Order #{} confirmed ({}) — thanks for testing Scion!",
                                    s.orders_placed,
                                    format_usd(s.last_order_cents)
                                )
                            })
                        })
                        .font_size(13.0)
                        .font_weight(600)
                        .text_color(theme.success);

                        cx.button("Restock Demo Bag")
                            .tag("restock_btn")
                            .font_size(12.0)
                            .font_weight(600)
                            .text_color(theme.ink)
                            .background(theme.chip_bg)
                            .corner_radius(8.0)
                            .min_height(34.0)
                            .padding(Insets {
                                top: 6.0,
                                bottom: 6.0,
                                left: 12.0,
                                right: 12.0,
                            })
                            .on_tap(move || store.dispatch(CartEvent::Reset));
                    })
                    .width_pct(100.0)
                    .padding(Insets::all(12.0))
                    .gap(8.0)
                    .background(theme.surface_elevated)
                    .corner_radius(theme.radius_card)
                    .border(1.0, theme.success)
                    .reactive(move |patch| {
                        let confirmed = store.with_state(|s| s.orders_placed > 0 && s.item_count() == 0);
                        patch.set_hidden(!confirmed);
                    });

                    // Category filter pills
                    cx.hstack(move |cx| {
                        for (cat_idx, label) in CATEGORIES.iter().enumerate() {
                            cx.button(*label)
                                .tag(format!("cat_{cat_idx}"))
                                .font_size(12.0)
                                .font_weight(600)
                                .corner_radius(999.0)
                                .min_height(32.0)
                                .padding(Insets {
                                    top: 6.0,
                                    bottom: 6.0,
                                    left: 12.0,
                                    right: 12.0,
                                })
                                .reactive(move |patch| {
                                    let on = active_cat.get() == cat_idx;
                                    if on {
                                        patch.set_background(BackgroundStyle {
                                            color_rgba: theme.accent,
                                            corner_radius: 999.0,
                                            border_width: 0.0,
                                            border_rgba: 0,
                                        });
                                        patch.set_text_color(theme.accent_ink);
                                    } else {
                                        patch.set_background(BackgroundStyle {
                                            color_rgba: theme.chip_bg,
                                            corner_radius: 999.0,
                                            border_width: 1.0,
                                            border_rgba: theme.hairline,
                                        });
                                        patch.set_text_color(theme.chip_ink);
                                    }
                                })
                                .on_tap(move || active_cat.set(cat_idx));
                        }
                    })
                    .width_pct(100.0)
                    .gap(6.0);

                    // Product cards
                    for (idx, product) in CATALOG.iter().enumerate() {
                        cx.hstack(move |cx| {
                            cx.vstack(move |cx| {
                                cx.text(CATEGORIES[product.category].to_uppercase())
                                    .font_size(10.0)
                                    .font_weight(700)
                                    .text_color(product.badge_color);
                                cx.text(product.title)
                                    .font_size(14.0)
                                    .font_weight(700)
                                    .text_color(theme.ink);
                                cx.text(product.spec)
                                    .font_size(12.0)
                                    .font_weight(400)
                                    .text_color(theme.ink_muted);
                                cx.text(format_usd(product.price_cents))
                                    .font_size(14.0)
                                    .font_weight(700)
                                    .text_color(theme.ink);
                            })
                            .gap(3.0)
                            .flex_grow(1.0);

                            // Quantity stepper (- / qty / +)
                            cx.hstack(move |cx| {
                                cx.button("-")
                                    .tag(format!("dec_{idx}"))
                                    .a11y_label(format!("Decrease {}", product.title))
                                    .font_size(16.0)
                                    .font_weight(700)
                                    .text_color(theme.ink)
                                    .background(theme.chip_bg)
                                    .corner_radius(8.0)
                                    .width(Dimension::Px(32.0))
                                    .height(Dimension::Px(32.0))
                                    .on_tap(move || store.dispatch(CartEvent::Remove(idx)));

                                cx.reactive_text(move || {
                                    let q = store.with_state(|s| s.quantities[idx]);
                                    q.to_string()
                                })
                                .tag(format!("qty_{idx}"))
                                .font_size(14.0)
                                .font_weight(700)
                                .text_color(theme.ink)
                                .width(Dimension::Px(22.0));

                                cx.button("+")
                                    .tag(format!("inc_{idx}"))
                                    .a11y_label(format!("Increase {}", product.title))
                                    .font_size(16.0)
                                    .font_weight(700)
                                    .text_color(theme.accent_ink)
                                    .background(theme.accent)
                                    .corner_radius(8.0)
                                    .width(Dimension::Px(32.0))
                                    .height(Dimension::Px(32.0))
                                    .on_tap(move || store.dispatch(CartEvent::Add(idx)));
                            })
                            .align_items(Align::Center)
                            .gap(6.0);
                        })
                        .tag(format!("product_card_{idx}"))
                        .width_pct(100.0)
                        .padding(Insets::all(12.0))
                        .align_items(Align::Center)
                        .gap(10.0)
                        .background(theme.surface_elevated)
                        .corner_radius(theme.radius_card)
                        .border(1.0, theme.hairline)
                        .reactive(move |patch| {
                            let selected = active_cat.get();
                            let visible = selected == 0 || selected == product.category;
                            patch.set_hidden(!visible);
                        });
                    }

                    // Promo toggle + delivery note input
                    cx.vstack(move |cx| {
                        cx.hstack(move |cx| {
                            cx.text("Promo Code")
                                .font_size(13.0)
                                .font_weight(600)
                                .text_color(theme.ink)
                                .flex_grow(1.0);

                            cx.button("SAVE10 (-10%)")
                                .tag("promo_toggle")
                                .font_size(12.0)
                                .font_weight(700)
                                .corner_radius(8.0)
                                .min_height(32.0)
                                .padding(Insets {
                                    top: 6.0,
                                    bottom: 6.0,
                                    left: 10.0,
                                    right: 10.0,
                                })
                                .reactive(move |patch| {
                                    let on = store.with_state(|s| s.promo_applied);
                                    if on {
                                        patch.set_background(BackgroundStyle {
                                            color_rgba: theme.success,
                                            corner_radius: 8.0,
                                            border_width: 0.0,
                                            border_rgba: 0,
                                        });
                                        patch.set_text_color(0xFFFF_FFFF);
                                    } else {
                                        patch.set_background(BackgroundStyle {
                                            color_rgba: theme.chip_bg,
                                            corner_radius: 8.0,
                                            border_width: 1.0,
                                            border_rgba: theme.hairline,
                                        });
                                        patch.set_text_color(theme.ink);
                                    }
                                })
                                .on_tap(move || store.dispatch(CartEvent::TogglePromo));
                        })
                        .width_pct(100.0)
                        .align_items(Align::Center);

                        cx.text_input(note)
                            .tag("delivery_note")
                            .a11y_label("Delivery note")
                            .placeholder("Optional delivery note...")
                            .font_size(13.0)
                            .text_color(theme.ink)
                            .background(theme.surface)
                            .corner_radius(8.0)
                            .border(1.0, theme.hairline)
                            .width_pct(100.0)
                            .min_height(38.0);
                    })
                    .width_pct(100.0)
                    .padding(Insets::all(12.0))
                    .gap(8.0)
                    .background(theme.surface_elevated)
                    .corner_radius(theme.radius_card)
                    .border(1.0, theme.hairline);

                    // Checkout summary card
                    cx.vstack(move |cx| {
                        cx.reactive_text(move || {
                            store.with_state(|s| {
                                if s.promo_applied {
                                    format!(
                                        "Subtotal {} · SAVE10 -{}",
                                        format_usd(s.subtotal_cents()),
                                        format_usd(s.discount_cents())
                                    )
                                } else {
                                    format!("Subtotal {}", format_usd(s.subtotal_cents()))
                                }
                            })
                        })
                        .tag("subtotal_line")
                        .font_size(12.0)
                        .font_weight(500)
                        .text_color(theme.ink_muted);

                        cx.reactive_text(move || {
                            let total = store.with_state(CartState::total_cents);
                            let note_val = note.get();
                            if note_val.trim().is_empty() {
                                format!("Total: {}", format_usd(total))
                            } else {
                                format!("Total: {} · Note: {}", format_usd(total), note_val.trim())
                            }
                        })
                        .tag("total_line")
                        .font_size(18.0)
                        .font_weight(700)
                        .text_color(theme.ink);

                        cx.button("Place Order")
                            .tag("place_order_btn")
                            .a11y_label("Place Order")
                            .font_size(15.0)
                            .font_weight(700)
                            .text_color(theme.accent_ink)
                            .background(theme.accent)
                            .corner_radius(10.0)
                            .width_pct(100.0)
                            .min_height(46.0)
                            .on_tap(move || store.dispatch(CartEvent::PlaceOrder));
                    })
                    .width_pct(100.0)
                    .padding(Insets::all(14.0))
                    .gap(8.0)
                    .background(theme.surface_elevated)
                    .corner_radius(theme.radius_card)
                    .border(1.0, theme.hairline);
                })
                .width_pct(100.0)
                .padding(Insets {
                    top: 12.0,
                    bottom: 24.0,
                    left: 14.0,
                    right: 14.0,
                })
                .gap(10.0);
            })
            .width_pct(100.0)
            .flex_grow(1.0);
        })
        .background(theme.surface)
        .avoid_keyboard(KeyboardBehavior::PadBottom);
    });
}

/// Entrypoint exported to `scion-wasm-abi` (`scion_init` / `scion_dispatch_event`).
pub fn build_wasm_app(rt: &mut Runtime) {
    build_commerce(rt);
}

scion_wasm_abi::export_guest_app!(build_wasm_app);

#[cfg(test)]
mod tests {
    use super::*;
    use scion_layout::{LayoutEngine, MockTextMeasurer};

    #[test]
    fn commerce_cart_bloc_and_checkout() {
        let mut rt = Runtime::new();
        build_commerce(&mut rt);
        let ops = rt.flush_mutations();
        let mut layout = LayoutEngine::new();
        let mut measurer = MockTextMeasurer::new();
        let frames = layout.compute(&mut rt, &mut measurer);
        assert!(!ops.is_empty());
        assert!(!frames.is_empty());

        let mut state = CartState::default();
        assert_eq!(state.item_count(), 2);
        assert_eq!(state.total_cents(), 33_800);
        CartBloc::reduce(&mut state, CartEvent::TogglePromo);
        assert_eq!(state.discount_cents(), 3_380);
        assert_eq!(state.total_cents(), 30_420);
        CartBloc::reduce(&mut state, CartEvent::PlaceOrder);
        assert_eq!(state.orders_placed, 1);
        assert_eq!(state.item_count(), 0);
        assert_eq!(state.last_order_cents, 30_420);
    }
}
