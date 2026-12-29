// Sliders, switches and spinners (`ControlStyle`), and what a screen reader says about a view
// (`A11yRole`, `A11yState`). The page's stylesheet draws the controls; without it they are the
// browser's own.

const ROLES = [null, "button", "heading", null, "img", "textbox", "link", "tab", "list", "alert", "switch", "checkbox", "radio", "slider"];
const PRESSED = ["button", "link", "tab", "switch", "checkbox", "radio"];

function controlElement(kind, tag, className) {
  const el = document.createElement(tag);
  el.className = className;
  if (kind === 14) {
    el.type = "range";
    el.oninput = () => fillTrack(el);
  } else if (kind === 15) {
    el.type = "checkbox";
    el.setAttribute("role", "switch");
  } else el.setAttribute("role", "progressbar"); // Without a value, one of unknown length.
  return el;
}

// How far along its track a slider is, for the stylesheet.
function fillTrack(el) {
  el.style.setProperty("--scion-at", String((el.value - el.min) / (el.max - el.min)));
}

function controlValue(el) {
  if (el.type === "checkbox") return Number(el.checked);
  fillTrack(el);
  return Number(el.value);
}

function styleControl(el, control) {
  // A color of 0 is left to the stylesheet.
  const color = (part, rgba) => el.style.setProperty(`--scion-${part}`, rgba ? rgbaToCss(rgba) : "");
  color("active", control.activeRgba);
  color("track", control.trackRgba);
  color("thumb", control.thumbRgba);
  if (el.tagName !== "INPUT") return;
  el.disabled = !control.enabled;
  if (el.type === "checkbox") {
    el.checked = control.value >= 0.5;
    return;
  }
  // The range first: the browser keeps the value inside it.
  Object.assign(el, { min: control.min, max: control.max, step: control.step || "any" });
  el.value = control.value;
  fillTrack(el);
}

function describeRole(el, op) {
  const role = ROLES[op.role];
  if (op.label) el.setAttribute("aria-label", op.label);
  if (role) el.setAttribute("role", role);
  el.setAttribute("aria-disabled", String(op.disabled));
  el.scionHint = op.hint;
  describeValue(el);
  // A view that says it is a button takes the keyboard as one.
  if (PRESSED.includes(role) && el.tagName !== "BUTTON" && el.tagName !== "INPUT") {
    el.tabIndex = 0;
    el.onkeydown = (e) => {
      if (e.target !== el || (e.key !== "Enter" && e.key !== " ")) return;
      e.preventDefault();
      el.click();
    };
  }
}

// `flags` holds three answers of two bits each: 0 unsaid, 1 no, 2 yes.
function describeState(el, flags, value) {
  const role = el.getAttribute("role") ?? (el.tagName === "BUTTON" ? "button" : null);
  // A screen reader passes over a state that the role does not have.
  const names = [role === "button" ? "aria-pressed" : "aria-checked", role === "tab" ? "aria-selected" : "aria-current", "aria-expanded"];
  names.forEach((name, i) => {
    const said = (flags >> (2 * i)) & 3;
    if (said) el.setAttribute(name, String(said === 2));
    else el.removeAttribute(name);
  });
  el.scionValue = value;
  describeValue(el);
}

// `tree`: 0 auto, 1 single-item group, 2 modal overlay, 3 silent decoration.
function syncGroupChildren(el) {
  const grouped = el.scionTree === 1;
  for (const child of el.children) {
    if (grouped) {
      child.scionGroupHidden = true;
      child.setAttribute("aria-hidden", "true");
    } else if (child.scionGroupHidden) {
      child.scionGroupHidden = false;
      if (child.scionTree !== 3 && !child.scionModalHidden) child.removeAttribute("aria-hidden");
    }
  }
}

function syncModals(views, root) {
  for (const el of views.values()) {
    if (el.scionModalHidden) {
      el.scionModalHidden = false;
      el.inert = false;
      if (el.scionTree !== 3 && !el.scionGroupHidden) el.removeAttribute("aria-hidden");
    }
  }
  let topModal = null;
  for (const el of views.values()) {
    if (el.scionTree === 2 && el.style.display !== "none" && el.parentNode) topModal = el;
  }
  if (!topModal) return;
  for (let branch = topModal; branch && branch !== root && branch.parentNode; branch = branch.parentNode) {
    for (const sibling of branch.parentNode.children) {
      if (sibling !== branch) {
        sibling.scionModalHidden = true;
        sibling.inert = true;
        sibling.setAttribute("aria-hidden", "true");
      }
    }
  }
}

function describeTree(el, tree, views, root) {
  el.scionTree = tree;
  if (tree === 3) {
    el.setAttribute("aria-hidden", "true");
    el.removeAttribute("aria-modal");
    if (el.scionModalRole) { el.removeAttribute("role"); el.scionModalRole = false; }
  } else {
    if (!el.scionModalHidden && !el.scionGroupHidden) el.removeAttribute("aria-hidden");
    if (tree === 2) {
      el.setAttribute("aria-modal", "true");
      if (!el.getAttribute("role")) { el.setAttribute("role", "dialog"); el.scionModalRole = true; }
    } else {
      el.removeAttribute("aria-modal");
      if (el.scionModalRole) { el.removeAttribute("role"); el.scionModalRole = false; }
    }
  }
  syncGroupChildren(el);
  syncModals(views, root);
}

// A screen reader keeps its place in the page, so a new screen takes the focus to start reading
// there. A container is not focusable by itself, hence the -1.
function announceScreen(el) {
  if (!el.hasAttribute("tabindex")) el.tabIndex = -1;
  el.focus({ preventScroll: true });
}

// Only a slider has a value of its own to put into words; on anything else it goes before the hint.
function describeValue(el) {
  const slider = el.type === "range" || el.getAttribute("role") === "slider";
  const say = (name, text) => (text ? el.setAttribute(name, text) : el.removeAttribute(name));
  say("aria-valuetext", slider ? el.scionValue : null);
  say("aria-description", [slider ? null : el.scionValue, el.scionHint].filter(Boolean).join(", "));
}
