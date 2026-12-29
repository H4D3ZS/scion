/**
 * Strict TypeScript `scion-wasm-abi` v2 browser runtime and DOM mounter.
 *
 * Loads a real Rust `wasm32-unknown-unknown` Scion guest module (`.wasm`),
 * satisfies its sandboxed `scion_host` imports (`host_measure_text`,
 * `host_emit_effect`, `host_log`, `host_net`), decodes the binary `SCOP`
 * `MutationOp` stream (tags 1..=33), and mounts authentic HTML DOM elements
 * inside the provided phone viewport container.
 */

export interface ScionViewport {
  width: number;
  height: number;
  scale: number;
  fontScale: number;
  darkMode: boolean;
  top: number;
  bottom: number;
  left: number;
  right: number;
  keyboardHeight: number;
  rtl?: boolean;
}

export interface ScionTelemetry {
  abiVersion: number;
  nodeCount: number;
  lastOpCount: number;
  lastLatencyMs: number;
  totalInteractions: number;
  lastAction: string;
}

export interface ScionWasmInstance {
  setViewport: (vp: ScionViewport, reinit?: boolean) => void;
  reset: (vp: ScionViewport) => void;
  destroy: () => void;
}

interface ScionWasmExports {
  memory: WebAssembly.Memory;
  scion_abi_version: () => number;
  scion_alloc: (len: number) => number;
  scion_free: (ptr: number, len: number) => void;
  scion_init: (ptr: number, len: number) => bigint;
  scion_on_viewport: (ptr: number, len: number) => bigint;
  scion_dispatch_event: (ptr: number, len: number) => bigint;
  scion_advance_clock?: (ms: bigint) => bigint;
}

interface FrameBox {
  x: number;
  y: number;
  width: number;
  height: number;
}

interface Transition {
  durationMs: number;
  damping?: number;
  response?: number;
}

type DecodedOp =
  | { op: 'CreateView'; id: string; kind: number }
  | { op: 'DestroyView'; id: string }
  | { op: 'AttachChild'; parent: string; child: string; index: number }
  | { op: 'DetachChild'; parent: string; child: string }
  | {
      op: 'SetFrame';
      id: string;
      x: number;
      y: number;
      width: number;
      height: number;
      transition: Transition | null;
    }
  | { op: 'SetContentSize'; id: string; width: number; height: number }
  | { op: 'SetText'; id: string; text: string }
  | {
      op: 'SetTextStyle';
      id: string;
      fontSize: number;
      weight: number;
      colorRgba: number;
      fontFamily: string | null;
    }
  | {
      op: 'SetBackground';
      id: string;
      colorRgba: number;
      cornerRadius: number;
      borderWidth: number;
      borderRgba: number;
    }
  | {
      op: 'SetVisibility';
      id: string;
      hidden: boolean;
      opacity: number;
      transition: Transition | null;
    }
  | { op: 'BindEvent'; id: string; event: number; handlerId: string }
  | { op: 'SetImage'; id: string; contentMode: number; srcKind: number; src: Uint8Array | string }
  | {
      op: 'SetAccessibility';
      id: string;
      role: number;
      label: string | null;
      hint: string | null;
      disabled: boolean;
      testId: string | null;
    }
  | { op: 'SetImagePlaceholder'; id: string; colorRgba: number }
  | { op: 'SetFocus'; id: string | null }
  | {
      op: 'SetTransform';
      id: string;
      tx: number;
      ty: number;
      sx: number;
      sy: number;
      rot: number;
      opacity: number;
    }
  | { op: 'SetProgress'; id: string; fraction: number | null }
  | { op: 'SetScrollAxis'; id: string; axis: number }
  | { op: 'LoadWebView'; id: string; url: string }
  | { op: 'Noop' };

const EXPECTED_ABI_VERSION = 2;
const decoder = new TextDecoder();
const encoder = new TextEncoder();

export function rgbaToCss(rgba: number): string {
  const r = (rgba >>> 24) & 0xff;
  const g = (rgba >>> 16) & 0xff;
  const b = (rgba >>> 8) & 0xff;
  const a = (rgba & 0xff) / 255;
  return `rgba(${r}, ${g}, ${b}, ${a.toFixed(3)})`;
}

