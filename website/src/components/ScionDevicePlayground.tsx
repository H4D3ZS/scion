import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  mountScionWasm,
  type ScionTelemetry,
  type ScionViewport,
  type ScionWasmInstance,
} from '../lib/scionWasmRuntime';
import { RUST_TOKEN_COLORS, tokenizeRustLine } from '../lib/rustHighlight';

export interface DemoEntry {
  id: string;
  package_name: string;
  title: string;
  subtitle: string;
  description: string;
  wasm_file: string;
  wasm_bytes: number;
  gzip_bytes: number;
  sha256: string;
  abi_version: number;
  target: string;
  source_path: string;
  source_code: string;
  tags: string[];
  featured: boolean;
  default_dark: boolean;
  reinit_on_theme_change: boolean;
}

interface DemosManifest {
  schema_version: number;
  abi_version: number;
  target: string;
  wasm_opt: boolean;
  generated_at: string;
  demos: DemoEntry[];
}

type ChromeMode = 'ios' | 'android';

export interface ScionDevicePlaygroundProps {
  baseUrl: string;
  initialDemoId?: string;
  showAppSwitcher?: boolean;
  compact?: boolean;
  showcaseHref?: string;
}

const VIEWPORT_WIDTH = 375;
const VIEWPORT_HEIGHT = 668;

function formatKiB(bytes: number): string {
  return `${(bytes / 1024).toFixed(1)} KB`;
}

function buildViewport(chrome: ChromeMode, darkMode: boolean): ScionViewport {
  return {
    width: VIEWPORT_WIDTH,
    height: VIEWPORT_HEIGHT,
    scale: chrome === 'ios' ? 3 : 2.75,
    fontScale: 1.0,
    darkMode,
    top: chrome === 'ios' ? 46 : 36,
    bottom: chrome === 'ios' ? 26 : 18,
    left: 0,
    right: 0,
    keyboardHeight: 0,
    rtl: false,
  };
}

