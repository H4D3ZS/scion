//! Self-contained, zero-Node/zero-npm HTML preview shell (`375x812`, `393x852`, `834x1194`,
//! light/dark toggle) and thin vanilla-JS `SCOP` binary `MutationOp` DOM mounter + `window.scionAgent`
//! bridge emitted by `scion web build` / `scion web dev`.

use scion_core::WidgetKind;
use scion_core::component::Extent;
use scion_layout::{MockTextMeasurer, TextMeasurer};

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
    ::placeholder {{ color: var(--scion-placeholder, darkgray); opacity: 1; }}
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
    .scion-slider, .scion-switch, .scion-spinner {{
      --active: var(--scion-active, #007aff);
      --rest: var(--scion-track, rgba(120, 120, 128, 0.28));
      --knob: var(--scion-thumb, #ffffff);
      --lift: 0 0 1px rgba(0, 0, 0, 0.3), 0 2px 6px rgba(0, 0, 0, 0.2);
      margin: 0;
    }}
    .scion-slider, .scion-switch {{ -webkit-appearance: none; appearance: none; background: none; cursor: pointer; }}
    .scion-slider:disabled, .scion-switch:disabled {{ filter: opacity(0.4); cursor: default; }}
    .scion-slider:focus-visible, .scion-switch:focus-visible {{ outline: 2px solid var(--active); outline-offset: 2px; }}
    .scion-slider::-webkit-slider-runnable-track {{
      height: 4px;
      border-radius: 2px;
      background: linear-gradient(90deg, var(--active) calc(12px + var(--scion-at, 0) * (100% - 24px)), var(--rest) 0);
    }}
    .scion-slider::-moz-range-track {{ height: 4px; border-radius: 2px; background: var(--rest); }}
    .scion-slider::-moz-range-progress {{ height: 4px; border-radius: 2px; background: var(--active); }}
    .scion-slider::-webkit-slider-thumb {{
      -webkit-appearance: none;
      width: 24px;
      height: 24px;
      margin-top: -10px;
      border-radius: 50%;
      background: var(--knob);
      box-shadow: var(--lift);
    }}
    .scion-slider::-moz-range-thumb {{
      width: 24px;
      height: 24px;
      border: none;
      border-radius: 50%;
      background: var(--knob);
      box-shadow: var(--lift);
    }}
    .scion-switch {{ border-radius: 16px; background: var(--rest); transition: background-color 200ms ease; }}
    .scion-switch:checked {{ background: var(--active); }}
    .scion-switch::before {{
      content: "";
      position: absolute;
      top: 2px;
      left: 2px;
      width: 28px;
      height: 28px;
      border-radius: 50%;
      background: var(--knob);
      box-shadow: var(--lift);
      transition: transform 200ms ease;
    }}
    .scion-switch:checked::before {{ transform: translateX(20px); }}
    @media (prefers-reduced-motion: reduce) {{
      /* The engine has its own answer. This is for what the page animates by itself. */
      .device-bezel, #scion-root *, #scion-root *::before {{ transition-duration: 0.01ms !important; }}
    }}
    .scion-switch::after {{ content: ""; position: absolute; inset: -6px 0; }}
    .scion-spinner::before {{
      content: "";
      position: absolute;
      inset: 0;
      border-radius: 50%;
      background: conic-gradient(transparent, var(--scion-active, #8e8e93));
      -webkit-mask: radial-gradient(farthest-side, transparent 76%, #000 79%);
      mask: radial-gradient(farthest-side, transparent 76%, #000 79%);
      animation: scion-spin 900ms linear infinite;
    }}
    @keyframes scion-spin {{ to {{ transform: rotate(1turn); }} }}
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
      <button data-preset="fit" title="The browser window: its size, pixel ratio and on-screen keyboard">Fit</button>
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
  const REDACTED = "[REDACTED]"; // `scion_core::REDACTION_PLACEHOLDER`
  window.scionAgent = {
    inspect_tree: () => Array.from(views.entries()).map(([id, el]) => ({
      node_id: id,
      tag_name: el.tagName.toLowerCase(),
      // What was typed into a password field is nobody's but the user's, also while they have it shown.
      text: el.scionSecret && el.value ? REDACTED : el.type === "checkbox" ? (el.checked ? "on" : "off") : el.tagName === "INPUT" ? el.value : el.textContent,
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
      const el = views.get(String(nodeId));
      if (el?.type === "checkbox" && !el.disabled) {
        el.click();
        return { ok: true, tree: window.scionAgent.inspect_tree() };
      }
      const h = handlers.get(`${nodeId}:0`);
      if (!h) return { ok: false };
      applyOps(callBytes(wasmExports.scion_dispatch_event, encodeGuestEvent(h, 1)));
      return { ok: true, tree: window.scionAgent.inspect_tree() };
    },
    type_text: (nodeId, text) => {
      const el = views.get(String(nodeId));
      if (el?.type === "range" && !el.disabled) {
        el.value = text;
        el.oninput();
        return { ok: true, tree: window.scionAgent.inspect_tree() };
      }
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
    // Motion diagnostics: what the frame loop is holding, and a single manual step. Lets an agent
    // verify engine-driven motion deterministically instead of racing requestAnimationFrame.
    motion_state: () => ({
      enabled: hasMotion,
      scheduled: motionScheduled,
      pending_pans: pendingPans.length,
      pending_scrolls: pendingScrolls.length,
      hidden: document.hidden,
    }),
    motion_step: (tsMs) => {
      sendMotionInput();
      const bytes = readPackedBytes(wasmExports.scion_motion_frame(BigInt(Math.round(tsMs * 1000))));
      if (!bytes) return { ok: true, idle: true, frames: 0 };
      applyMotionBuffer(bytes);
      const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
      return { ok: true, idle: false, frames: dv.getUint32(8, true), ghosts: dv.getUint32(12, true) };
    },
    motion_reduce: (reduced) => {
      syncReduceMotion(!!reduced);
      return { ok: true, reduced: !!reduced };
    },
    motion_scroll: (nodeId, x, y) => {
      const v = BigInt(nodeId);
      pendingScrolls.push({
        hi: Number(BigInt.asIntN(32, v >> 32n)),
        lo: Number(BigInt.asIntN(32, v & 0xffffffffn)),
        x, y,
      });
      return { ok: true };
    },
  };
"#;

/// Drives `examples/motion-acceptance` in a browser: reads the computed style of the elements the
/// guest asks about once per displayed frame, and queues the gestures it answers with where the
/// pointer handlers queue theirs. Emitted with the agent bridge, and inert unless the guest was
/// built with `motion-acceptance`, since only then does it export `scion_probe_tick`.
const ACCEPTANCE_BRIDGE_JS: &str = r#"
  if (typeof wasmExports.scion_probe_tick === "function") {
    const probe = { loopFrames: 0, motionFrames: 0, batchBytes: 0, grown: 0, steps: [], intervals: [], last: null, scripted: false, buffer: null };
    const log = document.createElement("pre");
    log.id = "scion-acceptance";
    log.style.cssText = "max-width:960px;max-height:240px;overflow:auto;font-size:11px;white-space:pre-wrap";
    document.body.appendChild(log);
    window.scionAcceptance = [];

    // The frame loop calls through `wasmExports`, so wrapping the export times and counts it.
    const step = wasmExports.scion_motion_frame;
    wasmExports = {
      ...wasmExports,
      scion_motion_frame: (micros) => {
        const start = performance.now();
        probe.loopFrames++;
        const packed = step(micros);
        const len = Number(packed & 0xffffffffn);
        if (len > 0) {
          probe.motionFrames++;
          probe.batchBytes += len;
          // Runs when the frame callback returns, which is right after it wrote the styles.
          queueMicrotask(() => probe.steps.push((performance.now() - start) * 1000));
        }
        return packed;
      },
    };
    const readJson = (packed) => {
      const bytes = readPackedBytes(packed);
      return bytes ? JSON.parse(decoder.decode(bytes)) : null;
    };
    const sendJson = (fn, value) => {
      const bytes = encoder.encode(JSON.stringify(value));
      const ptr = wasmExports.scion_alloc(bytes.length);
      new Uint8Array(wasmExports.memory.buffer, ptr, bytes.length).set(bytes);
      const out = fn(ptr, bytes.length);
      wasmExports.scion_free(ptr, bytes.length);
      return out;
    };
    const readView = (el) => {
      const style = getComputedStyle(el);
      const m = new DOMMatrix(style.transform);
      const box = el.getBoundingClientRect();
      const parent = el.parentElement;
      const at = parent.getBoundingClientRect();
      return [
        parseFloat(style.left), parseFloat(style.top), parseFloat(style.width), parseFloat(style.height),
        m.a, m.b, m.c, m.d, m.e, m.f, parseFloat(style.opacity),
        box.x - at.x + parent.scrollLeft, box.y - at.y + parent.scrollTop, box.width, box.height,
      ];
    };
    const rectOf = (box) => [box.x, box.y, box.width, box.height];
    // What the browser says about one element; see `ViewDetail`.
    const readDetail = (el) => {
      const box = el.getBoundingClientRect();
      let seen = el.checkVisibility({ opacityProperty: true, visibilityProperty: true }) ? box : null;
      for (let up = el.parentElement; seen && up && up !== document.body; up = up.parentElement) {
        if (getComputedStyle(up).overflowX === "visible") continue;
        const clip = up.getBoundingClientRect();
        const x = Math.max(seen.x, clip.x), y = Math.max(seen.y, clip.y);
        const width = Math.min(seen.right, clip.right) - x, height = Math.min(seen.bottom, clip.bottom) - y;
        seen = width > 0 && height > 0 ? new DOMRect(x, y, width, height) : null;
      }
      const detail = { window: rectOf(box), seen: seen && rectOf(seen) };
      const style = getComputedStyle(el);
      if (style.overflowY === "auto" || style.overflowX === "auto") {
        detail.scroll = [el.scrollLeft, el.scrollTop, el.scrollWidth, el.scrollHeight];
      }
      if ((el.tagName === "SPAN" || el.tagName === "BUTTON") && el.firstChild) {
        const range = document.createRange();
        range.selectNodeContents(el);
        const used = range.getBoundingClientRect();
        detail.text = [
          parseFloat(style.fontSize),
          used.width + parseFloat(style.paddingLeft) + parseFloat(style.paddingRight),
          used.height + parseFloat(style.paddingTop) + parseFloat(style.paddingBottom),
        ];
      }
      return detail;
    };
    const carryOut = {
      pan: (c) => { pendingPans.push(c.sample); requestMotionFrame(); },
      scroll: (c) => { pendingScrolls.push(c.sample); requestMotionFrame(); },
      reduce: (c) => syncReduceMotion(c.on ?? reduceMotionQuery.matches),
      viewport: (c) => {
        const vp = c.size ? { ...currentViewport(), width: c.size[0], height: c.size[1] } : currentViewport();
        root.style.width = `${vp.width}px`;
        root.style.height = `${vp.height}px`;
        applyOps(callBytes(wasmExports.scion_on_viewport, encodeViewport(vp)));
      },
      flush: () => {
        const bytes = readPackedBytes(wasmExports.scion_probe_flush());
        if (bytes) applyOps(decodeMutationOps(bytes));
      },
      line: (c) => {
        console.log(c.text);
        window.scionAcceptance.push(c.text);
        log.textContent += `${c.text}\n`;
      },
    };

    // Commands run after the frame, and the next callback is asked for only then. The frame loop
    // has asked first by that time, so the probe always reads what this frame will paint.
    let commands = [];
    const after = new MessageChannel();
    after.port1.onmessage = () => {
      for (const command of commands) carryOut[command.do](command);
      // A browser shows a hidden page no frames; keep to that when a script does the hiding.
      if (document.hidden) document.addEventListener("visibilitychange", () => requestAnimationFrame(tick), { once: true });
      else requestAnimationFrame(tick);
    };
    const tick = (ts) => {
      if (probe.last === null) {
        sendJson(wasmExports.scion_probe_environment, { device: navigator.userAgent, startup_ms: ts, reduce_motion: reduceMotionQuery.matches });
      } else {
        probe.intervals.push(ts - probe.last);
        if (probe.intervals.length > 120) probe.intervals.shift();
      }
      probe.last = ts;
      if (probe.buffer !== wasmExports.memory.buffer) {
        if (probe.buffer) probe.grown++;
        probe.buffer = wasmExports.memory.buffer;
      }
      const nodes = readJson(wasmExports.scion_probe_nodes());
      const live = new Set(nodes.live);
      const read = {};
      for (const id of nodes.watch) if (views.has(id)) read[id] = readView(views.get(id));
      const leaving = new Map([...views].filter(([id, el]) => !live.has(id) && el.parentElement));
      const ghosts = [...leaving.values()]
        .filter((el) => !leaving.has(el.parentElement.closest("[data-node-id]")?.dataset.nodeId))
        .map(readView);
      let details = null;
      if (wasmExports.scion_probe_wants_details()) {
        details = { scale: devicePixelRatio, views: {} };
        for (const id of nodes.watch) if (views.has(id)) details.views[id] = readDetail(views.get(id));
      }
      const sorted = [...probe.intervals].sort((a, b) => a - b);
      commands = readJson(sendJson(wasmExports.scion_probe_tick, {
        now_s: ts / 1000,
        budget_ms: sorted[sorted.length >> 1] ?? 1000 / 60,
        views: read,
        ghosts,
        mounted: views.size - leaving.size,
        loop_running: motionScheduled,
        loop_frames: probe.loopFrames,
        motion_frames: probe.motionFrames,
        batch_bytes: probe.batchBytes,
        grown: probe.grown,
        steps_us: probe.steps.splice(0),
        memory_bytes: wasmExports.memory.buffer.byteLength,
        scripted_lifecycle: probe.scripted,
        details,
      })) ?? [];
      after.port2.postMessage(0);
    };
    document.addEventListener("visibilitychange", (e) => { probe.scripted = !e.isTrusted; }, { capture: true });
    if (readJson(wasmExports.scion_probe_nodes())) requestAnimationFrame(tick);
  }
"#;

/// Says once per kind, in the console of a debug bundle, what the browser shell leaves undone.
const WARN_UNSUPPORTED_JS: &str = r#"const warnedKinds = new Set();
  const warnUnsupported = (op) => {
    const kind = op.op === "CreateView" ? `WidgetKind ${({ 7: "MetalSurface", 10: "Shimmer", 13: "PlatformView" })[op.kind]}`
      : op.op === "BindEvent" ? `EventKind ${["Tap", "TextChanged", "FocusChanged", "Scroll", "Submit", "LongPress", "Swipe", "Refresh", "Pan", "Navigation"][op.event]}`
      : op.op;
    if (warnedKinds.has(kind)) return;
    warnedKinds.add(kind);
    console.warn(`[scion] ${kind} does nothing in the browser shell`);
  };"#;

/// Font families, text traits and rich spans, shared by measuring and mounting; then the styles
/// of a box, symbols, and controls with what a screen reader says. Last, where an app's files are kept.
const STYLE_JS: &str = concat!(
    include_str!("text.js"),
    "\n",
    include_str!("surface.js"),
    "\n",
    include_str!("symbols.js"),
    "\n",
    include_str!("controls.js"),
    "\n",
    include_str!("storage.js")
);

/// What a text field is for, out of its text traits: `secure`, `kb=`, `fill=`, `caps=` and `fix=`, in the
/// names HTML has for them. The items, their values and what follows from what are those of
/// `scion_core::TextEntry`, and the names those of the web's column in `scion_core::component::EntryNames`.
const ENTRY_JS: &str = r#"const KEYBOARDS = { text: "text", email: "email", number: "numeric", decimal: "decimal", phone: "tel", url: "url" };
const CONTENTS = {
  "name": "name", "given-name": "given-name", "family-name": "family-name", "email": "email", "phone": "tel",
  "url": "url", "username": "username", "password": "current-password", "new-password": "new-password",
  "one-time-code": "one-time-code", "street-address": "street-address", "postal-code": "postal-code",
  "card-number": "cc-number", "card-security-code": "cc-csc",
};
const CAPITALS = { never: "none", words: "words", sentences: "sentences", all: "characters" };
// What a content asks for where the field does not say.
const CONTENT_KEYBOARDS = { "email": "email", "phone": "phone", "url": "url", "one-time-code": "number", "card-number": "number", "card-security-code": "number" };
const CONTENT_CAPITALS = { "name": "words", "given-name": "words", "family-name": "words", "street-address": "words", "postal-code": "all" };

function describeEntry(el, family) {
  const items = family?.startsWith("scion:") ? family.slice(6).split(",").map((item) => item.trim()) : [];
  const value = (key, known) => {
    const said = items.find((item) => item.startsWith(`${key}=`))?.slice(key.length + 1);
    return Object.hasOwn(known, said) ? said : null;
  };
  const masked = items.includes("secure");
  // Kept from the first time it was masked: a password that is shown is a password all the same, and a
  // browser would put it among its suggestions.
  el.scionSecret ||= masked;
  if (el.tagName === "INPUT") el.type = masked ? "password" : "text";

  const content = value("fill", CONTENTS);
  const keyboard = value("kb", KEYBOARDS) ?? CONTENT_KEYBOARDS[content] ?? "text";
  const prose = !content && keyboard === "text";
  const capitals = value("caps", CAPITALS) ?? CONTENT_CAPITALS[content] ?? (prose ? "sentences" : "never");
  const corrects = !el.scionSecret && (value("fix", { on: 1, off: 1 }) ?? (prose ? "on" : "off")) === "on";
  // Not the `type` of the same name: a browser empties a number it cannot read, and trims an address.
  el.setAttribute("inputmode", KEYBOARDS[keyboard]);
  el.setAttribute("autocapitalize", CAPITALS[el.scionSecret ? "never" : capitals]);
  el.setAttribute("autocorrect", corrects ? "on" : "off");
  el.setAttribute("spellcheck", String(corrects));
  if (content || el.scionSecret) el.setAttribute("autocomplete", content ? CONTENTS[content] : "off");
  else el.removeAttribute("autocomplete");
}
"#;

/// The sizes the stylesheet draws controls at, by wire code: `{14:[160,48],…}`.
fn control_sizes_js() -> String {
    let mut measurer = MockTextMeasurer::new();
    let sizes: Vec<String> = controls()
        .map(|kind| {
            let (width, height) = measurer.control_size(kind);
            format!("{}:[{width},{height}]", kind.code())
        })
        .collect();
    format!("{{{}}}", sizes.join(","))
}

/// The kinds that the stylesheet draws: those with a size of their own.
fn controls() -> impl Iterator<Item = WidgetKind> {
    let drawn = |kind: &WidgetKind| matches!(kind.component().extent, Extent::Fixed(..) | Extent::Wide(..));
    WidgetKind::ALL.iter().copied().filter(drawn)
}

/// The element of every kind, by its number: `["div","div","span",…]`.
fn elements_js() -> String {
    let elements: Vec<String> = WidgetKind::ALL.iter().map(|kind| format!("{:?}", kind.component().web.class)).collect();
    format!("[{}]", elements.join(","))
}

/// The class that the stylesheet draws each control by: `{14:"scion-slider",…}`.
fn control_classes_js() -> String {
    let classes: Vec<String> =
        controls().map(|kind| format!("{}:\"scion-{}\"", kind.code(), kind.component().name.to_lowercase())).collect();
    format!("{{{}}}", classes.join(","))
}

/// Generates the thin, zero-npm ES module loader (`scion-loader.js`) that instantiates the
/// `wasm32-unknown-unknown` Scion guest module with sandboxed `scion_host` imports and decodes the
/// `SCOP` binary `MutationOp` stream into authentic HTML DOM nodes.
///
/// When `include_dev_bridge` is `true`, the dev-only `window.scionAgent` inspection/synthetic-input
/// bridge ([`AGENT_BRIDGE_JS`]) is appended, and ops the shell cannot honour are reported once per
/// kind. Release bundles pass `false` so zero agent hooks ship.
pub fn generate_web_loader_js(wasm_filename: &str, include_dev_bridge: bool) -> String {
    let agent_bridge = if include_dev_bridge {
        [AGENT_BRIDGE_JS, ACCEPTANCE_BRIDGE_JS].concat()
    } else {
        String::new()
    };
    let warn_unsupported = if include_dev_bridge {
        WARN_UNSUPPORTED_JS
    } else {
        "const warnUnsupported = () => {};"
    };
    let abi_version = scion_wasm_abi::ABI_VERSION;
    let measure_styled = scion_wasm_abi::MEASURE_STYLED;
    let measure_control = scion_wasm_abi::MEASURE_CONTROL;
    let control_sizes = control_sizes_js();
    let elements = elements_js();
    let control_classes = control_classes_js();
    // The browser has no velocity tracker of its own, so the loader measures a release over the
    // same horizon `ScionVelocity` and `UIPanGestureRecognizer` are read over.
    let velocity_horizon_ms = (scion_layout::motion::VELOCITY_HORIZON_S * 1000.0).round() as u32;
    format!(
        r#"// Project Scion Website View thin zero-npm DOM mounter & AI agent bridge
// Loads `{wasm_filename}`, binds sandboxed `scion_host` imports, mounts `SCOP` MutationOps.

const PRESETS = {{
  "375x812": {{ width: 375, height: 812, scale: 3, top: 47, bottom: 34, left: 0, right: 0 }},
  "393x852": {{ width: 393, height: 852, scale: 3, top: 59, bottom: 34, left: 0, right: 0 }},
  "834x1194": {{ width: 834, height: 1194, scale: 2, top: 24, bottom: 20, left: 0, right: 0 }},
}};

const decoder = new TextDecoder();

{STYLE_JS}
{ENTRY_JS}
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

// `kind` is the payload's tag: 0 nothing more to say, 1 a tap, 2 a text, 3 the focus, 4 a scroll
// offset (two numbers), 8 a number.
function encodeGuestEvent(handlerId, kind, value = "") {{
  const textBytes = kind === 2 ? encoder.encode(value) : new Uint8Array(0);
  const total = 4 + 1 + 8 + 1 + ({{ 2: 4, 3: 1, 4: 8, 8: 4 }}[kind] ?? 0) + textBytes.length;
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
  if (kind === 3) dv.setUint8(14, value ? 1 : 0);
  if (kind === 4) value.forEach((offset, i) => dv.setFloat32(14 + 4 * i, offset, true));
  if (kind === 8) dv.setFloat32(14, value, true);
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
  const readStrList = () => {{ const list = []; for (let n = readU32(); n > 0; n--) list.push(readStr()); return list; }};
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
      case 13: ops.push({{ op: "SetAccessibility", id: readU64(), role: bytes[pos++], label: readOptStr(), hint: readOptStr(), disabled: bytes[pos++] === 1, testId: readOptStr() }}); break;
      case 14: ops.push({{ op: "BindListTemplate", id: readU64(), templateId: readU32(), itemCount: readU32() }}); break;
      case 15: ops.push({{ op: "UpdateListItem", id: readU64(), templateId: readU32(), slotIndex: readU32(), itemIndex: readU32() }}); break;
      case 16: ops.push({{ op: "PushRoute", routeId: readStr(), title: readOptStr(), animated: bytes[pos++] === 1 }}); break;
      case 17: ops.push({{ op: "PopRoute", animated: bytes[pos++] === 1 }}); break;
      case 18: {{ const sheetId = readStr(); const n = readU32(); const detents = []; for (let j = 0; j < n; j++) detents.push(readF32()); ops.push({{ op: "PresentSheet", sheetId, detents, animated: bytes[pos++] === 1 }}); break; }}
      case 19: ops.push({{ op: "DismissSheet", animated: bytes[pos++] === 1 }}); break;
      case 20: ops.push({{ op: "RegisterFont", family: readStr(), weight: bytes[pos++], bytes: readBytes() }}); break;
      case 21: ops.push({{ op: "SetImagePlaceholder", id: readU64(), colorRgba: readU32() }}); break;
      case 22: ops.push({{ op: "SetFocus", id: bytes[pos++] === 1 ? readU64() : null }}); break;
      case 23: ops.push({{ op: "SetReturnKeyType", id: readU64(), kind: bytes[pos++] }}); break;
      case 24: ops.push({{ op: "SetRefreshing", id: readU64(), refreshing: bytes[pos++] === 1 }}); break;
      case 25: ops.push({{ op: "PresentOverlay", id: readU64(), dismissOnBackdrop: bytes[pos++] === 1 }}); break;
      case 26: ops.push({{ op: "DismissOverlay", id: readU64() }}); break;
      case 27: ops.push({{ op: "SetTransform", id: readU64(), translateX: readF32(), translateY: readF32(), scaleX: readF32(), scaleY: readF32(), rotationRad: readF32(), opacity: readF32() }}); break;
      case 28: ops.push({{ op: "SetProgress", id: readU64(), fraction: bytes[pos++] === 0 ? readF32() : null }}); break;
      case 29: ops.push({{ op: "PerformHaptic", style: bytes[pos++] }}); break;
      case 30: ops.push({{ op: "SetScrollAxis", id: readU64(), axis: bytes[pos++] }}); break;
      case 31: ops.push({{ op: "LoadWebView", id: readU64(), url: readStr(), allowedHosts: readStrList(), callbacks: readStrList() }}); break;
      case 32: ops.push({{ op: "BindPlatformView", id: readU64(), slot: readStr(), params: readStr(), gestures: bytes[pos++] }}); break;
      case 33: ops.push({{ op: "UpdatePlatformView", id: readU64(), params: readStr() }}); break;
      case 34: ops.push({{ op: "RetainGhost", id: readU64(), ghost: readU64() }}); break;
      case 35: ops.push({{ op: "SetPlaceholder", id: readU64(), text: readStr() }}); break;
      case 36: ops.push({{ op: "SetTextInsets", id: readU64(), top: readF32(), bottom: readF32(), left: readF32(), right: readF32() }}); break;
      case 37: {{
        const o = {{ op: "SetSurface", id: readU64(), corners: bytes[pos++], shadow: null, gradient: null }};
        if (bytes[pos++] === 1) o.shadow = {{ colorRgba: readU32(), x: readF32(), y: readF32(), blur: readF32(), spread: readF32() }};
        const count = bytes[pos++];
        if (count > 0) {{
          const radial = bytes[pos++] === 1;
          const at = radial ? [readF32(), readF32(), readF32()] : [readF32()];
          o.gradient = {{ radial, at, stops: Array.from({{ length: count }}, () => [readU32(), readF32()]) }};
        }}
        ops.push(o);
        break;
      }}
      case 38: ops.push({{ op: "SetControl", id: readU64(), value: readF32(), min: readF32(), max: readF32(), step: readF32(), enabled: bytes[pos++] === 1, activeRgba: readU32(), trackRgba: readU32(), thumbRgba: readU32() }}); break;
      case 39: ops.push({{ op: "SetA11yState", id: readU64(), flags: bytes[pos++], value: readOptStr() }}); break;
      case 40: ops.push({{ op: "SetA11yTree", id: readU64(), tree: bytes[pos++] }}); break;
      case 41: ops.push({{ op: "AnnounceScreen", id: readU64() }}); break;
      default: throw new Error(`Unknown Scion mutation op ${{tag}}`);
    }}
  }}
  // A field read on one side only shifts every op after it, so a leftover byte is never harmless.
  if (pos !== bytes.length) throw new Error(`Scion mutation batch: read ${{pos}} of ${{bytes.length}} bytes`);
  return ops;
}}

// --- Motion: a thin platform integration layer over the Rust engine ----------------------
// Rust decides every value; this reads a fixed-stride buffer and writes the styles it names.
// There is no physics, no easing table and no animation state in this file on purpose.
const MOTION_MAGIC = 0x4d4e4353; // "SCNM" little-endian
const MOTION_HEADER_BYTES = 16;
const MOTION_FRAME_BYTES = 44;
const MOTION_GHOST_BYTES = 8;
const CH_TRANSLATE_X = 1 << 0;
const CH_TRANSLATE_Y = 1 << 1;
const CH_SCALE_X = 1 << 2;
const CH_SCALE_Y = 1 << 3;
const CH_ROTATE = 1 << 4;
const CH_OPACITY = 1 << 5;
const CH_CORNER_RADIUS = 1 << 6;
const CH_COLOR = 1 << 7;
// The five transform channels compose into one matrix, so they are written together.
const CH_TRANSFORM = CH_TRANSLATE_X | CH_TRANSLATE_Y | CH_SCALE_X | CH_SCALE_Y | CH_ROTATE;

const MOTION_INPUT_MAGIC = 0x494d4353; // "SCMI"
const MOTION_BIND_MAGIC = 0x424d4353;  // "SCMB"
const MOTION_BIND_HEADER_BYTES = 8;
const MOTION_BIND_BYTES = 12;

function encodeMotionInput(pans, scrolls) {{
  const total = 12 + pans.length * 28 + scrolls.length * 16;
  const buf = new ArrayBuffer(total);
  const dv = new DataView(buf);
  dv.setUint32(0, MOTION_INPUT_MAGIC, true);
  dv.setUint32(4, pans.length, true);
  dv.setUint32(8, scrolls.length, true);
  let at = 12;
  for (const p of pans) {{
    dv.setInt32(at, p.hi, true); dv.setInt32(at + 4, p.lo, true);
    dv.setUint32(at + 8, p.phase, true);
    dv.setFloat32(at + 12, p.tx, true); dv.setFloat32(at + 16, p.ty, true);
    dv.setFloat32(at + 20, p.vx, true); dv.setFloat32(at + 24, p.vy, true);
    at += 28;
  }}
  for (const sc of scrolls) {{
    dv.setInt32(at, sc.hi, true); dv.setInt32(at + 4, sc.lo, true);
    dv.setFloat32(at + 8, sc.x, true); dv.setFloat32(at + 12, sc.y, true);
    at += 16;
  }}
  return new Uint8Array(buf);
}}

async function bootScionWeb() {{
  const root = document.getElementById("scion-root");
  const status = document.getElementById("scion-status");
  let activePreset = "375x812";
  // The system's choice until the toggle is used; a change of the system's choice follows it.
  const darkQuery = window.matchMedia("(prefers-color-scheme: dark)");
  let darkMode = darkQuery.matches;
  let themeChosen = false;
  const views = new Map();
  const parents = new Map();
  const frames = new Map();
  const handlers = new Map();
  const imageUrls = new Map();
  let wasmExports = null;

  const measure = document.createElement("span");
  measure.style.cssText = "position:absolute;visibility:hidden;white-space:pre-wrap;overflow-wrap:anywhere;width:max-content";
  document.body.appendChild(measure);
  const packSize = (width, height) => {{
    const u32 = new Uint32Array(new Float32Array([width, height]).buffer);
    return (BigInt(u32[0]) << 32n) | BigInt(u32[1]);
  }};
  const CONTROL_SIZES = {control_sizes};
  const measureTextHost = (ptr, len, fontSize, weight, maxWidth) => {{
    if (weight & {measure_control}) return packSize(...(CONTROL_SIZES[weight & 0xffff] ?? [0, 0]));
    let text = decoder.decode(new Uint8Array(wasmExports.memory.buffer, ptr, len));
    let family = null;
    if (weight & {measure_styled}) {{
      const end = text.indexOf("\0");
      family = text.slice(0, end);
      text = text.slice(end + 1);
    }}
    fillText(measure, text || " "); // An empty text is still a line tall.
    styleText(measure, family);
    measure.style.fontSize = `${{fontSize}}px`;
    measure.style.fontWeight = String(weight & 0xffff);
    measure.style.maxWidth = maxWidth < 0 ? "none" : `${{maxWidth}}px`;
    const {{ width:w, height:h }} = measure.getBoundingClientRect();
    return packSize(text ? w : 0, h);
  }};

  // Reading `localStorage` is an error by itself where the browser keeps nothing for the page.
  let items = null;
  try {{ items = window.localStorage; }} catch {{}}
  const storage = hostStorage(items, "{wasm_filename}", window);

  const imports = {{
    scion_host: {{
      host_measure_text: measureTextHost,
      host_emit_effect: () => 0,
      host_log: (level, ptr, len) => {{
        const msg = decoder.decode(new Uint8Array(wasmExports.memory.buffer, ptr, len));
        console.log(`[scion-wasm:${{level}}]`, msg);
      }},
      // -4 is the ABI's "network disabled for this guest". The preview shell has no transport
      // wired, and answering honestly is what lets `scion::net` apps report a clean error instead
      // of the module failing to link at all.
      host_net: () => -4,
      host_storage: (op, namePtr, nameLen, ptr, len) => {{
        const memory = wasmExports.memory.buffer;
        return storage(op, decoder.decode(new Uint8Array(memory, namePtr, nameLen)), new Uint8Array(memory, ptr, len));
      }},
    }},
  }};

  const resp = await fetch("./{wasm_filename}");
  const wasmBytes = await resp.arrayBuffer();
  const wasmModule = await WebAssembly.compile(wasmBytes);
  // Name anything the shell cannot satisfy. A raw LinkError only says which import failed first,
  // and says nothing about what the host was supposed to provide.
  const missing = WebAssembly.Module.imports(wasmModule)
    .filter((i) => imports[i.module] === undefined || imports[i.module][i.name] === undefined)
    .map((i) => `${{i.module}}.${{i.name}}`);
  if (missing.length > 0) {{
    throw new Error(`This Scion build needs host imports the browser shell does not provide: ${{missing.join(", ")}}`);
  }}
  const instance = await WebAssembly.instantiate(wasmModule, imports);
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

  // Frees everything held for a view, live or exiting.
  const freeView = (id) => {{
    const el = views.get(id);
    const wasModal = el?.scionTree === 2;
    el?.remove();
    views.delete(id);
    frames.delete(id);
    parents.delete(id);
    for (let event = 0; event <= 10; event++) handlers.delete(`${{id}}:${{event}}`);
    if (imageUrls.has(id)) URL.revokeObjectURL(imageUrls.get(id));
    imageUrls.delete(id);
    if (wasModal) syncModals(views, root);
  }};

  // Hands an exiting element over to the id its exit runs under. The old id is free for the new
  // tree from here on, and nobody can press, focus or read what is only playing its way out.
  const retainGhost = (id, ghost) => {{
    const el = views.get(id);
    if (!el) return;
    const url = imageUrls.get(id);
    views.delete(id);
    imageUrls.delete(id);
    freeView(id);
    el.onclick = el.oninput = el.onfocus = el.onblur = el.onscroll = el.onkeydown = el.onpointerdown = null;
    el.dataset.nodeId = ghost;
    el.inert = true;
    el.setAttribute("aria-hidden", "true");
    el.style.pointerEvents = "none";
    views.set(ghost, el);
    if (url) imageUrls.set(ghost, url);
  }};

  {warn_unsupported}

  // Animates only what one op changes, and only for as long as that op says so: `part` is replaced
  // by the next op of its kind, and motion's own per-frame writes are never smoothed twice.
  const setTransition = (el, part, transition, properties) => {{
    const parts = el.scionTransitions ??= {{}};
    if (!transition && !parts[part]) return;
    parts[part] = transition ? properties.map((p) => `${{p}} ${{transition.durationMs}}ms ease`).join(", ") : "";
    el.style.transition = Object.values(parts).filter(Boolean).join(", ");
  }};

  // One report per displayed frame however often the browser fires, with where the container is by
  // then. A row recycled in answer to it is on screen in the same frame.
  const scrolled = new Map();
  const reportScroll = (el, handlerId) => {{
    if (scrolled.size === 0) requestAnimationFrame(() => {{
      const reports = [...scrolled];
      scrolled.clear();
      for (const [from, handler] of reports) {{
        if (!from.parentNode || from.inert) continue;
        applyOps(callBytes(wasmExports.scion_dispatch_event, encodeGuestEvent(handler, 4, [from.scrollLeft, from.scrollTop])));
      }}
    }});
    scrolled.set(el, handlerId);
  }};

  // Return submits a field. In a text of several lines it starts a new one, and Cmd or Ctrl with it
  // submits; while an input method is composing it only accepts what is being composed.
  const bindSubmit = (el, send) => {{
    el.onkeydown = (e) => {{
      if (e.key !== "Enter" || e.isComposing) return;
      if (el.tagName === "TEXTAREA" && !(e.metaKey || e.ctrlKey)) return;
      e.preventDefault();
      send(0);
    }};
  }};

  // Held in one place for as long as the phones wait. What follows is not a tap as well.
  const LONG_PRESS_MS = 500;
  const bindLongPress = (el, send) => {{
    let timer = 0;
    let from = null;
    const stop = () => {{ clearTimeout(timer); from = null; }};
    el.onpointerdown = (e) => {{
      if (e.button) return;
      from = e;
      el.scionHeld = false;
      timer = setTimeout(() => {{ el.scionHeld = true; from = null; send(0); }}, LONG_PRESS_MS);
    }};
    el.onpointermove = (e) => {{
      if (from && Math.hypot(e.clientX - from.clientX, e.clientY - from.clientY) > PAN_SLOP_PX) stop();
    }};
    el.onpointerup = el.onpointercancel = el.onpointerleave = stop;
    el.oncontextmenu = (e) => e.preventDefault(); // A phone's browser opens a menu at the same time.
    el.addEventListener("click", (e) => {{
      if (!el.scionHeld) return;
      el.scionHeld = false;
      e.stopImmediatePropagation();
    }}, {{ capture: true }});
  }};

  const applyOps = (ops) => {{
    let focus = null;
    for (const op of ops) {{
      if (op.op === "CreateView") {{
        const tag = {elements}[op.kind];
        const control = {control_classes}[op.kind];
        const el = control ? controlElement(op.kind, tag, control) : document.createElement(tag);
        el.dataset.nodeId = op.id;
        el.style.position = "absolute";
        if (op.kind === 5 || op.kind === 6) el.style.overflowY = "auto";
        // Embedded pages cannot navigate this one, and never share its origin.
        if (op.kind === 11) {{ el.setAttribute("sandbox", "allow-scripts allow-forms"); el.style.border = "none"; }}
        // The browser's own slab and padding: a button looks and measures as its node says.
        if (op.kind === 3) {{ Object.assign(el.style, {{ border: "none", background: "none", padding: "0", cursor: "pointer" }}); }}
        // And its white box around a field: a phone's is clear until the app gives it a fill.
        if (op.kind === 4) {{ Object.assign(el.style, {{ border: "none", backgroundColor: "transparent", padding: "0 10px" }}); }}
        el.scionField = op.kind === 4 || op.kind === 12;
        if (op.kind === 7 || op.kind === 10 || op.kind === 13) warnUnsupported(op);
        views.set(op.id, el);
        if (op.kind === 0 && !el.parentNode) root.appendChild(el);
      }} else if (op.op === "DestroyView") {{
        freeView(op.id);
      }} else if (op.op === "RetainGhost") {{
        retainGhost(op.id, op.ghost);
      }} else if (op.op === "AttachChild") {{
        const p = views.get(op.parent), c = views.get(op.child);
        if (p && c) {{
          parents.set(op.child, op.parent);
          c.remove();
          p.insertBefore(c, p.children[op.index] ?? null);
          if (p.scionTree === 1) syncGroupChildren(p);
          if (c.scionTree === 2) syncModals(views, root);
        }}
      }} else if (op.op === "DetachChild") {{
        const c = views.get(op.child);
        c?.remove();
        if (c?.scionGroupHidden) {{
          c.scionGroupHidden = false;
          if (c.scionTree !== 3 && !c.scionModalHidden) c.removeAttribute("aria-hidden");
        }}
        parents.delete(op.child);
        if (c?.scionTree === 2) syncModals(views, root);
      }} else if (op.op === "SetFrame") {{
        const el = views.get(op.id);
        frames.set(op.id, {{ x: op.x, y: op.y, width: op.width, height: op.height }});
        if (el) {{
          const parentFrame = frames.get(parents.get(op.id)) ?? {{ x: 0, y: 0 }};
          setTransition(el, "frame", op.transition, ["left", "top", "width", "height"]);
          el.style.left = `${{op.x - parentFrame.x}}px`;
          el.style.top = `${{op.y - parentFrame.y}}px`;
          el.style.width = `${{op.width}}px`;
          el.style.height = `${{op.height}}px`;
        }}
      }} else if (op.op === "SetText") {{
        const el = views.get(op.id);
        if (el) {{
          if (el.tagName === "INPUT" || el.tagName === "TEXTAREA") el.value = op.text;
          else fillText(el, op.text);
        }}
      }} else if (op.op === "RegisterFont") {{
        const face = new FontFace(op.family, op.bytes, {{ weight: String(400 + op.weight * 100) }});
        document.fonts.add(face);
        face.load().catch(() => warnUnsupported(op));
      }} else if (op.op === "SetTextStyle") {{
        const el = views.get(op.id);
        if (el) {{
          el.style.fontSize = `${{op.fontSize}}px`;
          el.style.fontWeight = String(op.weight);
          el.style.color = rgbaToCss(op.colorRgba);
          styleText(el, op.fontFamily);
          if (el.scionField) describeEntry(el, op.fontFamily);
          drawSymbol(el);
        }}
      }} else if (op.op === "SetBackground") {{
        const el = views.get(op.id);
        if (el) {{
          const clear = (op.colorRgba & 0xff) === 0;
          // The colour alone: `background` would also drop the gradient over it.
          el.style.backgroundColor = clear && el.scionPlaceholder ? el.scionPlaceholder : rgbaToCss(op.colorRgba);
          el.scionRadius = op.cornerRadius;
          el.style.borderRadius = cornerCss(el);
          el.style.border = op.borderWidth > 0 ? `${{op.borderWidth}}px solid ${{rgbaToCss(op.borderRgba)}}` : "none";
        }}
      }} else if (op.op === "SetSurface") {{
        const el = views.get(op.id);
        if (el) {{
          el.scionCorners = op.corners;
          el.style.borderRadius = cornerCss(el);
          el.style.boxShadow = shadowCss(op.shadow);
          el.style.backgroundImage = gradientCss(op.gradient);
          // Under the border as well, as on the phones.
          el.style.backgroundOrigin = op.gradient ? "border-box" : "";
        }}
      }} else if (op.op === "SetVisibility") {{
        const el = views.get(op.id);
        if (el) {{
          el.scionPendingHide = false;
          setTransition(el, "opacity", op.transition, ["opacity"]);
          if (op.hidden && op.transition && op.transition.durationMs > 0 && el.style.display !== "none") {{
            el.scionPendingHide = true;
            el.style.opacity = "0";
            const finishHide = () => {{
              if (el.scionPendingHide) {{
                el.scionPendingHide = false;
                el.style.display = "none";
                if (el.scionTree === 2) syncModals(views, root);
              }}
            }};
            if (typeof el.addEventListener === "function") el.addEventListener("transitionend", finishHide, {{ once: true }});
            setTimeout(finishHide, op.transition.durationMs + 34);
          }} else {{
            el.style.display = op.hidden ? "none" : el.scionDisplay ?? "";
            el.style.opacity = String(op.opacity);
            if (el.scionTree === 2) syncModals(views, root);
          }}
        }}
      }} else if (op.op === "SetAccessibility") {{
        const el = views.get(op.id);
        if (el) describeRole(el, op);
        if (el && op.testId !== null) el.setAttribute("data-testid", op.testId);
        else el?.removeAttribute("data-testid");
      }} else if (op.op === "SetA11yState") {{
        const el = views.get(op.id);
        if (el) describeState(el, op.flags, op.value);
      }} else if (op.op === "SetA11yTree") {{
        const el = views.get(op.id);
        if (el) describeTree(el, op.tree, views, root);
      }} else if (op.op === "AnnounceScreen") {{
        const el = views.get(op.id);
        if (el) announceScreen(el);
      }} else if (op.op === "PresentOverlay") {{
        const el = views.get(op.id);
        if (el) el.scionOverlayDismiss = op.dismissOnBackdrop;
      }} else if (op.op === "DismissOverlay") {{
        // Overlay nodes are hidden or destroyed by core.
      }} else if (op.op === "SetControl") {{
        const el = views.get(op.id);
        if (el) styleControl(el, op);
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
          el.scionSymbol = op.srcKind === 1 && op.src.startsWith("sf:") ? op.src.slice(3) : null;
          if (el.scionSymbol) drawSymbol(el);
          else if (op.srcKind === 0) {{
            const url = URL.createObjectURL(new Blob([op.src]));
            imageUrls.set(op.id, url);
            el.src = url;
          }} else el.src = op.src;
        }}
      }} else if (op.op === "SetImagePlaceholder") {{
        const el = views.get(op.id);
        if (el?.tagName === "INPUT" || el?.tagName === "TEXTAREA") el.style.setProperty("--scion-placeholder", rgbaToCss(op.colorRgba));
        else if (el) el.style.backgroundColor = el.scionPlaceholder = rgbaToCss(op.colorRgba);
      }} else if (op.op === "SetPlaceholder") {{
        const el = views.get(op.id);
        if (el) el.placeholder = op.text;
      }} else if (op.op === "SetTextInsets") {{
        const el = views.get(op.id);
        if (el) el.style.padding = `${{op.top}}px ${{op.right}}px ${{op.bottom}}px ${{op.left}}px`;
      }} else if (op.op === "SetTransform") {{
        const el = views.get(op.id);
        if (el) {{
          el.style.transform =
            `translate(${{op.translateX}}px, ${{op.translateY}}px) rotate(${{op.rotationRad}}rad) scale(${{op.scaleX}}, ${{op.scaleY}})`;
          setTransition(el, "opacity", null);
          el.style.opacity = String(op.opacity);
        }}
      }} else if (op.op === "SetProgress") {{
        const el = views.get(op.id);
        if (el && op.fraction !== null) el.value = Math.max(0, Math.min(1, op.fraction));
        else el?.removeAttribute("value"); // Without one, `<progress>` is indeterminate.
      }} else if (op.op === "SetReturnKeyType") {{
        const el = views.get(op.id);
        if (el) el.enterKeyHint = ["done", "next", "search", "send"][op.kind];
      }} else if (op.op === "SetFocus") {{
        focus = op;
      }} else if (op.op === "BindEvent") {{
        const el = views.get(op.id);
        handlers.set(`${{op.id}}:${{op.event}}`, op.handlerId);
        const send = (kind, value) => applyOps(callBytes(wasmExports.scion_dispatch_event, encodeGuestEvent(op.handlerId, kind, value)));
        if (el && op.event === 0) {{
          el.onclick = () => send(1);
        }} else if (el && op.event === 1) {{
          el.oninput = (e) => send(2, e.target.value);
        }} else if (el && op.event === 2) {{
          // Not at once: taking a focused field away or focusing one is itself part of a batch.
          el.onfocus = () => queueMicrotask(() => send(3, true));
          el.onblur = () => queueMicrotask(() => send(3, false));
        }} else if (el && op.event === 3) {{
          el.onscroll = () => reportScroll(el, op.handlerId);
        }} else if (el && op.event === 4) {{
          bindSubmit(el, send);
        }} else if (el && op.event === 5) {{
          bindLongPress(el, send);
        }} else if (el && op.event === 10) {{
          el.oninput = () => send(8, controlValue(el));
        }} else if (el && op.event !== 8) warnUnsupported(op); // The guest tells `.on_pan` of the drags it is sent.
      }} else if (op.op !== "SetContentSize") {{ // The browser sizes overflowing content itself.
        warnUnsupported(op);
      }}
    }}
    // The tree's root is the first view a new tree creates. A `Screen` was put on the page when it
    // was made; a root of any other kind still has no parent to appear in.
    const first = views.get(ops.find((op) => op.op === "CreateView")?.id);
    if (first && !first.parentNode) root.prepend(first);
    // Last, because a node may be focused by an op that precedes the one attaching it.
    if (focus?.id) views.get(focus.id)?.focus();
    else if (focus && root.contains(document.activeElement)) document.activeElement.blur();
    // This diff may have mounted something that animates or asked for a recognizer.
    pumpHostActions();
    pumpMotionBinds();
    requestClockFrame();
    requestMotionFrame();
  }};

  // Escape dismisses the topmost visible dismissible overlay modal.
  if (typeof document.addEventListener === "function") {{
    document.addEventListener("keydown", (e) => {{
      if (e.key !== "Escape") return;
      let top = null;
      for (const [id, el] of views) {{
        if (el.scionTree === 2 && el.scionOverlayDismiss && el.style.display !== "none") top = id;
      }}
      const handler = top ? handlers.get(`${{top}}:0`) : null;
      if (handler) {{
        e.preventDefault();
        applyOps(callBytes(wasmExports.scion_dispatch_event, encodeGuestEvent(handler, 1)));
      }}
    }});
  }}

  // --- Timers ----------------------------------------------------------------------------
  // The guest's clock moves only when it is told to. Frames run while it has timers waiting
  // (toasts, debounced effects, transitions) and stop when it has none.
  const hasClock = typeof wasmExports.scion_clock_pending === "function";
  const MAX_CLOCK_STEP_MS = 100; // After a stall, time resumes instead of jumping.
  let clockScheduled = false;
  let clockAt = null;
  const pumpClockFrame = (tsMs) => {{
    clockScheduled = false;
    const elapsed = clockAt === null ? 0 : Math.min(MAX_CLOCK_STEP_MS, Math.floor(tsMs - clockAt));
    // The part of a millisecond left over is counted by the next frame.
    clockAt = clockAt === null || elapsed === MAX_CLOCK_STEP_MS ? tsMs : clockAt + elapsed;
    const immediate = wasmExports.scion_clock_pending() === 2;
    const bytes = elapsed > 0 || immediate ? readPackedBytes(wasmExports.scion_advance_clock(BigInt(elapsed))) : null;
    if (bytes) applyOps(decodeMutationOps(bytes));
    requestClockFrame();
  }};
  const requestClockFrame = () => {{
    if (!hasClock || clockScheduled || document.hidden) return;
    if (wasmExports.scion_clock_pending() === 0) {{ clockAt = null; return; }}
    clockScheduled = true;
    requestAnimationFrame(pumpClockFrame);
  }};

  // --- Motion runtime --------------------------------------------------------------------
  // Feature-detected: a guest built without motion simply does not export these, and the loop
  // never starts. Rust owns the engine; this schedules frames and writes the styles it is given.
  const hasMotion = typeof wasmExports.scion_motion_frame === "function";
  let motionScheduled = false;
  let pendingPans = [];
  let pendingScrolls = [];

  const idFromPair = (hi, lo) => ((BigInt(hi) << 32n) | BigInt(lo >>> 0)).toString();
  const idToPair = (id) => {{
    const v = BigInt(id);
    return {{ hi: Number(BigInt.asIntN(32, v >> 32n)), lo: Number(BigInt.asIntN(32, v & 0xffffffffn)) }};
  }};

  // Copies a packed (ptr, len) result out of linear memory and frees it; null when empty.
  const readPackedBytes = (packed) => {{
    const ptr = Number(packed >> 32n);
    const len = Number(packed & 0xffffffffn);
    if (len === 0) return null;
    const copy = new Uint8Array(wasmExports.memory.buffer, ptr, len).slice();
    wasmExports.scion_free(ptr, len);
    return copy;
  }};

  const applyMotionBuffer = (bytes) => {{
    const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    if (bytes.byteLength < MOTION_HEADER_BYTES || dv.getUint32(0, true) !== MOTION_MAGIC) return;
    const frameCount = dv.getUint32(8, true);
    const ghostCount = dv.getUint32(12, true);
    let at = MOTION_HEADER_BYTES;
    for (let i = 0; i < frameCount; i++) {{
      const el = views.get(idFromPair(dv.getInt32(at, true), dv.getInt32(at + 4, true)));
      const changed = dv.getUint32(at + 8, true);
      if (el) {{
        // A channel whose bit is clear keeps its last value, so only flagged ones are written.
        if (changed & CH_TRANSFORM) {{
          el.style.transform =
            `translate3d(${{dv.getFloat32(at + 12, true)}}px, ${{dv.getFloat32(at + 16, true)}}px, 0)`
            + ` scale(${{dv.getFloat32(at + 20, true)}}, ${{dv.getFloat32(at + 24, true)}})`
            + ` rotate(${{dv.getFloat32(at + 28, true)}}deg)`;
        }}
        if (changed & CH_OPACITY) {{
          setTransition(el, "opacity", null);
          el.style.opacity = String(dv.getFloat32(at + 32, true));
        }}
        if (changed & CH_CORNER_RADIUS) {{ el.scionRadius = dv.getFloat32(at + 36, true); el.style.borderRadius = cornerCss(el); }}
        if (changed & CH_COLOR) el.style.backgroundColor = rgbaToCss(dv.getUint32(at + 40, true));
      }}
      at += MOTION_FRAME_BYTES;
    }}
    // Ghosts: elements Rust kept mounted past their node so an exit could play. Their destroy op
    // was withheld, so this is the one and only place they are removed.
    for (let i = 0; i < ghostCount; i++) {{
      freeView(idFromPair(dv.getInt32(at, true), dv.getInt32(at + 4, true)));
      at += MOTION_GHOST_BYTES;
    }}
  }};

  const sendMotionInput = () => {{
    if (pendingPans.length === 0 && pendingScrolls.length === 0) return;
    const batch = encodeMotionInput(pendingPans, pendingScrolls);
    pendingPans = [];
    pendingScrolls = [];
    const ptr = wasmExports.scion_alloc(batch.length);
    new Uint8Array(wasmExports.memory.buffer, ptr, batch.length).set(batch);
    wasmExports.scion_motion_input(ptr, batch.length);
    wasmExports.scion_free(ptr, batch.length);
  }};

  const pumpMotionFrame = (tsMs) => {{
    motionScheduled = false;
    // A hidden tab is throttled or frozen by the browser; stop rather than animate blind.
    if (document.hidden) return;
    sendMotionInput();
    const bytes = readPackedBytes(wasmExports.scion_motion_frame(BigInt(Math.round(tsMs * 1000))));
    requestClockFrame(); // What a motion that just ended has changed waits there.
    if (!bytes) return; // Rust reports idle by returning nothing: the loop ends here.
    applyMotionBuffer(bytes);
    requestMotionFrame();
  }};

  const requestMotionFrame = () => {{
    if (!hasMotion || motionScheduled || document.hidden) return;
    motionScheduled = true;
    requestAnimationFrame(pumpMotionFrame);
  }};

  // Velocity measured over the same horizon every Scion platform uses, so a flick released at the
  // same speed hands the same number to the same engine in a browser as on a phone.
  const VELOCITY_HORIZON_MS = {velocity_horizon_ms};
  const PAN_SLOP_PX = 8; // The browser exposes no touch slop; 8 CSS px is the platform convention.

  const bindPanMotion = (el, hi, lo) => {{
    if (el.dataset.scionPan === "1") return;
    el.dataset.scionPan = "1";
    // The drag is ours; don't let the page scroll under it, except along the axis it leaves free.
    if (!el.style.touchAction) el.style.touchAction = "none";
    // An exit keeps this element under another id, and the next tree reissues this one.
    const owner = el.dataset.nodeId;
    let origin = null;
    let dragging = false;
    let samples = [];
    const push = (phase, tx, ty, vx, vy) => {{
      if (el.dataset.nodeId !== owner) return;
      pendingPans.push({{ hi, lo, phase, tx, ty, vx, vy }});
      requestMotionFrame();
    }};
    const velocity = () => {{
      // Oldest sample still inside the horizon vs the newest: a measurement, not a decision.
      const newest = samples[samples.length - 1];
      let oldest = samples[0];
      for (const s of samples) {{
        if (newest.t - s.t <= VELOCITY_HORIZON_MS) {{ oldest = s; break; }}
      }}
      const dt = (newest.t - oldest.t) / 1000;
      if (dt <= 0) return {{ vx: 0, vy: 0 }};
      return {{ vx: (newest.x - oldest.x) / dt, vy: (newest.y - oldest.y) / dt }};
    }};
    el.addEventListener("pointerdown", (e) => {{
      origin = {{ x: e.clientX, y: e.clientY }};
      samples = [{{ x: e.clientX, y: e.clientY, t: e.timeStamp }}];
      dragging = false;
      el.setPointerCapture(e.pointerId);
    }});
    el.addEventListener("pointermove", (e) => {{
      if (!origin) return;
      const tx = e.clientX - origin.x;
      const ty = e.clientY - origin.y;
      samples.push({{ x: e.clientX, y: e.clientY, t: e.timeStamp }});
      if (samples.length > 8) samples.shift();
      if (!dragging) {{
        if (Math.abs(tx) < PAN_SLOP_PX && Math.abs(ty) < PAN_SLOP_PX) return;
        dragging = true;
        push(0, 0, 0, 0, 0); // Began: the engine reads this as "catch this element".
      }}
      push(1, tx, ty, 0, 0);
    }});
    const release = (phase) => (e) => {{
      if (!origin) return;
      if (dragging) {{
        if (phase === 2) samples.push({{ x: e.clientX, y: e.clientY, t: e.timeStamp }});
        const {{ vx, vy }} = phase === 2 ? velocity() : {{ vx: 0, vy: 0 }};
        push(phase, e.clientX - origin.x, e.clientY - origin.y, vx, vy);
      }}
      origin = null;
      dragging = false;
    }};
    el.addEventListener("pointerup", release(2));
    el.addEventListener("pointercancel", release(3));
  }};

  const bindScrollMotion = (el, hi, lo) => {{
    if (el.dataset.scionScrollMotion === "1") return;
    el.dataset.scionScrollMotion = "1";
    const owner = el.dataset.nodeId;
    el.addEventListener("scroll", () => {{
      if (el.dataset.nodeId !== owner) return;
      pendingScrolls.push({{ hi, lo, x: el.scrollLeft, y: el.scrollTop }});
      requestMotionFrame();
    }}, {{ passive: true }});
  }};

  const pumpMotionBinds = () => {{
    if (!hasMotion || typeof wasmExports.scion_motion_binds !== "function") return;
    const bytes = readPackedBytes(wasmExports.scion_motion_binds());
    if (!bytes) return;
    const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    if (dv.getUint32(0, true) !== MOTION_BIND_MAGIC) return;
    const count = dv.getUint32(4, true);
    for (let i = 0, at = MOTION_BIND_HEADER_BYTES; i < count; i++, at += MOTION_BIND_BYTES) {{
      const kind = dv.getUint32(at, true);
      const hi = dv.getInt32(at + 4, true);
      const lo = dv.getInt32(at + 8, true);
      const el = views.get(idFromPair(hi, lo));
      if (!el) continue;
      if (kind === 0) bindPanMotion(el, hi, lo);
      // The page itself is what two fingers zoom in a browser.
      else if (kind === 2) warnUnsupported({{ op: "ZoomMotion" }});
      else bindScrollMotion(el, hi, lo);
    }}
  }};

  // The part of a `scion_layout::motion` command that only the page can do: `[id, what, value]`,
  // where `what` is a CSS property or one of the four jobs below. Rust plays the rest.
  const pumpHostActions = () => {{
    if (typeof wasmExports.scion_host_actions === "function") runHostActions(wasmExports.scion_host_actions());
  }};
  const runHostActions = (packed) => {{
    const bytes = readPackedBytes(packed);
    for (const [id, what, value] of bytes ? JSON.parse(decoder.decode(bytes)) : []) {{
      const el = views.get(id);
      if (what === "@unplayed") warnUnsupported({{ op: value }});
      else if (!el) continue;
      else if (what === "@press") bindPress(el, id);
      else if (what === "@scroll") {{
        const [x, y, animated] = value;
        el.scrollTo({{ left: x ?? el.scrollLeft, top: y ?? el.scrollTop, behavior: animated && !reduceMotionQuery.matches ? "smooth" : "instant" }});
      }} else if (what === "@measure") {{
        const box = views.get(value)?.getBoundingClientRect(), page = root.getBoundingClientRect();
        if (box) runHostActions(wasmExports.scion_measured(BigInt(id), box.x - page.x, box.y - page.y, box.width, box.height));
      }} else el.style[what] = value;
    }}
  }};
  const bindPress = (el, id) => {{
    if (el.dataset.scionPress === "1") return;
    el.dataset.scionPress = "1";
    let down = false;
    const report = (now) => {{
      if (now === down || el.dataset.nodeId !== id) return;
      down = now;
      wasmExports.scion_press(BigInt(id), now ? 1 : 0);
      requestMotionFrame();
    }};
    el.addEventListener("pointerdown", (e) => {{
      // The innermost one answers: a button on a card does not press the card.
      if (e.target.closest("[data-scion-press]") === el) report(true);
    }});
    for (const end of ["pointerup", "pointercancel", "pointerleave"]) el.addEventListener(end, () => report(false));
  }};

  const syncReduceMotion = (reduced) => {{
    if (typeof wasmExports.scion_set_reduce_motion === "function") {{
      wasmExports.scion_set_reduce_motion(reduced ? 1 : 0);
    }}
  }};
  const reduceMotionQuery = window.matchMedia("(prefers-reduced-motion: reduce)");
  reduceMotionQuery.addEventListener("change", (e) => syncReduceMotion(e.matches));

  // A hidden tab is backgrounded: Rust re-bases its frame clock so returning to the tab does not
  // replay the whole time away as one enormous step.
  document.addEventListener("visibilitychange", () => {{
    if (typeof wasmExports.scion_on_lifecycle === "function") {{
      applyOps(decodeMutationOps(readPackedBytes(
        wasmExports.scion_on_lifecycle(document.hidden ? 2 : 0)) ?? new Uint8Array(0)));
    }}
    clockAt = null;
    if (!document.hidden) {{ requestMotionFrame(); requestClockFrame(); }}
  }});

  // "Fit" is the browser window itself: its size in CSS pixels, its pixel ratio, and the part of it
  // an on-screen keyboard covers (`visualViewport`). The system's text size is not observable by a
  // page, so the font scale stays 1; a browser's zoom changes the pixel ratio instead.
  const fitViewport = () => {{
    const visual = window.visualViewport;
    const height = visual ? visual.height : window.innerHeight;
    const keyboardHeight = visual ? Math.max(0, window.innerHeight - visual.height - visual.offsetTop) : 0;
    return {{ width: root.clientWidth || window.innerWidth, height, scale: window.devicePixelRatio || 1, top: 0, bottom: 0, left: 0, right: 0, keyboardHeight }};
  }};
  const currentViewport = () => activePreset === "fit"
    ? {{ ...fitViewport(), darkMode, fontScale: 1.0 }}
    : {{ ...PRESETS[activePreset], darkMode, fontScale: 1.0, keyboardHeight: 0 }};
  const syncShellSize = () => {{
    if (activePreset === "fit") {{
      root.style.width = "100%";
      root.style.height = `${{window.visualViewport ? window.visualViewport.height : window.innerHeight}}px`;
      return;
    }}
    const vp = currentViewport();
    root.style.width = `${{vp.width}}px`;
    root.style.height = `${{vp.height}}px`;
  }};
  const tellViewport = () => applyOps(callBytes(wasmExports.scion_on_viewport, encodeViewport(currentViewport())));

  syncShellSize();
  // First, because the first build already decides how its transitions run.
  syncReduceMotion(reduceMotionQuery.matches);
  applyOps(callBytes(wasmExports.scion_init, encodeViewport(currentViewport())));
  status.textContent = `Mounted ${{views.size}} native DOM nodes (ABI v${{wasmExports.scion_abi_version()}})`;

  document.querySelectorAll("button[data-preset]").forEach((btn) => {{
    btn.addEventListener("click", () => {{
      activePreset = btn.dataset.preset;
      document.querySelectorAll("button[data-preset]").forEach((b) => b.classList.toggle("active", b === btn));
      syncShellSize();
      tellViewport();
    }});
  }});

  const themeToggle = document.getElementById("theme-toggle");
  const showTheme = () => {{ if (themeToggle) themeToggle.textContent = `Theme: ${{darkMode ? "Dark" : "Light"}}`; }};
  showTheme();
  themeToggle?.addEventListener("click", () => {{
    darkMode = !darkMode;
    themeChosen = true;
    showTheme();
    tellViewport();
  }});
  darkQuery.addEventListener("change", (e) => {{
    if (themeChosen) return;
    darkMode = e.matches;
    showTheme();
    tellViewport();
  }});

  // The window, its pixel ratio and its on-screen keyboard: one viewport per frame at most.
  let fitPending = false;
  const refit = () => {{
    if (activePreset !== "fit" || fitPending) return;
    fitPending = true;
    requestAnimationFrame(() => {{ fitPending = false; syncShellSize(); tellViewport(); }});
  }};
  window.addEventListener("resize", refit);
  window.visualViewport?.addEventListener("resize", refit);
  window.visualViewport?.addEventListener("scroll", refit);
  if (typeof ResizeObserver === "function") new ResizeObserver(refit).observe(root);
  const watchPixelRatio = () => {{
    const query = window.matchMedia(`(resolution: ${{window.devicePixelRatio}}dppx)`);
    query.addEventListener("change", () => {{ refit(); watchPixelRatio(); }}, {{ once: true }});
  }};
  watchPixelRatio();

{agent_bridge}}}

bootScionWeb().catch((err) => {{
  const status = document.getElementById("scion-status");
  if (status) status.textContent = `Boot failed: ${{err}}`;
  console.error(err);
}});
"#
    )
}