export function encodeViewport(vp: ScionViewport): Uint8Array {
  const buf = new ArrayBuffer(42);
  const dv = new DataView(buf);
  // Magic "SCVP"
  dv.setUint8(0, 0x53);
  dv.setUint8(1, 0x43);
  dv.setUint8(2, 0x56);
  dv.setUint8(3, 0x50);
  dv.setFloat32(4, vp.width, true);
  dv.setFloat32(8, vp.height, true);
  dv.setFloat32(12, vp.scale, true);
  dv.setFloat32(16, vp.fontScale, true);
  dv.setUint8(20, vp.darkMode ? 1 : 0);
  dv.setFloat32(21, vp.top, true);
  dv.setFloat32(25, vp.bottom, true);
  dv.setFloat32(29, vp.left, true);
  dv.setFloat32(33, vp.right, true);
  dv.setFloat32(37, vp.keyboardHeight, true);
  dv.setUint8(41, vp.rtl ? 1 : 0);
  return new Uint8Array(buf);
}

export function encodeGuestEvent(handlerId: string, kind: number, text = ''): Uint8Array {
  const textBytes = kind === 2 ? encoder.encode(text) : new Uint8Array(0);
  const total = 4 + 1 + 8 + 1 + (kind === 2 ? 4 + textBytes.length : 0);
  const buf = new ArrayBuffer(total);
  const dv = new DataView(buf);
  // Magic "SCEV"
  dv.setUint8(0, 0x53);
  dv.setUint8(1, 0x43);
  dv.setUint8(2, 0x45);
  dv.setUint8(3, 0x56);
  dv.setUint8(4, 1); // GuestEvent envelope
  dv.setBigUint64(5, BigInt(handlerId), true);
  dv.setUint8(13, kind);
  if (kind === 2) {
    dv.setUint32(14, textBytes.length, true);
    new Uint8Array(buf, 18).set(textBytes);
  }
  return new Uint8Array(buf);
}