export default function ScionDevicePlayground({
  baseUrl,
  initialDemoId = 'scion-commerce',
  showAppSwitcher = true,
  compact = false,
  showcaseHref,
}: ScionDevicePlaygroundProps) {
  const normalizedBase = useMemo(() => baseUrl.replace(/\/$/, ''), [baseUrl]);

  const [manifest, setManifest] = useState<DemosManifest | null>(null);
  const [manifestError, setManifestError] = useState<string | null>(null);
  const [selectedId, setSelectedId] = useState<string>(initialDemoId);
  const [chrome, setChrome] = useState<ChromeMode>('ios');
  const [darkMode, setDarkMode] = useState<boolean>(true);
  const [showSource, setShowSource] = useState<boolean>(!compact);
  const [copiedSource, setCopiedSource] = useState<boolean>(false);
  const [loadingWasm, setLoadingWasm] = useState<boolean>(true);
  const [wasmError, setWasmError] = useState<string | null>(null);
  const [telemetry, setTelemetry] = useState<ScionTelemetry | null>(null);
  const [reloadNonce, setReloadNonce] = useState<number>(0);

  const surfaceRef = useRef<HTMLDivElement | null>(null);
  const instanceRef = useRef<ScionWasmInstance | null>(null);
  const activeDemoRef = useRef<DemoEntry | null>(null);

  // Load demos-manifest.json once (respecting BASE_URL)
  const fetchManifest = useCallback(async (signal?: AbortSignal) => {
    setManifestError(null);
    const url = `${normalizedBase}/demos/demos-manifest.json`;
    try {
      const resp = await fetch(url, { signal });
      if (!resp.ok) {
        throw new Error(`HTTP ${resp.status} fetching ${url}`);
      }
      const data = (await resp.json()) as DemosManifest;
      if (!data.demos || data.demos.length === 0) {
        throw new Error('demos-manifest.json contains no compiled demos');
      }
      setManifest(data);
      const chosen = data.demos.find((d) => d.id === initialDemoId) ?? data.demos[0];
      if (chosen) {
        setSelectedId(chosen.id);
        setDarkMode(chosen.default_dark);
      }
    } catch (err) {
      if ((err as Error).name === 'AbortError') return;
      setManifestError(err instanceof Error ? err.message : String(err));
      setLoadingWasm(false);
    }
  }, [normalizedBase, initialDemoId]);

  useEffect(() => {
    const ac = new AbortController();
    void fetchManifest(ac.signal);
    return () => ac.abort();
  }, [fetchManifest]);

  const activeDemo = useMemo<DemoEntry | null>(() => {
    if (!manifest) return null;
    return manifest.demos.find((d) => d.id === selectedId) ?? manifest.demos[0] ?? null;
  }, [manifest, selectedId]);

  useEffect(() => {
    activeDemoRef.current = activeDemo;
  }, [activeDemo]);

  // Mount Wasm when active demo or reloadNonce changes
  useEffect(() => {
    const container = surfaceRef.current;
    if (!activeDemo || !container) return;

    const ac = new AbortController();
    setLoadingWasm(true);
    setWasmError(null);
    setTelemetry(null);

    if (instanceRef.current) {
      instanceRef.current.destroy();
      instanceRef.current = null;
    }

    const wasmUrl = `${normalizedBase}/${activeDemo.wasm_file}`;
    const initialVp = buildViewport(chrome, darkMode);

    mountScionWasm({
      wasmUrl,
      container,
      viewport: initialVp,
      signal: ac.signal,
      onTelemetry: (t) => setTelemetry(t),
    })
      .then((inst) => {
        if (ac.signal.aborted) {
          inst.destroy();
          return;
        }
        instanceRef.current = inst;
        setLoadingWasm(false);
      })
      .catch((err) => {
        if ((err as Error).name === 'AbortError') return;
        setWasmError(err instanceof Error ? err.message : String(err));
        setLoadingWasm(false);
      });

    return () => {
      ac.abort();
      if (instanceRef.current) {
        instanceRef.current.destroy();
        instanceRef.current = null;
      }
    };
    // Intentionally omit chrome & darkMode here; they update live via setViewport below.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeDemo, normalizedBase, reloadNonce]);

  // Live update viewport when chrome or darkMode changes without re-fetching .wasm
  useEffect(() => {
    const inst = instanceRef.current;
    const demo = activeDemoRef.current;
    if (!inst || !demo) return;
    inst.setViewport(buildViewport(chrome, darkMode), demo.reinit_on_theme_change);
  }, [chrome, darkMode]);

  const handleSelectDemo = (demo: DemoEntry) => {
    if (demo.id === selectedId) return;
    setDarkMode(demo.default_dark);
    setSelectedId(demo.id);
    setCopiedSource(false);
  };

  const handleReset = () => {
    if (instanceRef.current) {
      instanceRef.current.reset(buildViewport(chrome, darkMode));
    } else {
      setReloadNonce((n) => n + 1);
    }
  };

  const handleCopySource = async () => {
    if (!activeDemo?.source_code) return;
    try {
      await navigator.clipboard.writeText(activeDemo.source_code);
      setCopiedSource(true);
      window.setTimeout(() => setCopiedSource(false), 1800);
    } catch {
      // Clipboard API unavailable in insecure contexts
    }
  };

  const highlightedLines = useMemo(() => {
    if (!activeDemo?.source_code) return [];
    return activeDemo.source_code.split('\n').map((line) => tokenizeRustLine(line));
  }, [activeDemo?.source_code]);

  const statusInk = darkMode ? '#f8fafc' : '#0f172a';
  const phoneFontFamily =
    chrome === 'ios'
      ? '-apple-system, BlinkMacSystemFont, "SF Pro Text", "SF Pro Display", system-ui, sans-serif'
      : 'Roboto, "Google Sans", "Segoe UI", system-ui, sans-serif';

  return (
    <div className="flex flex-col gap-5">
      {/* App Switcher Cards */}
      {showAppSwitcher && manifest && (
        <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
          {manifest.demos.map((demo) => {
            const active = demo.id === activeDemo?.id;
            return (
              <button
                key={demo.id}
                type="button"
                onClick={() => handleSelectDemo(demo)}
                aria-pressed={active}
                className="scion-card cursor-pointer p-4 text-left transition-all"
                style={{
                  borderColor: active ? 'var(--scion-accent)' : 'var(--scion-border)',
                  background: active ? 'var(--scion-surface-2)' : 'var(--scion-surface)',
                  boxShadow: active ? '0 0 0 1px var(--scion-accent-soft)' : 'none',
                }}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="text-sm font-bold" style={{ color: 'var(--scion-ink)' }}>
                    {demo.title}
                  </span>
                  <span
                    className={`scion-pill text-[11px] ${active ? 'scion-pill-verified' : ''}`}
                  >
                    {formatKiB(demo.gzip_bytes)} gz
                  </span>
                </div>
                <div
                  className="scion-mono mt-1 text-[11px]"
                  style={{ color: active ? 'var(--scion-accent)' : 'var(--scion-ink-muted)' }}
                >
                  {demo.subtitle}
                </div>
                <p
                  className="mt-2 mb-0 text-xs leading-relaxed"
                  style={{ color: 'var(--scion-ink-muted)' }}
                >
                  {demo.description}
                </p>
                <div className="mt-3 flex flex-wrap gap-1.5">
                  {demo.tags.map((tag) => (
                    <span
                      key={tag}
                      className="scion-mono rounded px-1.5 py-0.5 text-[10px]"
                      style={{
                        background: 'var(--scion-bg)',
                        border: '1px solid var(--scion-border)',
                        color: 'var(--scion-ink-muted)',
                      }}
                    >
                      {tag}
                    </span>
                  ))}
                </div>
              </button>
            );
          })}
        </div>
      )}

      {/* Control Bar + Interactive Stage */}
      <div className="scion-card overflow-hidden">
        {/* Top Toolbar */}
        <div
          className="flex flex-wrap items-center justify-between gap-3 px-4 py-3"
          style={{
            borderBottom: '1px solid var(--scion-border)',
            background: 'var(--scion-surface-2)',
          }}
        >
          <div className="flex flex-wrap items-center gap-2">
            <span className="scion-pill scion-pill-verified text-[11px]">
              <span
                className="inline-block h-1.5 w-1.5 rounded-full"
                style={{ background: 'var(--scion-emerald)' }}
              />
              Live Rust Wasm
            </span>
            {activeDemo && (
              <span className="scion-mono text-xs font-semibold" style={{ color: 'var(--scion-ink)' }}>
                {activeDemo.title}
              </span>
            )}
            {!showAppSwitcher && manifest && manifest.demos.length > 1 && (
              <div className="flex items-center gap-1 ml-1">
                {manifest.demos.map((d) => {
                  const active = d.id === activeDemo?.id;
                  return (
                    <button
                      key={d.id}
                      type="button"
                      onClick={() => handleSelectDemo(d)}
                      className="scion-mono cursor-pointer rounded px-2 py-1 text-[11px] transition-colors"
                      style={{
                        background: active ? 'var(--scion-accent-soft)' : 'transparent',
                        border: `1px solid ${active ? 'var(--scion-accent)' : 'var(--scion-border)'}`,
                        color: active ? 'var(--scion-accent)' : 'var(--scion-ink-muted)',
                      }}
                    >
                      {d.title}
                    </button>
                  );
                })}
              </div>
            )}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {/* iOS / Android Chrome Switch */}
            <div
              className="inline-flex rounded-md p-0.5"
              style={{
                background: 'var(--scion-bg)',
                border: '1px solid var(--scion-border)',
              }}
              role="group"
              aria-label="Device chrome"
            >
              {(['ios', 'android'] as const).map((mode) => {
                const active = chrome === mode;
                return (
                  <button
                    key={mode}
                    type="button"
                    onClick={() => setChrome(mode)}
                    className="scion-mono cursor-pointer rounded px-2.5 py-1 text-[11px] font-medium transition-colors"
                    style={{
                      background: active ? 'var(--scion-surface-2)' : 'transparent',
                      color: active ? 'var(--scion-ink)' : 'var(--scion-ink-muted)',
                      border: 'none',
                    }}
                  >
                    {mode === 'ios' ? 'iOS Chrome' : 'Android Chrome'}
                  </button>
                );
              })}
            </div>

            {/* Dark / Light Toggle */}
            <button
              type="button"
              onClick={() => setDarkMode((d) => !d)}
              className="scion-mono cursor-pointer rounded-md px-2.5 py-1 text-[11px] transition-colors"
              style={{
                background: 'var(--scion-surface)',
                border: '1px solid var(--scion-border)',
                color: 'var(--scion-ink)',
              }}
            >
              {darkMode ? 'Mode: Dark' : 'Mode: Light'}
            </button>

            {/* Reset App */}
            <button
              type="button"
              onClick={handleReset}
              className="scion-mono cursor-pointer rounded-md px-2.5 py-1 text-[11px] transition-colors"
              style={{
                background: 'var(--scion-surface)',
                border: '1px solid var(--scion-border)',
                color: 'var(--scion-ink-muted)',
              }}
            >
              Reset App
            </button>

            {/* Side-by-Side Rust Source Toggle */}
            <button
              type="button"
              onClick={() => setShowSource((s) => !s)}
              className="scion-mono cursor-pointer rounded-md px-2.5 py-1 text-[11px] font-medium transition-colors"
              style={{
                background: showSource ? 'var(--scion-accent-soft)' : 'var(--scion-surface)',
                border: `1px solid ${showSource ? 'var(--scion-accent)' : 'var(--scion-border)'}`,
                color: showSource ? 'var(--scion-accent)' : 'var(--scion-ink)',
              }}
            >
              {showSource ? 'Hide Rust Source' : 'Inspect Rust Source'}
            </button>

            {showcaseHref && (
              <a
                href={showcaseHref}
                className="scion-mono rounded-md px-2.5 py-1 text-[11px] no-underline"
                style={{
                  border: '1px solid var(--scion-border)',
                  color: 'var(--scion-accent)',
                }}
              >
                All Demos →
              </a>
            )}
          </div>
        </div>

        {/* Main Playground Body: Animated Phone Frame + Optional Rust Source Drawer */}
        <div
          className={`grid grid-cols-1 gap-6 p-5 sm:p-6 ${
            showSource ? 'lg:grid-cols-[minmax(385px,420px)_1fr]' : 'lg:grid-cols-1'
          }`}
          style={{
            background:
              'radial-gradient(ellipse at 30% 10%, rgba(245, 158, 11, 0.08), transparent 55%), radial-gradient(ellipse at 80% 90%, rgba(16, 185, 129, 0.07), transparent 50%)',
          }}
        >
          {/* Left / Center Column: Animated Hardware Phone Frame */}
          <div className="scion-phone-stage flex flex-col items-center justify-start">
            {manifestError ? (
              <div
                className="scion-card w-full max-w-[395px] p-5 text-left"
                style={{ borderColor: 'var(--scion-accent)' }}
              >
                <div className="scion-mono text-xs font-semibold" style={{ color: 'var(--scion-accent)' }}>
                  WASM DEMOS NOT BUILT YET
                </div>
                <p className="mt-2 mb-3 text-xs leading-relaxed" style={{ color: 'var(--scion-ink-muted)' }}>
                  Compiled <code className="scion-mono">.wasm</code> bundles are gitignored and generated locally on demand. Run this one-line command to compile the real Rust demos:
                </p>
                <pre className="scion-code-block m-0 text-xs">cd website &amp;&amp; npm run build:demos</pre>
                <p className="mt-2.5 mb-3 text-[11px]" style={{ color: 'var(--scion-ink-muted)' }}>
                  Details: {manifestError}
                </p>
                <button
                  type="button"
                  onClick={() => void fetchManifest()}
                  className="scion-btn-secondary cursor-pointer text-xs"
                >
                  Retry Load
                </button>
              </div>
            ) : (
              <div
                className="scion-phone-bezel relative select-none"
                style={{
                  width: '100%',
                  maxWidth: `${VIEWPORT_WIDTH + 20}px`,
                  padding: '10px',
                  borderRadius: chrome === 'ios' ? '48px' : '34px',
                  background:
                    chrome === 'ios'
                      ? 'linear-gradient(145deg, #2b3242 0%, #10141d 48%, #202736 100%)'
                      : 'linear-gradient(145deg, #27272a 0%, #111318 60%, #1f242e 100%)',
                  boxShadow:
                    '0 28px 64px -18px rgba(0, 0, 0, 0.72), 0 0 0 1px rgba(255, 255, 255, 0.08) inset',
                }}
              >
                {/* Hardware side buttons */}
                <span
                  aria-hidden="true"
                  className="hidden sm:block"
                  style={{
                    position: 'absolute',
                    left: '-3px',
                    top: '112px',
                    width: '3px',
                    height: '44px',
                    borderRadius: '2px 0 0 2px',
                    background: '#334155',
                  }}
                />
                <span
                  aria-hidden="true"
                  className="hidden sm:block"
                  style={{
                    position: 'absolute',
                    right: '-3px',
                    top: '132px',
                    width: '3px',
                    height: '62px',
                    borderRadius: '0 2px 2px 0',
                    background: '#334155',
                  }}
                />

                {/* Inner Screen Container */}
                <div
                  className="relative overflow-hidden"
                  style={{
                    width: '100%',
                    height: `${VIEWPORT_HEIGHT}px`,
                    borderRadius: chrome === 'ios' ? '38px' : '24px',
                    background: darkMode ? '#090b10' : '#f8f9fa',
                    fontFamily: phoneFontFamily,
                  }}
                >
                  {/* Simulated OS Status Bar Overlay (non-blocking) */}
                  <div
                    aria-hidden="true"
                    className="pointer-events-none absolute inset-x-0 top-0 z-20 flex items-center justify-between px-6"
                    style={{
                      height: chrome === 'ios' ? '44px' : '34px',
                      color: statusInk,
                      fontSize: '12px',
                      fontWeight: 600,
                    }}
                  >
                    <span className="scion-mono text-[11px]">{chrome === 'ios' ? '9:41' : '12:00'}</span>

                    {chrome === 'ios' ? (
                      <div
                        style={{
                          width: '96px',
                          height: '24px',
                          borderRadius: '999px',
                          background: '#05070b',
                          boxShadow: '0 0 0 1px rgba(255,255,255,0.06)',
                        }}
                      />
                    ) : (
                      <div
                        style={{
                          width: '12px',
                          height: '12px',
                          borderRadius: '999px',
                          background: '#05070b',
                          boxShadow: '0 0 0 1px rgba(255,255,255,0.12)',
                        }}
                      />
                    )}

                    <div className="flex items-center gap-1.5 text-[10px]">
                      <span className="scion-mono">5G</span>
                      <span
                        style={{
                          display: 'inline-block',
                          width: '18px',
                          height: '9px',
                          borderRadius: '2px',
                          border: `1px solid ${statusInk}`,
                          padding: '1px',
                        }}
                      >
                        <span
                          style={{
                            display: 'block',
                            width: '100%',
                            height: '100%',
                            background: statusInk,
                            borderRadius: '1px',
                          }}
                        />
                      </span>
                    </div>
                  </div>

                  {/* Loading Skeleton */}
                  {loadingWasm && !wasmError && (
                    <div
                      className="absolute inset-0 z-10 flex flex-col items-center justify-center gap-3 p-6 text-center"
                      style={{
                        background: darkMode ? '#0b0f17' : '#f8f9fa',
                        color: statusInk,
                      }}
                    >
                      <div
                        className="h-8 w-8 animate-spin rounded-full border-2 border-t-transparent"
                        style={{ borderColor: 'var(--scion-accent)', borderTopColor: 'transparent' }}
                      />
                      <div className="scion-mono text-xs font-semibold">
                        Instantiating {activeDemo?.package_name ?? 'Scion Wasm'}…
                      </div>
                      <div className="text-[11px] opacity-70">
                        Running scion-core + taffy 0.16.1 layout in WebAssembly
                      </div>
                    </div>
                  )}

                  {/* Wasm Error Fallback */}
                  {wasmError && (
                    <div
                      className="absolute inset-0 z-10 flex flex-col items-center justify-center gap-3 p-6 text-center"
                      style={{
                        background: darkMode ? '#0b0f17' : '#f8f9fa',
                        color: statusInk,
                      }}
                    >
                      <div className="scion-mono text-xs font-semibold" style={{ color: 'var(--scion-rose)' }}>
                        Failed to boot Wasm demo
                      </div>
                      <p className="m-0 text-xs opacity-80">{wasmError}</p>
                      <code className="scion-code-block text-[11px]">cd website &amp;&amp; npm run build:demos</code>
                      <button
                        type="button"
                        onClick={() => setReloadNonce((n) => n + 1)}
                        className="scion-btn-secondary cursor-pointer text-xs"
                      >
                        Retry
                      </button>
                    </div>
                  )}

                  {/* Real Scion Wasm DOM Mount Surface */}
                  <div
                    ref={surfaceRef}
                    data-scion-playground-root="true"
                    className="relative select-text"
                    style={{
                      width: `${VIEWPORT_WIDTH}px`,
                      height: `${VIEWPORT_HEIGHT}px`,
                      overflow: 'hidden',
                    }}
                  />

                  {/* Bottom Home Indicator / Gesture Pill */}
                  <div
                    aria-hidden="true"
                    className="pointer-events-none absolute inset-x-0 bottom-0 z-20 flex items-center justify-center"
                    style={{ height: chrome === 'ios' ? '22px' : '16px' }}
                  >
                    <div
                      style={{
                        width: chrome === 'ios' ? '120px' : '92px',
                        height: chrome === 'ios' ? '4px' : '3px',
                        borderRadius: '999px',
                        background: darkMode ? 'rgba(248,250,252,0.45)' : 'rgba(15,23,42,0.35)',
                      }}
                    />
                  </div>
                </div>
              </div>
            )}

            {/* Hint caption below device */}
            <div
              className="scion-mono mt-3 text-center text-[11px]"
              style={{ color: 'var(--scion-ink-muted)' }}
            >
              Tap buttons, switch tabs, type in inputs, and scroll directly inside the phone.
            </div>
          </div>

          {/* Right Column: Side-by-Side Rust Source Drawer */}
          {showSource && activeDemo && (
            <div
              className="flex min-w-0 flex-col overflow-hidden rounded-lg"
              style={{
                border: '1px solid var(--scion-border)',
                background: '#0d1118',
                maxHeight: `${VIEWPORT_HEIGHT + 24}px`,
              }}
            >
              <div
                className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2.5"
                style={{
                  borderBottom: '1px solid #222938',
                  background: '#111622',
                }}
              >
                <div className="flex items-center gap-2 min-w-0">
                  <span className="scion-mono truncate text-xs font-semibold" style={{ color: '#e6edf3' }}>
                    {activeDemo.source_path}
                  </span>
                  <span
                    className="scion-mono rounded px-1.5 py-0.5 text-[10px]"
                    style={{
                      background: 'rgba(245, 158, 11, 0.14)',
                      color: '#f59e0b',
                    }}
                  >
                    100% Safe Rust
                  </span>
                </div>
                <div className="flex items-center gap-2">
                  <a
                    href={`https://github.com/H4D3ZS/scion/blob/main/${activeDemo.source_path}`}
                    target="_blank"
                    rel="noopener noreferrer"
                    className="scion-mono text-[11px] no-underline hover:underline"
                    style={{ color: '#98a4b8' }}
                  >
                    GitHub ↗
                  </a>
                  <button
                    type="button"
                    onClick={() => void handleCopySource()}
                    className="scion-mono cursor-pointer rounded px-2 py-0.5 text-[11px]"
                    style={{
                      background: '#181f2e',
                      border: '1px solid #2d3648',
                      color: copiedSource ? '#10b981' : '#e6edf3',
                    }}
                  >
                    {copiedSource ? 'Copied' : 'Copy'}
                  </button>
                </div>
              </div>

              <div className="flex-1 overflow-auto p-3.5 text-[12px] leading-[1.55]">
                <pre className="scion-mono m-0" style={{ color: '#e6edf3' }}>
                  <code>
                    {highlightedLines.map((tokens, lineIdx) => (
                      <div key={lineIdx} className="flex">
                        <span
                          className="mr-3 inline-block w-7 shrink-0 select-none text-right"
                          style={{ color: '#4b566a' }}
                        >
                          {lineIdx + 1}
                        </span>
                        <span className="whitespace-pre">
                          {tokens.length === 0
                            ? '\u00a0'
                            : tokens.map((tok, tokIdx) => (
                                <span key={tokIdx} style={{ color: RUST_TOKEN_COLORS[tok.kind] }}>
                                  {tok.text}
                                </span>
                              ))}
                        </span>
                      </div>
                    ))}
                  </code>
                </pre>
              </div>
            </div>
          )}
        </div>

        {/* Interactive Telemetry Strip + Honest Architecture Footer */}
        <div
          className="flex flex-col gap-2.5 px-4 py-3 text-xs"
          style={{
            borderTop: '1px solid var(--scion-border)',
            background: 'var(--scion-surface-2)',
          }}
        >
          <div className="flex flex-wrap items-center gap-x-4 gap-y-1.5 scion-mono text-[11px]">
            {activeDemo && (
              <>
                <span style={{ color: 'var(--scion-ink)' }}>
                  Bundle:{' '}
                  <strong style={{ color: 'var(--scion-emerald)' }}>
                    {formatKiB(activeDemo.gzip_bytes)} gzipped
                  </strong>{' '}
                  <span style={{ color: 'var(--scion-ink-muted)' }}>
                    ({formatKiB(activeDemo.wasm_bytes)} raw)
                  </span>
                </span>
                <span style={{ color: 'var(--scion-ink-muted)' }}>
                  Target: <span style={{ color: 'var(--scion-ink)' }}>{activeDemo.target}</span>
                </span>
                <span style={{ color: 'var(--scion-ink-muted)' }}>
                  ABI: <span style={{ color: 'var(--scion-ink)' }}>SCOP v{activeDemo.abi_version}</span>
                </span>
              </>
            )}
            {telemetry && (
              <>
                <span style={{ color: 'var(--scion-ink-muted)' }}>
                  Nodes: <span style={{ color: 'var(--scion-ink)' }}>{telemetry.nodeCount}</span>
                </span>
                <span style={{ color: 'var(--scion-ink-muted)' }}>
                  Interactions:{' '}
                  <span style={{ color: 'var(--scion-accent)' }}>{telemetry.totalInteractions}</span>
                </span>
                <span style={{ color: 'var(--scion-ink-muted)' }}>
                  Last frame:{' '}
                  <span style={{ color: 'var(--scion-emerald)' }}>
                    {telemetry.lastLatencyMs.toFixed(2)} ms
                  </span>{' '}
                  ({telemetry.lastOpCount} ops · {telemetry.lastAction})
                </span>
              </>
            )}
          </div>

          <p className="m-0 text-[11px] leading-relaxed" style={{ color: 'var(--scion-ink-muted)' }}>
            This browser preview runs the exact Rust <code className="scion-mono">scion-core</code>{' '}
            + <code className="scion-mono">scion-layout</code> (<code className="scion-mono">taffy</code>) engine compiled to{' '}
            <code className="scion-mono">wasm32-unknown-unknown</code> via{' '}
            <code className="scion-mono">scion-web</code>. On physical iOS and Android devices, the
            same Safe Rust code compiles AOT to authentic <code className="scion-mono">UIKit</code>{' '}
            and Android Views with zero WebView or JS bridge.
          </p>
        </div>
      </div>
    </div>
  );
}
