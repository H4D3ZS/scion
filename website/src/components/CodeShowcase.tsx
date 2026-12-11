import { useState } from 'react';

type TabKey = 'scion' | 'rn' | 'flutter';

interface SnippetTab {
  key: TabKey;
  label: string;
  file: string;
  runtime: string;
  summary: string;
  code: string;
}

const TABS: SnippetTab[] = [
  {
    key: 'scion',
    label: 'Scion (Rust)',
    file: 'src/lib.rs',
    runtime: 'Direct UIKit & Android Views · Zero JS/Skia · Copy Signals',
    summary:
      'Flat SlotMap arena, Copy Signal<T> handles (no Rc/clone), integer cents (SCION010), and taffy flexbox compiling to authentic OS views.',
    code: `use scion::prelude::*;

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Editorial.resolve(cx);
        let qty = cx.use_state(1u8);
        let unit_cents: i64 = 2_400;
        let total = cx.use_derived(move || i64::from(qty.get()) * unit_cents);

        PageScaffold::new(theme).mount(cx, move |cx| {
            app_bar(cx, "Checkout", theme);
            Row::new(cx, move |cx| {
                stepper(cx, qty, 1, 9, theme);
                Spacer::new(cx);
                cx.reactive_text(move || {
                    let c = total.get();
                    format!("\${}.{:02}", c / 100, c % 100)
                })
                .text_style(TextStyle::title(theme).tabular());
            })
            .align_items(Align::Center)
            .gap(theme.s);

            button(cx, "Reset", ButtonVariant::Ghost, theme)
                .on_tap(move || qty.set(1));
        });
    });
}`,
  },
  {
    key: 'rn',
    label: 'React Native (TS)',
    file: 'App.tsx',
    runtime: 'Hermes JS Engine + Yoga + Native Modules (~18 MB APK)',
    summary:
      'Runs component reconciliation on Hermes JS, serializes shadow-tree commits across JSI/Fabric, and ships Xcode + Gradle build trees in your repo.',
    code: `import React, { useMemo, useState } from 'react';
import { SafeAreaView, View, Text, Pressable, StyleSheet } from 'react-native';

export default function CheckoutScreen() {
  const [qty, setQty] = useState(1);
  const unitCents = 2400;
  const total = useMemo(() => qty * unitCents, [qty]);

  return (
    <SafeAreaView style={styles.screen}>
      <Text style={styles.header}>Checkout</Text>
      <View style={styles.row}>
        <View style={styles.stepper}>
          <Pressable onPress={() => setQty((n) => Math.max(1, n - 1))}>
            <Text style={styles.btn}>-</Text>
          </Pressable>
          <Text style={styles.qty}>{qty}</Text>
          <Pressable onPress={() => setQty((n) => Math.min(9, n + 1))}>
            <Text style={styles.btn}>+</Text>
          </Pressable>
        </View>
        <Text style={styles.total}>
          \${(total / 100).toFixed(2)}
        </Text>
      </View>
      <Pressable onPress={() => setQty(1)}>
        <Text style={styles.ghost}>Reset</Text>
      </Pressable>
    </SafeAreaView>
  );
}`,
  },
  {
    key: 'flutter',
    label: 'Flutter (Dart)',
    file: 'lib/main.dart',
    runtime: 'Dart AOT + Impeller/Skia Canvas (~15 MB APK, ~95 MB iOS RSS)',
    summary:
      'Re-implements widgets, text layout, and scroll physics inside its own Skia/Impeller graphics engine (~10 MB Flutter.framework alone on iOS).',
    code: `import 'package:flutter/material.dart';

class CheckoutScreen extends StatefulWidget {
  const CheckoutScreen({super.key});
  @override
  State<CheckoutScreen> createState() => _CheckoutScreenState();
}

class _CheckoutScreenState extends State<CheckoutScreen> {
  int qty = 1;
  static const int unitCents = 2400;

  @override
  Widget build(BuildContext context) {
    final total = qty * unitCents;
    return Scaffold(
      appBar: AppBar(title: const Text('Checkout')),
      body: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Row(
              children: [
                IconButton(onPressed: () => setState(() => qty = (qty - 1).clamp(1, 9)), icon: const Icon(Icons.remove)),
                Text('\$qty'),
                IconButton(onPressed: () => setState(() => qty = (qty + 1).clamp(1, 9)), icon: const Icon(Icons.add)),
                const Spacer(),
                Text('\$\${(total ~/ 100)}.\${(total % 100).toString().padLeft(2, "0")}'),
              ],
            ),
            TextButton(onPressed: () => setState(() => qty = 1), child: const Text('Reset')),
          ],
        ),
      ),
    );
  }
}`,
  },
];

export default function CodeShowcase() {
  const [active, setActive] = useState<TabKey>('scion');
  const [copied, setCopied] = useState(false);

  const current = TABS.find((t) => t.key === active) ?? TABS[0];

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(current.code);
      setCopied(true);
      setTimeout(() => setCopied(false), 1600);
    } catch {
      // Clipboard API unavailable in non-secure contexts.
    }
  };

  return (
    <div className="scion-card overflow-hidden">
      <div
        className="flex flex-wrap items-center justify-between gap-2 px-4 py-2.5"
        style={{
          borderBottom: '1px solid var(--scion-border)',
          background: 'var(--scion-surface-2)',
        }}
      >
        <div role="tablist" aria-label="Framework comparison" className="flex flex-wrap gap-1.5">
          {TABS.map((tab) => {
            const isActive = tab.key === active;
            return (
              <button
                key={tab.key}
                role="tab"
                type="button"
                aria-selected={isActive}
                onClick={() => setActive(tab.key)}
                className="scion-mono cursor-pointer rounded-md px-3 py-1.5 text-xs font-medium transition-colors"
                style={{
                  border: isActive
                    ? '1px solid rgba(245, 158, 11, 0.5)'
                    : '1px solid transparent',
                  background: isActive ? 'var(--scion-accent-soft)' : 'transparent',
                  color: isActive ? 'var(--scion-accent)' : 'var(--scion-ink-muted)',
                }}
              >
                {tab.label}
              </button>
            );
          })}
        </div>

        <div className="flex items-center gap-3">
          <span className="scion-mono hidden text-xs sm:inline" style={{ color: 'var(--scion-ink-muted)' }}>
            {current.file}
          </span>
          <button
            type="button"
            onClick={handleCopy}
            className="scion-mono cursor-pointer rounded px-2.5 py-1 text-xs"
            style={{
              border: '1px solid var(--scion-border)',
              background: 'var(--scion-surface)',
              color: copied ? 'var(--scion-emerald)' : 'var(--scion-ink-muted)',
            }}
          >
            {copied ? 'Copied' : 'Copy'}
          </button>
        </div>
      </div>

      <div
        className="flex flex-wrap items-center justify-between gap-2 px-4 py-2 text-xs"
        style={{
          borderBottom: '1px solid var(--scion-border)',
          color: 'var(--scion-ink-muted)',
        }}
      >
        <span className="scion-mono" style={{ color: 'var(--scion-ink)' }}>
          {current.runtime}
        </span>
        <span>{current.summary}</span>
      </div>

      <pre
        className="scion-mono m-0 overflow-x-auto p-4 text-xs leading-relaxed"
        style={{ background: '#0b0f16', color: '#e6edf3' }}
      >
        <code>{current.code}</code>
      </pre>
    </div>
  );
}
