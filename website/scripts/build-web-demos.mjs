#!/usr/bin/env node
/**
 * Compiles real Scion Framework showcase apps to `wasm32-unknown-unknown` (`--release`)
 * and writes `.wasm` bundles + `demos-manifest.json` into `website/public/demos/`.
 *
 * Outputs in `website/public/demos/` are gitignored and rebuilt cleanly on demand or in CI.
 * Uses `--message-format=json` to locate built `.wasm` artifacts reliably across both
 * stock upstream `cargo` and alternative cargo forks.
 */
import { execFileSync, spawnSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import zlib from 'node:zlib';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const websiteRoot = path.resolve(__dirname, '..');
const repoRoot = path.resolve(websiteRoot, '..');
const outRoot = path.join(websiteRoot, 'public', 'demos');

const DEMOS = [
  {
    id: 'scion-commerce',
    packageName: 'scion-commerce-wasm',
    title: 'Scion Commerce',
    subtitle: 'Storefront · CartBloc · Promo & Checkout',
    description:
      'Interactive hardware storefront built with Store<CartBloc>, Copy category filter signals, live quantity steppers, SAVE10 discount calculation, and reactive light/dark theme tokens.',
    sourcePath: 'examples/scion-commerce-wasm/src/lib.rs',
    tags: ['Store<Bloc>', 'Copy Signals', 'Dark/Light', 'Form Input'],
    featured: true,
    defaultDark: true,
    reinitOnThemeChange: true,
  },
  {
    id: 'scion-gallery',
    packageName: 'scion-gallery-wasm',
    title: 'Design System Gallery',
    subtitle: '5 Flagship Screens · Feed, Store, Chat, Money & Lab',
    description:
      'The complete first-party Scion design system compiled to WebAssembly: switch across five flagship tabs (Feed, Store, Chat, Money, Lab), explore components, and toggle light/dark mode.',
    sourcePath: 'examples/scion-gallery/src/lib.rs',
    tags: ['5 Flagship Tabs', 'Adaptive Nav', 'Design System', 'taffy Grid'],
    featured: false,
    defaultDark: false,
    reinitOnThemeChange: true,
  },
  {
    id: 'hello-lippie',
    packageName: 'hello-lippie-wasm',
    title: 'Hello Lippie',
    subtitle: 'Reference Counter · Two-Way Input · AutoGrid',
    description:
      'The minimal Scion starter app: Store<CounterBloc> tap counter, two-way Signal<String> text input, adaptive_stack button layout, and responsive taffy AutoGrid cards.',
    sourcePath: 'examples/hello-lippie/src/lib.rs',
    tags: ['Minimal Starter', 'Two-Way Signal', 'AutoGrid', 'Bloc'],
    featured: false,
    defaultDark: false,
    reinitOnThemeChange: false,
  },
];

function hasCommand(cmd) {
  const res = spawnSync(cmd, ['--version'], { stdio: 'ignore' });
  return res.status === 0;
}

function buildWasmPackage(packageName) {
  const args = [
    'build',
    '--release',
    '--lib',
    '--target',
    'wasm32-unknown-unknown',
    '--message-format=json',
    '-p',
    packageName,
  ];
  const res = spawnSync('cargo', args, {
    cwd: repoRoot,
    env: {
      ...process.env,
      CARGO_BUILD_JOBS: process.env.CARGO_BUILD_JOBS || '4',
      CARGO_PROFILE_RELEASE_OPT_LEVEL: 'z',
    },
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
  });

  if (res.status !== 0) {
    console.error(`[build-web-demos] cargo build failed for ${packageName}:`);
    if (res.stderr) console.error(res.stderr);
    if (res.stdout) console.error(res.stdout);
    process.exit(res.status || 1);
  }

  let wasmPath = null;
  const lines = (res.stdout || '').split('\n');
  for (let i = lines.length - 1; i >= 0; i--) {
    const line = lines[i].trim();
    if (!line.startsWith('{')) continue;
    try {
      const msg = JSON.parse(line);
      if (msg.reason === 'compiler-artifact' && Array.isArray(msg.filenames)) {
        const found = msg.filenames.find((f) => typeof f === 'string' && f.endsWith('.wasm'));
        if (found) {
          wasmPath = found;
          break;
        }
      }
    } catch {
      // ignore non-JSON lines
    }
  }

  if (!wasmPath || !fs.existsSync(wasmPath)) {
    console.error(`[build-web-demos] no .wasm artifact emitted for ${packageName}`);
    process.exit(1);
  }
  return wasmPath;
}

const useWasmOpt = hasCommand('wasm-opt');
if (useWasmOpt) {
  console.log('[build-web-demos] wasm-opt detected; applying -Oz post-pass');
} else {
  console.log('[build-web-demos] wasm-opt not found; shipping rustc opt-level=z output directly');
}

fs.mkdirSync(outRoot, { recursive: true });

const manifestDemos = [];

for (const demo of DEMOS) {
  const t0 = Date.now();
  console.log(`[build-web-demos] compiling ${demo.packageName} (wasm32-unknown-unknown --release)...`);
  const builtWasmPath = buildWasmPackage(demo.packageName);

  const demoDir = path.join(outRoot, demo.id);
  fs.mkdirSync(demoDir, { recursive: true });
  const destWasmPath = path.join(demoDir, 'app.wasm');
  fs.copyFileSync(builtWasmPath, destWasmPath);

  if (useWasmOpt) {
    execFileSync('wasm-opt', ['-Oz', '--enable-bulk-memory', '--enable-sign-ext', destWasmPath, '-o', destWasmPath], {
      stdio: 'inherit',
    });
  }

  const wasmBuf = fs.readFileSync(destWasmPath);
  const gzipBuf = zlib.gzipSync(wasmBuf, { level: 9 });
  const sha256 = crypto.createHash('sha256').update(wasmBuf).digest('hex');

  const absSource = path.join(repoRoot, demo.sourcePath);
  const fullSource = fs.existsSync(absSource) ? fs.readFileSync(absSource, 'utf8') : '';
  // Keep manifest payload lean while still showing complete source for concise demos
  // and the full entry + top screens for large files like scion-gallery.
  const maxLines = 420;
  const sourceLines = fullSource.split('\n');
  const sourceCode =
    sourceLines.length > maxLines
      ? `${sourceLines.slice(0, maxLines).join('\n')}\n\n// ... (${sourceLines.length - maxLines} more lines in ${demo.sourcePath})`
      : fullSource;

  const elapsedMs = Date.now() - t0;
  console.log(
    `[build-web-demos] ${demo.id}: ${(wasmBuf.length / 1024).toFixed(1)} KiB raw · ${(gzipBuf.length / 1024).toFixed(1)} KiB gzip (${elapsedMs} ms)`
  );

  manifestDemos.push({
    id: demo.id,
    package_name: demo.packageName,
    title: demo.title,
    subtitle: demo.subtitle,
    description: demo.description,
    wasm_file: `demos/${demo.id}/app.wasm`,
    wasm_bytes: wasmBuf.length,
    gzip_bytes: gzipBuf.length,
    sha256,
    abi_version: 2,
    target: 'wasm32-unknown-unknown',
    source_path: demo.sourcePath,
    source_code: sourceCode,
    tags: demo.tags,
    featured: demo.featured,
    default_dark: demo.defaultDark,
    reinit_on_theme_change: demo.reinitOnThemeChange,
  });
}

const manifest = {
  schema_version: 1,
  abi_version: 2,
  target: 'wasm32-unknown-unknown',
  wasm_opt: useWasmOpt,
  generated_at: new Date().toISOString(),
  demos: manifestDemos,
};

const manifestPath = path.join(outRoot, 'demos-manifest.json');
fs.writeFileSync(manifestPath, JSON.stringify(manifest, null, 2) + '\n');
console.log(
  `[build-web-demos] wrote ${path.relative(repoRoot, manifestPath)} (${manifestDemos.length} demos)`
);