export function decodeMutationOps(bytes: Uint8Array): DecodedOp[] {
  if (bytes.length < 8) return [];
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (
    bytes[0] !== 0x53 ||
    bytes[1] !== 0x43 ||
    bytes[2] !== 0x4f ||
    bytes[3] !== 0x50
  ) {
    throw new Error('Invalid SCOP mutation stream header');
  }
  let pos = 4;
  const count = dv.getUint32(pos, true);
  pos += 4;

  const readU8 = (): number => bytes[pos++] ?? 0;
  const readU16 = (): number => {
    const v = dv.getUint16(pos, true);
    pos += 2;
    return v;
  };
  const readU32 = (): number => {
    const v = dv.getUint32(pos, true);
    pos += 4;
    return v;
  };
  const readU64 = (): string => {
    const v = dv.getBigUint64(pos, true).toString();
    pos += 8;
    return v;
  };
  const readF32 = (): number => {
    const v = dv.getFloat32(pos, true);
    pos += 4;
    return v;
  };
  const readBytes = (): Uint8Array => {
    const len = readU32();
    const slice = bytes.subarray(pos, pos + len);
    pos += len;
    return slice;
  };
  const readStr = (): string => decoder.decode(readBytes());
  const readOptStr = (): string | null => (readU8() === 1 ? readStr() : null);
  const readTransition = (): Transition | null => {
    const k = readU8();
    if (k === 0) return null;
    const durationMs = readU32();
    if (k === 2) {
      const damping = readF32();
      const response = readF32();
      return { durationMs, damping, response };
    }
    return { durationMs };
  };

  const ops: DecodedOp[] = [];
  for (let i = 0; i < count; i++) {
    const tag = readU8();
    switch (tag) {
      case 1:
        ops.push({ op: 'CreateView', id: readU64(), kind: readU8() });
        break;
      case 2:
        ops.push({ op: 'DestroyView', id: readU64() });
        break;
      case 3:
        ops.push({ op: 'AttachChild', parent: readU64(), child: readU64(), index: readU32() });
        break;
      case 4:
        ops.push({ op: 'DetachChild', parent: readU64(), child: readU64() });
        break;
      case 5:
        ops.push({
          op: 'SetFrame',
          id: readU64(),
          x: readF32(),
          y: readF32(),
          width: readF32(),
          height: readF32(),
          transition: readTransition(),
        });
        break;
      case 6:
        ops.push({ op: 'SetContentSize', id: readU64(), width: readF32(), height: readF32() });
        break;
      case 7:
        ops.push({ op: 'SetText', id: readU64(), text: readStr() });
        break;
      case 8: {
        const id = readU64();
        const fontSize = readF32();
        const weight = readU16();
        const colorRgba = readU32();
        const fontFamily = readOptStr();
        ops.push({ op: 'SetTextStyle', id, fontSize, weight, colorRgba, fontFamily });
        break;
      }
      case 9:
        ops.push({
          op: 'SetBackground',
          id: readU64(),
          colorRgba: readU32(),
          cornerRadius: readF32(),
          borderWidth: readF32(),
          borderRgba: readU32(),
        });
        break;
      case 10:
        ops.push({
          op: 'SetVisibility',
          id: readU64(),
          hidden: readU8() === 1,
          opacity: readF32(),
          transition: readTransition(),
        });
        break;
      case 11:
        ops.push({ op: 'BindEvent', id: readU64(), event: readU8(), handlerId: readU64() });
        break;
      case 12: {
        const id = readU64();
        const contentMode = readU8();
        const srcKind = readU8();
        const src = srcKind === 0 ? readBytes() : readStr();
        ops.push({ op: 'SetImage', id, contentMode, srcKind, src });
        break;
      }
      case 13: {
        const id = readU64();
        const role = readU8();
        const label = readOptStr();
        const hint = readOptStr();
        const disabled = readU8() === 1;
        const testId = readOptStr();
        ops.push({ op: 'SetAccessibility', id, role, label, hint, disabled, testId });
        break;
      }
      case 14: // BindListTemplate
        readU64();
        readU32();
        readU32();
        ops.push({ op: 'Noop' });
        break;
      case 15: // UpdateListItem
        readU64();
        readU32();
        readU32();
        readU32();
        ops.push({ op: 'Noop' });
        break;
      case 16: // PushRoute
        readStr();
        readOptStr();
        readU8();
        ops.push({ op: 'Noop' });
        break;
      case 17: // PopRoute
        readU8();
        ops.push({ op: 'Noop' });
        break;
      case 18: {
        // PresentSheet
        readStr();
        const n = readU32();
        for (let j = 0; j < n; j++) readF32();
        readU8();
        ops.push({ op: 'Noop' });
        break;
      }
      case 19: // DismissSheet
        readU8();
        ops.push({ op: 'Noop' });
        break;
      case 20: // RegisterFont
        readStr();
        readU8();
        readBytes();
        ops.push({ op: 'Noop' });
        break;
      case 21:
        ops.push({ op: 'SetImagePlaceholder', id: readU64(), colorRgba: readU32() });
        break;
      case 22: {
        const has = readU8() === 1;
        ops.push({ op: 'SetFocus', id: has ? readU64() : null });
        break;
      }
      case 23: // SetReturnKeyType
        readU64();
        readU8();
        ops.push({ op: 'Noop' });
        break;
      case 24: // SetRefreshing
        readU64();
        readU8();
        ops.push({ op: 'Noop' });
        break;
      case 25: // PresentOverlay
        readU64();
        readU8();
        ops.push({ op: 'Noop' });
        break;
      case 26: // DismissOverlay
        readU64();
        ops.push({ op: 'Noop' });
        break;
      case 27:
        ops.push({
          op: 'SetTransform',
          id: readU64(),
          tx: readF32(),
          ty: readF32(),
          sx: readF32(),
          sy: readF32(),
          rot: readF32(),
          opacity: readF32(),
        });
        break;
      case 28: {
        const id = readU64();
        const kind = readU8();
        const fraction = kind === 0 ? readF32() : null;
        ops.push({ op: 'SetProgress', id, fraction });
        break;
      }
      case 29: // PerformHaptic
        readU8();
        ops.push({ op: 'Noop' });
        break;
      case 30:
        ops.push({ op: 'SetScrollAxis', id: readU64(), axis: readU8() });
        break;
      case 31: {
        const id = readU64();
        const url = readStr();
        for (let list = 0; list < 2; list++) {
          for (let n = readU32(); n > 0; n--) readStr();
        }
        ops.push({ op: 'LoadWebView', id, url });
        break;
      }
      case 32: // BindPlatformView
        readU64();
        readStr();
        readStr();
        readU8();
        ops.push({ op: 'Noop' });
        break;
      case 33: // UpdatePlatformView
        readU64();
        readStr();
        ops.push({ op: 'Noop' });
        break;
      case 34: {
        // RetainGhost: this preview has no exit animations, so the leaving view goes at once.
        const id = readU64();
        readU64();
        ops.push({ op: 'DestroyView', id });
        break;
      }
      default:
        throw new Error(`Unknown Scion SCOP mutation op tag ${tag}`);
    }
  }
  return ops;
}

