//! Self-contained, zero-Node/zero-npm HTML preview shell (`375x812`, `393x852`, `834x1194`,
//! light/dark toggle) and thin vanilla-JS `SCOP` binary `MutationOp` DOM mounter + `window.scionAgent`
//! bridge emitted by `scion web build` / `scion web dev`.

/// Generates the self-contained `index.html` Website View shell hosting the Scion `.wasm` app
/// inside a responsive mobile device preview frame with zero npm/Node.js dependencies.
pub fn generate_web_shell_html(
    app_name: &str,
    wasm_filename: &str,
    js_loader_filename: &str,
) -> String {
    let escaped_name = app_name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>{escaped_name} — Scion Website View</title>
  <style>
    :root {{
      --shell-bg: #0f172a;
      --shell-panel: #1e293b;
      --shell-border: #334155;
      --shell-text: #f8fafc;
      --shell-muted: #94a3b8;
      --accent: #3b82f6;
    }}
    * {{ box-sizing: border-box; }}
    body {{
      margin: 0;
      min-height: 100vh;
      font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI", Roboto, sans-serif;
      background: var(--shell-bg);
      color: var(--shell-text);
      display: flex;
      flex-direction: column;
      align-items: center;
      padding: 16px;
      gap: 16px;
    }}
    header.toolbar {{
      width: 100%;
      max-width: 960px;
      background: var(--shell-panel);
      border: 1px solid var(--shell-border);
      border-radius: 12px;
      padding: 10px 14px;
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      justify-content: space-between;
      gap: 10px;
    }}
    .brand {{ font-weight: 700; font-size: 14px; letter-spacing: 0.02em; }}
    .controls {{ display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }}
    .controls button {{
      background: transparent;
      color: var(--shell-text);
      border: 1px solid var(--shell-border);
      border-radius: 8px;
      padding: 6px 10px;
      font-size: 12px;
      cursor: pointer;
    }}
    .controls button.active {{
      background: var(--accent);
      border-color: var(--accent);
    }}
    .device-bezel {{
      border: 10px solid #020617;
      border-radius: 36px;
      box-shadow: 0 24px 60px rgba(0, 0, 0, 0.55);
      overflow: hidden;
      background: #ffffff;
      transition: width 180ms ease, height 180ms ease;
    }}
    #scion-root {{
      position: relative;
      overflow: hidden;
      width: 375px;
      height: 812px;
    }}
    #scion-root * {{ box-sizing: border-box; }}
    .status-bar {{
      font-size: 12px;
      color: var(--shell-muted);
    }}
  </style>
</head>
<body>
  <header class="toolbar">
    <div class="brand">Scion Website View &middot; {escaped_name}</div>
    <div class="controls">
      <button data-preset="375x812" class="active">375&times;812</button>
      <button data-preset="393x852">393&times;852</button>
      <button data-preset="834x1194">834&times;1194</button>
      <button id="theme-toggle">Theme: Light</button>
    </div>
  </header>
  <main class="device-bezel">
    <div id="scion-root" data-wasm="{wasm_filename}"></div>
  </main>
  <div id="scion-status" class="status-bar">Loading {wasm_filename}&hellip;</div>
  <script type="module" src="./{js_loader_filename}"></script>
</body>
</html>
"#
    )
}