const PHOTO_GRADIENTS = [
  ['#1e293b', '#f59e0b'],
  ['#0f172a', '#10b981'],
  ['#1e1b4b', '#38bdf8'],
  ['#27272a', '#f43f5e'],
  ['#0c4a6e', '#22d3ee'],
  ['#14532d', '#84cc16'],
];

function placeholderSvgDataUri(seed: string, fallbackBg: string): string {
  let hash = 0;
  for (let i = 0; i < seed.length; i++) hash = (hash * 31 + seed.charCodeAt(i)) | 0;
  const pair = PHOTO_GRADIENTS[Math.abs(hash) % PHOTO_GRADIENTS.length] ?? ['#1e293b', '#f59e0b'];
  const c1 = fallbackBg || pair[0];
  const c2 = pair[1];
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 200" preserveAspectRatio="none"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0%" stop-color="${c1}"/><stop offset="100%" stop-color="${c2}"/></linearGradient></defs><rect width="320" height="200" fill="url(#g)"/><circle cx="248" cy="56" r="44" fill="rgba(255,255,255,0.12)"/><circle cx="90" cy="165" r="70" fill="rgba(255,255,255,0.08)"/></svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

export async function mountScionWasm(options: {
  wasmUrl: string;
  container: HTMLElement;
  viewport: ScionViewport;
  signal?: AbortSignal;
  onTelemetry?: (t: ScionTelemetry) => void;
}): Promise<ScionWasmInstance> {
  const { wasmUrl, container, signal, onTelemetry } = options;
  const resp = await fetch(wasmUrl, { signal });
  if (!resp.ok) {
    throw new Error(`HTTP ${resp.status} loading ${wasmUrl}`);
  }
  const wasmBytes = await resp.arrayBuffer();
  if (signal?.aborted) {
    throw new DOMException('Aborted', 'AbortError');
  }

  let destroyed = false;
  let totalInteractions = 0;
  let views = new Map<string, HTMLElement>();
  let kinds = new Map<string, number>();
  let parents = new Map<string, string>();
  let childrenMap = new Map<string, Set<string>>();
  let frames = new Map<string, FrameBox>();
  let imageUrls = new Map<string, string>();
  let imagePlaceholders = new Map<string, string>();
  let wasmExports: ScionWasmExports | null = null;

  const measure = document.createElement('span');
  measure.style.cssText =
    'position:fixed;left:-9999px;top:-9999px;visibility:hidden;pointer-events:none;white-space:pre-wrap;overflow-wrap:anywhere;line-height:1.3;width:max-content;box-sizing:border-box;';
  document.body.appendChild(measure);

  const measureTextHost = (
    ptr: number,
    len: number,
    fontSize: number,
    weight: number,
    maxWidth: number
  ): bigint => {
    if (!wasmExports) return 0n;
    const text = decoder.decode(new Uint8Array(wasmExports.memory.buffer, ptr, len));
    measure.style.fontFamily = getComputedStyle(container).fontFamily || 'system-ui, sans-serif';
    measure.style.fontSize = `${fontSize}px`;
    measure.style.fontWeight = String(weight);
    measure.style.maxWidth = maxWidth < 0 ? 'none' : `${Math.max(1, maxWidth)}px`;
    measure.textContent = text.length === 0 ? '\u200b' : text;
    const rect = measure.getBoundingClientRect();
    const w = text.length === 0 ? 0 : Math.ceil(rect.width + 1);
    const h = Math.ceil(Math.max(rect.height, fontSize * 1.25));
    const f32 = new Float32Array([w, h]);
    const u32 = new Uint32Array(f32.buffer);
    return (BigInt(u32[0] ?? 0) << 32n) | BigInt(u32[1] ?? 0);
  };

  const instantiate = async (): Promise<ScionWasmExports> => {
    const imports = {
      scion_host: {
        host_measure_text: measureTextHost,
        host_emit_effect: () => 0,
        host_net: () => -4,
        host_log: (level: number, ptr: number, len: number) => {
          if (!wasmExports) return;
          const msg = decoder.decode(new Uint8Array(wasmExports.memory.buffer, ptr, len));
          if (level >= 3) console.warn(`[scion-wasm] ${msg}`);
        },
      },
    };
    const { instance } = await WebAssembly.instantiate(wasmBytes, imports);
    const exportsObj = instance.exports as unknown as ScionWasmExports;
    const abi = exportsObj.scion_abi_version();
    if (abi !== EXPECTED_ABI_VERSION) {
      throw new Error(`Unsupported Scion Wasm ABI v${abi} (expected v${EXPECTED_ABI_VERSION})`);
    }
    return exportsObj;
  };

  const clearDom = () => {
    for (const url of imageUrls.values()) {
      URL.revokeObjectURL(url);
    }
    imageUrls.clear();
    imagePlaceholders.clear();
    views.clear();
    kinds.clear();
    parents.clear();
    childrenMap.clear();
    frames.clear();
    container.replaceChildren();
  };

  const callBytes = (
    fn: (ptr: number, len: number) => bigint,
    inputBytes: Uint8Array
  ): DecodedOp[] => {
    if (!wasmExports) return [];
    const ptr = wasmExports.scion_alloc(inputBytes.length);
    new Uint8Array(wasmExports.memory.buffer, ptr, inputBytes.length).set(inputBytes);
    const packed = fn(ptr, inputBytes.length);
    wasmExports.scion_free(ptr, inputBytes.length);
    const outPtr = Number(packed >> 32n);
    const outLen = Number(packed & 0xffffffffn);
    if (outLen === 0) return [];
    const copy = new Uint8Array(wasmExports.memory.buffer, outPtr, outLen).slice();
    wasmExports.scion_free(outPtr, outLen);
    return decodeMutationOps(copy);
  };

  const positionElement = (id: string) => {
    const el = views.get(id);
    const frame = frames.get(id);
    if (!el || !frame) return;
    const parentId = parents.get(id);
    const parentFrame = parentId ? frames.get(parentId) : undefined;
    const originX = parentFrame ? parentFrame.x : 0;
    const originY = parentFrame ? parentFrame.y : 0;
    el.style.left = `${frame.x - originX}px`;
    el.style.top = `${frame.y - originY}px`;
    el.style.width = `${frame.width}px`;
    el.style.height = `${frame.height}px`;
  };

  const emitTelemetry = (opCount: number, latencyMs: number, action: string) => {
    if (!onTelemetry || !wasmExports) return;
    onTelemetry({
      abiVersion: wasmExports.scion_abi_version(),
      nodeCount: views.size,
      lastOpCount: opCount,
      lastLatencyMs: latencyMs,
      totalInteractions,
      lastAction: action,
    });
  };

  const dispatchGuestEvent = (handlerId: string, kind: number, text = '', actionLabel = 'Tap') => {
    if (destroyed || !wasmExports) return;
    const t0 = performance.now();
    const ops = callBytes(
      wasmExports.scion_dispatch_event,
      encodeGuestEvent(handlerId, kind, text)
    );
    applyOps(ops);
    const dt = performance.now() - t0;
    totalInteractions += 1;
    emitTelemetry(ops.length, dt, actionLabel);
  };

  const applyOps = (ops: DecodedOp[]) => {
    for (const op of ops) {
      switch (op.op) {
        case 'CreateView': {
          const tag =
            op.kind === 2
              ? 'span'
              : op.kind === 3
                ? 'button'
                : op.kind === 4
                  ? 'input'
                  : op.kind === 8
                    ? 'img'
                    : op.kind === 9
                      ? 'progress'
                      : op.kind === 11
                        ? 'iframe'
                        : op.kind === 12
                          ? 'textarea'
                          : 'div';
          const el = document.createElement(tag);
          el.dataset.nodeId = op.id;
          el.style.position = 'absolute';
          el.style.boxSizing = 'border-box';
          el.style.margin = '0';

          if (op.kind === 2) {
            el.style.display = 'block';
            el.style.lineHeight = '1.3';
            el.style.whiteSpace = 'pre-wrap';
            el.style.overflowWrap = 'break-word';
          }
          if (op.kind === 3) {
            (el as HTMLButtonElement).type = 'button';
            el.style.border = 'none';
            el.style.cursor = 'pointer';
            el.style.display = 'flex';
            el.style.alignItems = 'center';
            el.style.justifyContent = 'center';
            el.style.textAlign = 'center';
            el.style.padding = '0 8px';
            el.style.userSelect = 'none';
            el.style.fontFamily = 'inherit';
            el.style.transition = 'transform 110ms ease, opacity 120ms ease';
            el.addEventListener('pointerdown', () => {
              el.style.transform = 'scale(0.97)';
            });
            const restore = () => {
              el.style.transform = '';
            };
            el.addEventListener('pointerup', restore);
            el.addEventListener('pointerleave', restore);
            el.addEventListener('pointercancel', restore);
          }
          if (op.kind === 4 || op.kind === 12) {
            el.style.padding = '0 10px';
            el.style.outline = 'none';
            el.style.fontFamily = 'inherit';
            el.style.border = 'none';
          }
          if (op.kind === 5 || op.kind === 6) {
            el.style.overflowY = 'auto';
            el.style.overflowX = 'hidden';
            el.style.scrollbarWidth = 'thin';
          }
          if (op.kind === 8) {
            el.style.objectFit = 'cover';
            el.style.display = 'block';
          }
          if (op.kind === 11) {
            el.setAttribute('sandbox', 'allow-scripts allow-forms');
            el.style.border = 'none';
          }
          if (op.kind === 13) {
            el.style.display = 'flex';
            el.style.alignItems = 'center';
            el.style.justifyContent = 'center';
            el.style.fontSize = '11px';
            el.style.opacity = '0.75';
            el.textContent = 'Native Platform View (iOS / Android)';
          }

          views.set(op.id, el);
          kinds.set(op.id, op.kind);
          break;
        }
        case 'DestroyView': {
          views.get(op.id)?.remove();
          views.delete(op.id);
          kinds.delete(op.id);
          frames.delete(op.id);
          const oldParent = parents.get(op.id);
          if (oldParent) {
            childrenMap.get(oldParent)?.delete(op.id);
            parents.delete(op.id);
          }
          childrenMap.delete(op.id);
          const imgUrl = imageUrls.get(op.id);
          if (imgUrl) {
            URL.revokeObjectURL(imgUrl);
            imageUrls.delete(op.id);
          }
          imagePlaceholders.delete(op.id);
          break;
        }
        case 'AttachChild': {
          const p = views.get(op.parent);
          const c = views.get(op.child);
          if (p && c) {
            const prevParent = parents.get(op.child);
            if (prevParent && prevParent !== op.parent) {
              childrenMap.get(prevParent)?.delete(op.child);
            }
            parents.set(op.child, op.parent);
            let set = childrenMap.get(op.parent);
            if (!set) {
              set = new Set();
              childrenMap.set(op.parent, set);
            }
            set.add(op.child);
            c.remove();
            p.insertBefore(c, p.children[op.index] ?? null);
            positionElement(op.child);
          }
          break;
        }
        case 'DetachChild': {
          views.get(op.child)?.remove();
          childrenMap.get(op.parent)?.delete(op.child);
          parents.delete(op.child);
          break;
        }
        case 'SetFrame': {
          const el = views.get(op.id);
          frames.set(op.id, { x: op.x, y: op.y, width: op.width, height: op.height });
          if (el) {
            if (op.transition) {
              el.style.transition = `left ${op.transition.durationMs}ms ease, top ${op.transition.durationMs}ms ease, width ${op.transition.durationMs}ms ease, height ${op.transition.durationMs}ms ease`;
            }
            positionElement(op.id);
            const kids = childrenMap.get(op.id);
            if (kids) {
              for (const kid of kids) positionElement(kid);
            }
          }
          break;
        }
        case 'SetContentSize': {
          const el = views.get(op.id);
          if (el) {
            let spacer = el.querySelector<HTMLElement>(':scope > [data-scion-spacer="1"]');
            if (!spacer) {
              spacer = document.createElement('div');
              spacer.dataset.scionSpacer = '1';
              spacer.style.cssText =
                'position:absolute;left:0;top:0;width:1px;pointer-events:none;visibility:hidden;';
              el.appendChild(spacer);
            }
            spacer.style.width = `${Math.max(1, op.width)}px`;
            spacer.style.height = `${Math.max(1, op.height)}px`;
          }
          break;
        }
        case 'SetText': {
          const el = views.get(op.id);
          if (el) {
            if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
              if (el.value !== op.text) el.value = op.text;
            } else {
              el.textContent = op.text;
            }
          }
          break;
        }
        case 'SetTextStyle': {
          const el = views.get(op.id);
          if (el) {
            el.style.fontSize = `${op.fontSize}px`;
            el.style.fontWeight = String(op.weight);
            el.style.color = rgbaToCss(op.colorRgba);
            if (op.fontFamily && !op.fontFamily.startsWith('scion:')) {
              el.style.fontFamily = `"${op.fontFamily}", inherit`;
            }
          }
          break;
        }
        case 'SetBackground': {
          const el = views.get(op.id);
          if (el) {
            el.style.background = rgbaToCss(op.colorRgba);
            el.style.borderRadius = `${op.cornerRadius}px`;
            if (op.borderWidth > 0) {
              el.style.border = `${op.borderWidth}px solid ${rgbaToCss(op.borderRgba)}`;
            } else if (kinds.get(op.id) !== 3) {
              el.style.border = 'none';
            }
          }
          break;
        }
        case 'SetVisibility': {
          const el = views.get(op.id);
          if (el) {
            if (op.transition) {
              el.style.transition = `opacity ${op.transition.durationMs}ms ease`;
            }
            el.style.display = op.hidden ? 'none' : '';
            el.style.opacity = String(op.opacity);
          }
          break;
        }
        case 'SetAccessibility': {
          const el = views.get(op.id);
          if (el) {
            if (op.label) el.setAttribute('aria-label', op.label);
            if (op.hint) el.setAttribute('aria-description', op.hint);
            if (op.testId) el.setAttribute('data-testid', op.testId);
            if (op.disabled) el.setAttribute('aria-disabled', 'true');
            else el.removeAttribute('aria-disabled');
          }
          break;
        }
        case 'SetImagePlaceholder': {
          const css = rgbaToCss(op.colorRgba);
          imagePlaceholders.set(op.id, css);
          const el = views.get(op.id);
          if (el) el.style.background = css;
          break;
        }
        case 'SetImage': {
          const el = views.get(op.id);
          if (el instanceof HTMLImageElement) {
            el.style.objectFit =
              op.contentMode === 1 ? 'contain' : op.contentMode === 2 ? 'fill' : 'cover';
            const prevUrl = imageUrls.get(op.id);
            if (prevUrl) {
              URL.revokeObjectURL(prevUrl);
              imageUrls.delete(op.id);
            }
            if (op.srcKind === 0 && op.src instanceof Uint8Array) {
              const safeBytes = new Uint8Array(op.src);
              const url = URL.createObjectURL(new Blob([safeBytes]));
              imageUrls.set(op.id, url);
              el.src = url;
            } else if (typeof op.src === 'string') {
              if (op.src.startsWith('http://') || op.src.startsWith('https://') || op.src.startsWith('data:')) {
                el.src = op.src;
              } else {
                // Local `file://` or bundled asset paths have no browser filesystem;
                // render a crisp deterministic gradient SVG placeholder instead.
                el.src = placeholderSvgDataUri(op.src, imagePlaceholders.get(op.id) ?? '');
              }
            }
          }
          break;
        }
        case 'SetTransform': {
          const el = views.get(op.id);
          if (el) {
            el.style.transform = `translate(${op.tx}px, ${op.ty}px) rotate(${op.rot}rad) scale(${op.sx}, ${op.sy})`;
            el.style.opacity = String(op.opacity);
          }
          break;
        }
        case 'SetProgress': {
          const el = views.get(op.id);
          if (el) {
            if (op.fraction === null) {
              el.removeAttribute('value');
            } else {
              el.setAttribute('max', '1');
              el.setAttribute('value', String(Math.max(0, Math.min(1, op.fraction))));
            }
          }
          break;
        }
        case 'SetScrollAxis': {
          const el = views.get(op.id);
          if (el) {
            if (op.axis === 0) {
              el.style.overflowX = 'hidden';
              el.style.overflowY = 'auto';
            } else if (op.axis === 1) {
              el.style.overflowX = 'auto';
              el.style.overflowY = 'hidden';
            } else {
              el.style.overflowX = 'auto';
              el.style.overflowY = 'auto';
            }
          }
          break;
        }
        case 'SetFocus': {
          if (op.id) {
            views.get(op.id)?.focus();
          } else if (document.activeElement instanceof HTMLElement) {
            document.activeElement.blur();
          }
          break;
        }
        case 'LoadWebView': {
          const el = views.get(op.id);
          if (el instanceof HTMLIFrameElement) el.src = op.url;
          break;
        }
        case 'BindEvent': {
          const el = views.get(op.id);
          if (!el) break;
          if (op.event === 0) {
            el.style.cursor = 'pointer';
            el.onclick = (e) => {
              e.stopPropagation();
              const label =
                el.getAttribute('aria-label') ||
                el.textContent?.trim().slice(0, 24) ||
                `node #${op.id}`;
              dispatchGuestEvent(op.handlerId, 1, '', `Tap "${label}"`);
            };
          } else if (op.event === 1) {
            el.oninput = (e) => {
              const target = e.target as HTMLInputElement | HTMLTextAreaElement;
              dispatchGuestEvent(op.handlerId, 2, target.value, 'Text input');
            };
          }
          break;
        }
        case 'Noop':
          break;
      }
    }

    // Attach any unparented root views (handles both Screen-rooted and ZStack-rooted apps)
    for (const [id, el] of views.entries()) {
      if (!parents.has(id) && el.parentElement !== container) {
        container.appendChild(el);
        positionElement(id);
      }
    }
  };

  const bootFresh = async (vp: ScionViewport, action: string) => {
    clearDom();
    wasmExports = await instantiate();
    if (destroyed) return;
    const t0 = performance.now();
    const ops = callBytes(wasmExports.scion_init, encodeViewport(vp));
    applyOps(ops);
    const dt = performance.now() - t0;
    emitTelemetry(ops.length, dt, action);
  };

  await bootFresh(options.viewport, 'Mounted Wasm');

  return {
    setViewport(vp: ScionViewport, reinit = false) {
      if (destroyed || !wasmExports) return;
      if (reinit) {
        // Re-run `scion_init` on the same module so apps that resolve theme tokens
        // at build time (like scion-gallery & scion-commerce) swap palettes cleanly.
        clearDom();
        const t0 = performance.now();
        const ops = callBytes(wasmExports.scion_init, encodeViewport(vp));
        applyOps(ops);
        const dt = performance.now() - t0;
        totalInteractions += 1;
        emitTelemetry(ops.length, dt, vp.darkMode ? 'Theme: Dark' : 'Theme: Light');
        return;
      }
      const t0 = performance.now();
      const ops = callBytes(wasmExports.scion_on_viewport, encodeViewport(vp));
      applyOps(ops);
      const dt = performance.now() - t0;
      totalInteractions += 1;
      emitTelemetry(ops.length, dt, vp.darkMode ? 'Viewport: Dark' : 'Viewport: Light');
    },
    reset(vp: ScionViewport) {
      if (destroyed) return;
      totalInteractions = 0;
      void bootFresh(vp, 'Reset app');
    },
    destroy() {
      destroyed = true;
      clearDom();
      measure.remove();
      wasmExports = null;
    },
  };
}