/// The `window.scionAgent` browser-agent inspection/synthetic-input bridge (`inspect_tree`,
/// `get_stores`, `tap_node`, `type_text`, `advance_clock`). Emitted ONLY into dev bundles; a
/// release bundle (`scion web build --release`, no `--dev-bridge`) ships zero inspection or
/// synthetic-input hooks so a shipped app exposes no agent-drivable surface.
const AGENT_BRIDGE_JS: &str = r#"
  // Browser AI agent bridge matching `scion mcp` surface (dev bundles only)
  window.scionAgent = {
    inspect_tree: () => Array.from(views.entries()).map(([id, el]) => ({
      node_id: id,
      tag_name: el.tagName.toLowerCase(),
      text: el.tagName === "INPUT" ? el.value : el.textContent,
      a11y_label: el.getAttribute("aria-label"),
      frame: frames.get(id) ?? null,
    })),
    get_stores: () => {
      const packed = wasmExports.scion_store_summary();
      const ptr = Number(packed >> 32n), len = Number(packed & 0xffffffffn);
      try { return JSON.parse(new TextDecoder().decode(new Uint8Array(wasmExports.memory.buffer, ptr, len))); }
      finally { wasmExports.scion_free(ptr, len); }
    },
    tap_node: (nodeId) => {
      const h = handlers.get(`${nodeId}:0`);
      if (!h) return { ok: false };
      applyOps(callBytes(wasmExports.scion_dispatch_event, encodeGuestEvent(h, 1)));
      return { ok: true, tree: window.scionAgent.inspect_tree() };
    },
    type_text: (nodeId, text) => {
      const h = handlers.get(`${nodeId}:1`);
      if (!h) return { ok: false };
      applyOps(callBytes(wasmExports.scion_dispatch_event, encodeGuestEvent(h, 2, text)));
      return { ok: true, tree: window.scionAgent.inspect_tree() };
    },
    advance_clock: (ms) => {
      const packed = wasmExports.scion_advance_clock(BigInt(ms));
      const outPtr = Number(packed >> 32n);
      const outLen = Number(packed & 0xffffffffn);
      if (outLen > 0) {
        const copy = new Uint8Array(wasmExports.memory.buffer, outPtr, outLen).slice();
        wasmExports.scion_free(outPtr, outLen);
        applyOps(decodeMutationOps(copy));
      }
      return { ok: true, tree: window.scionAgent.inspect_tree() };
    },
  };
"#;

/// Generates the thin, zero-npm ES module loader (`scion-loader.js`) that instantiates the
/// `wasm32-unknown-unknown` Scion guest module with sandboxed `scion_host` imports and decodes the
/// `SCOP` binary `MutationOp` stream into authentic HTML DOM nodes.
///
/// When `include_dev_bridge` is `true`, the dev-only `window.scionAgent` inspection/synthetic-input
/// bridge ([`AGENT_BRIDGE_JS`]) is appended. Release bundles pass `false` so zero agent hooks ship.
pub fn generate_web_loader_js(wasm_filename: &str, include_dev_bridge: bool) -> String {
    let agent_bridge = if include_dev_bridge {
        AGENT_BRIDGE_JS
    } else {
        ""
    };
    let abi_version = scion_wasm_abi::ABI_VERSION;
    format!(
        r#"// Project Scion Website View thin zero-npm DOM mounter & AI agent bridge
// Loads `{wasm_filename}`, binds sandboxed `scion_host` imports, mounts `SCOP` MutationOps.

const PRESETS = {{
  "375x812": {{ width: 375, height: 812, scale: 3, top: 47, bottom: 34, left: 0, right: 0 }},
  "393x852": {{ width: 393, height: 852, scale: 3, top: 59, bottom: 34, left: 0, right: 0 }},
  "834x1194": {{ width: 834, height: 1194, scale: 2, top: 24, bottom: 20, left: 0, right: 0 }},
}};

const decoder = new TextDecoder();
const encoder = new TextEncoder();

function rgbaToCss(rgba) {{
  const r = (rgba >>> 24) & 0xff;
  const g = (rgba >>> 16) & 0xff;
  const b = (rgba >>> 8) & 0xff;
  const a = (rgba & 0xff) / 255;
  return `rgba(${{r}}, ${{g}}, ${{b}}, ${{a.toFixed(3)}})`;
}}

function encodeViewport(vp) {{
  const buf = new ArrayBuffer(45);
  const dv = new DataView(buf);
  dv.setUint8(0, 0x53); dv.setUint8(1, 0x43); dv.setUint8(2, 0x56); dv.setUint8(3, 0x50); // SCVP
  dv.setFloat32(4, vp.width, true);
  dv.setFloat32(8, vp.height, true);
  dv.setFloat32(12, vp.scale, true);
  dv.setFloat32(16, vp.fontScale ?? 1.0, true);
  dv.setUint8(20, vp.darkMode ? 1 : 0);
  dv.setFloat32(21, vp.top, true);
  dv.setFloat32(25, vp.bottom, true);
  dv.setFloat32(29, vp.left, true);
  dv.setFloat32(33, vp.right, true);
  dv.setFloat32(37, vp.keyboardHeight ?? 0, true);
  dv.setUint8(41, vp.rtl ? 1 : 0);
  return new Uint8Array(buf, 0, 42);
}}

function encodeGuestEvent(handlerId, kind, text = "") {{
  const textBytes = kind === 2 ? encoder.encode(text) : new Uint8Array(0);
  const total = 4 + 1 + 8 + 1 + (kind === 2 ? 4 + textBytes.length : 0);
  const buf = new ArrayBuffer(total);
  const dv = new DataView(buf);
  dv.setUint8(0, 0x53); dv.setUint8(1, 0x43); dv.setUint8(2, 0x45); dv.setUint8(3, 0x56); // SCEV
  dv.setUint8(4, 1); // GuestEvent envelope
  dv.setBigUint64(5, BigInt(handlerId), true);
  dv.setUint8(13, kind);
  if (kind === 2) {{
    dv.setUint32(14, textBytes.length, true);
    new Uint8Array(buf, 18).set(textBytes);
  }}
  return new Uint8Array(buf);
}}

function decodeMutationOps(bytes) {{
  if (bytes.length < 8) return [];
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let pos = 4; // skip SCOP magic
  const count = dv.getUint32(pos, true); pos += 4;
  const readU64 = () => {{ const v = dv.getBigUint64(pos, true).toString(); pos += 8; return v; }};
  const readF32 = () => {{ const v = dv.getFloat32(pos, true); pos += 4; return v; }};
  const readU32 = () => {{ const v = dv.getUint32(pos, true); pos += 4; return v; }};
  const readBytes = () => {{ const len = readU32(); const s = bytes.subarray(pos, pos + len); pos += len; return s; }};
  const readStr = () => decoder.decode(readBytes());
  const readOptStr = () => bytes[pos++] === 1 ? readStr() : null;
  const readTransition = () => {{
    const k = bytes[pos++];
    if (k === 0) return null;
    const durationMs = readU32();
    if (k === 2) {{ const damping = readF32(); const response = readF32(); return {{ durationMs, damping, response }}; }}
    return {{ durationMs }};
  }};
  const ops = [];
  for (let i = 0; i < count; i++) {{
    const tag = bytes[pos++];
    switch (tag) {{
      case 1: ops.push({{ op: "CreateView", id: readU64(), kind: bytes[pos++] }}); break;
      case 2: ops.push({{ op: "DestroyView", id: readU64() }}); break;
      case 3: ops.push({{ op: "AttachChild", parent: readU64(), child: readU64(), index: readU32() }}); break;
      case 4: ops.push({{ op: "DetachChild", parent: readU64(), child: readU64() }}); break;
      case 5: ops.push({{ op: "SetFrame", id: readU64(), x: readF32(), y: readF32(), width: readF32(), height: readF32(), transition: readTransition() }}); break;
      case 6: ops.push({{ op: "SetContentSize", id: readU64(), width: readF32(), height: readF32() }}); break;
      case 7: ops.push({{ op: "SetText", id: readU64(), text: readStr() }}); break;
      case 8: {{ const id = readU64(); const fontSize = readF32(); const weight = dv.getUint16(pos, true); pos += 2; const colorRgba = readU32(); const fontFamily = readOptStr(); ops.push({{ op: "SetTextStyle", id, fontSize, weight, colorRgba, fontFamily }}); break; }}
      case 9: ops.push({{ op: "SetBackground", id: readU64(), colorRgba: readU32(), cornerRadius: readF32(), borderWidth: readF32(), borderRgba: readU32() }}); break;
      case 10: ops.push({{ op: "SetVisibility", id: readU64(), hidden: bytes[pos++] === 1, opacity: readF32(), transition: readTransition() }}); break;
      case 11: ops.push({{ op: "BindEvent", id: readU64(), event: bytes[pos++], handlerId: readU64() }}); break;
      case 12: {{ const id = readU64(); const contentMode = bytes[pos++]; const srcKind = bytes[pos++]; const src = srcKind === 0 ? readBytes() : readStr(); ops.push({{ op: "SetImage", id, contentMode, srcKind, src }}); break; }}
      case 13: ops.push({{ op: "SetAccessibility", id: readU64(), role: bytes[pos++], label: readOptStr(), hint: readOptStr(), disabled: bytes[pos++] === 1 }}); break;
      case 14: ops.push({{ op: "BindListTemplate", id: readU64(), templateId: readU32(), itemCount: readU32() }}); break;
      case 15: ops.push({{ op: "UpdateListItem", id: readU64(), templateId: readU32(), slotIndex: readU32(), itemIndex: readU32() }}); break;
      case 16: ops.push({{ op: "PushRoute", routeId: readStr(), title: readOptStr(), animated: bytes[pos++] === 1 }}); break;
      case 17: ops.push({{ op: "PopRoute", animated: bytes[pos++] === 1 }}); break;
      case 18: {{ const sheetId = readStr(); const n = readU32(); const detents = []; for (let j = 0; j < n; j++) detents.push(readF32()); ops.push({{ op: "PresentSheet", sheetId, detents, animated: bytes[pos++] === 1 }}); break; }}
      case 19: ops.push({{ op: "DismissSheet", animated: bytes[pos++] === 1 }}); break;
      // Ops without a browser equivalent are read only to reach the next one.
      case 20: readStr(); pos++; readBytes(); break; // RegisterFont
      case 21: readU64(); readU32(); break; // SetImagePlaceholder
      case 22: if (bytes[pos++] === 1) readU64(); break; // SetFocus
      case 23: readU64(); pos++; break; // SetReturnKeyType
      case 24: readU64(); pos++; break; // SetRefreshing
      case 25: readU64(); pos++; break; // PresentOverlay
      case 26: readU64(); break; // DismissOverlay
      case 27: readU64(); pos += 24; break; // SetTransform
      case 28: readU64(); if (bytes[pos++] === 0) readF32(); break; // SetProgress
      case 29: pos++; break; // PerformHaptic
      case 30: ops.push({{ op: "SetScrollAxis", id: readU64(), axis: bytes[pos++] }}); break;
      case 31: {{ const id = readU64(); const url = readStr(); for (let list = 0; list < 2; list++) {{ for (let n = readU32(); n > 0; n--) readStr(); }} ops.push({{ op: "LoadWebView", id, url }}); break; }}
      case 32: readU64(); readStr(); break; // BindPlatformView
      default: throw new Error(`Unknown Scion mutation op ${{tag}}`);
    }}
  }}
  return ops;
}}

async function bootScionWeb() {{
  const root = document.getElementById("scion-root");
  const status = document.getElementById("scion-status");
  let activePreset = "375x812";
  let darkMode = false;
  const views = new Map();
  const parents = new Map();
  const frames = new Map();
  const handlers = new Map();
  const imageUrls = new Map();
  let wasmExports = null;

  const measure = document.createElement("span");
  measure.style.cssText = "position:absolute;visibility:hidden;white-space:pre-wrap;overflow-wrap:anywhere;width:max-content";
  document.body.appendChild(measure);
  const measureTextHost = (ptr, len, fontSize, weight, maxWidth) => {{
    measure.textContent = decoder.decode(new Uint8Array(wasmExports.memory.buffer, ptr, len));
    measure.style.fontSize = `${{fontSize}}px`;
    measure.style.fontWeight = String(weight);
    measure.style.maxWidth = maxWidth < 0 ? "none" : `${{maxWidth}}px`;
    const {{ width:w, height:h }} = measure.getBoundingClientRect();
    const f32 = new Float32Array([w, h]);
    const u32 = new Uint32Array(f32.buffer);
    return (BigInt(u32[0]) << 32n) | BigInt(u32[1]);
  }};

  const imports = {{
    scion_host: {{
      host_measure_text: measureTextHost,
      host_emit_effect: () => 0,
      host_log: (level, ptr, len) => {{
        const msg = decoder.decode(new Uint8Array(wasmExports.memory.buffer, ptr, len));
        console.log(`[scion-wasm:${{level}}]`, msg);
      }},
    }},
  }};

  const resp = await fetch("./{wasm_filename}");
  const wasmBytes = await resp.arrayBuffer();
  const {{ instance }} = await WebAssembly.instantiate(wasmBytes, imports);
  wasmExports = instance.exports;
  if (wasmExports.scion_abi_version() !== {abi_version}) throw new Error("Unsupported Scion ABI version");

  const callBytes = (fn, inputBytes) => {{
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
  }};

  const applyOps = (ops) => {{
    for (const op of ops) {{
      if (op.op === "CreateView") {{
        const tag = op.kind === 2 ? "span" : op.kind === 3 ? "button" : op.kind === 4 ? "input" : op.kind === 8 ? "img" : op.kind === 11 ? "iframe" : op.kind === 12 ? "textarea" : "div";
        const el = document.createElement(tag);
        el.dataset.nodeId = op.id;
        el.style.position = "absolute";
        if (op.kind === 5 || op.kind === 6) el.style.overflowY = "auto";
        // Embedded pages cannot navigate this one, and never share its origin.
        if (op.kind === 11) {{ el.setAttribute("sandbox", "allow-scripts allow-forms"); el.style.border = "none"; }}
        if (op.kind === 3) {{ el.style.border = "none"; el.style.cursor = "pointer"; }}
        if (op.kind === 4) {{ el.style.padding = "0 10px"; }}
        views.set(op.id, el);
        if (op.kind === 0 && !el.parentNode) root.appendChild(el);
      }} else if (op.op === "DestroyView") {{
        views.get(op.id)?.remove();
        views.delete(op.id);
        frames.delete(op.id);
        parents.delete(op.id);
        for (let event=0; event<=4; event++) handlers.delete(`${{op.id}}:${{event}}`);
        if (imageUrls.has(op.id)) URL.revokeObjectURL(imageUrls.get(op.id));
        imageUrls.delete(op.id);
      }} else if (op.op === "AttachChild") {{
        const p = views.get(op.parent), c = views.get(op.child);
        if (p && c) {{ parents.set(op.child, op.parent); c.remove(); p.insertBefore(c, p.children[op.index] ?? null); }}
      }} else if (op.op === "DetachChild") {{
        views.get(op.child)?.remove();
        parents.delete(op.child);
      }} else if (op.op === "SetFrame") {{
        const el = views.get(op.id);
        frames.set(op.id, {{ x: op.x, y: op.y, width: op.width, height: op.height }});
        if (el) {{
          const parentFrame = frames.get(parents.get(op.id)) ?? {{ x: 0, y: 0 }};
          if (op.transition) el.style.transition = `all ${{op.transition.durationMs}}ms ease`;
          el.style.left = `${{op.x - parentFrame.x}}px`;
          el.style.top = `${{op.y - parentFrame.y}}px`;
          el.style.width = `${{op.width}}px`;
          el.style.height = `${{op.height}}px`;
        }}
      }} else if (op.op === "SetText") {{
        const el = views.get(op.id);
        if (el) {{
          if (el.tagName === "INPUT" || el.tagName === "TEXTAREA") el.value = op.text;
          else el.textContent = op.text;
        }}
      }} else if (op.op === "SetTextStyle") {{
        const el = views.get(op.id);
        if (el) {{
          el.style.fontSize = `${{op.fontSize}}px`;
          el.style.fontWeight = String(op.weight);
          el.style.color = rgbaToCss(op.colorRgba);
        }}
      }} else if (op.op === "SetBackground") {{
        const el = views.get(op.id);
        if (el) {{
          el.style.background = rgbaToCss(op.colorRgba);
          el.style.borderRadius = `${{op.cornerRadius}}px`;
          if (op.borderWidth > 0) el.style.border = `${{op.borderWidth}}px solid ${{rgbaToCss(op.borderRgba)}}`;
        }}
      }} else if (op.op === "SetVisibility") {{
        const el = views.get(op.id);
        if (el) {{
          el.style.display = op.hidden ? "none" : "";
          el.style.opacity = String(op.opacity);
        }}
      }} else if (op.op === "SetAccessibility") {{
        const el = views.get(op.id);
        if (el && op.label) el.setAttribute("aria-label", op.label);
        if (el && op.hint) el.setAttribute("aria-description", op.hint);
        if (el) el.setAttribute("aria-disabled", String(op.disabled));
      }} else if (op.op === "SetScrollAxis") {{
        const el = views.get(op.id);
        if (el) {{
          el.style.overflowX = "auto";
          if (op.axis === 1) el.style.overflowY = "hidden";
        }}
      }} else if (op.op === "LoadWebView") {{
        const el = views.get(op.id);
        if (el) el.src = op.url;
      }} else if (op.op === "SetImage") {{
        const el = views.get(op.id);
        if (el && el.tagName === "IMG") {{
          el.style.objectFit = op.contentMode === 1 ? "contain" : op.contentMode === 2 ? "fill" : "cover";
          if (imageUrls.has(op.id)) URL.revokeObjectURL(imageUrls.get(op.id));
          imageUrls.delete(op.id);
          if (op.srcKind === 0) {{
            const url = URL.createObjectURL(new Blob([op.src]));
            imageUrls.set(op.id, url);
            el.src = url;
          }} else el.src = op.src;
        }}
      }} else if (op.op === "BindEvent") {{
        const el = views.get(op.id);
        handlers.set(`${{op.id}}:${{op.event}}`, op.handlerId);
        if (el && op.event === 0) {{
          el.onclick = () => applyOps(callBytes(wasmExports.scion_dispatch_event, encodeGuestEvent(op.handlerId, 1)));
        }} else if (el && op.event === 1) {{
          el.oninput = (e) => applyOps(callBytes(wasmExports.scion_dispatch_event, encodeGuestEvent(op.handlerId, 2, e.target.value)));
        }}
      }}
    }}
  }};

  const currentViewport = () => ({{ ...PRESETS[activePreset], darkMode, fontScale: 1.0, keyboardHeight: 0 }});
  const syncShellSize = () => {{
    const vp = currentViewport();
    root.style.width = `${{vp.width}}px`;
    root.style.height = `${{vp.height}}px`;
  }};

  syncShellSize();
  applyOps(callBytes(wasmExports.scion_init, encodeViewport(currentViewport())));
  status.textContent = `Mounted ${{views.size}} native DOM nodes (ABI v${{wasmExports.scion_abi_version()}})`;

  document.querySelectorAll("button[data-preset]").forEach((btn) => {{
    btn.addEventListener("click", () => {{
      activePreset = btn.dataset.preset;
      document.querySelectorAll("button[data-preset]").forEach((b) => b.classList.toggle("active", b === btn));
      syncShellSize();
      applyOps(callBytes(wasmExports.scion_on_viewport, encodeViewport(currentViewport())));
    }});
  }});

  document.getElementById("theme-toggle")?.addEventListener("click", (e) => {{
    darkMode = !darkMode;
    e.target.textContent = `Theme: ${{darkMode ? "Dark" : "Light"}}`;
    applyOps(callBytes(wasmExports.scion_on_viewport, encodeViewport(currentViewport())));
  }});

{agent_bridge}}}

bootScionWeb().catch((err) => {{
  const status = document.getElementById("scion-status");
  if (status) status.textContent = `Boot failed: ${{err}}`;
  console.error(err);
}});
"#
    )
}
