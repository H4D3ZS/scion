const FAMILIES = {
  rounded: "ui-rounded, system-ui, sans-serif",
  serif: "ui-serif, Georgia, serif",
  monospace: "ui-monospace, Menlo, Consolas, monospace",
};

// A node's family string: a plain name, or `scion:` and a list of traits (`scion_layout::TextTraits`).
function textTraits(family) {
  const traits = { font: null, tnum: false, lh: 0, ls: 0, align: "start", lines: 0 };
  if (!family?.startsWith("scion:")) {
    traits.font = family || null;
  } else for (const item of family.slice(6).split(",")) {
    const at = item.indexOf("=");
    const key = item.slice(0, at), value = item.slice(at + 1);
    if (item === "tnum") traits.tnum = true;
    else if (key === "font" || key === "align") traits[key] = value;
    else if (key === "lh" || key === "ls" || key === "lines") traits[key] = Number(value) || 0;
  }
  if (traits.font === "system") traits.font = null;
  return traits;
}

function fontStack(family) {
  if (!family) return "inherit"; // A form control has a font of its own to replace.
  return Object.hasOwn(FAMILIES, family) ? FAMILIES[family] : `${JSON.stringify(family)}, system-ui, sans-serif`;
}

// Sets everything a family string asks for. The measuring element and the views both go through
// here, so a text is drawn as it was measured.
function styleText(el, family) {
  const traits = textTraits(family);
  const field = el.tagName === "INPUT" || el.tagName === "TEXTAREA";
  const lines = field ? 0 : traits.lines;
  el.style.fontFamily = fontStack(traits.font);
  el.style.fontVariantNumeric = traits.tnum ? "tabular-nums" : "";
  el.style.lineHeight = traits.lh > 0 && !field ? String(traits.lh) : "";
  el.style.letterSpacing = traits.ls !== 0 && !field ? `${traits.ls}em` : "";
  // A button centers its title on every platform.
  el.style.textAlign = traits.align !== "start" && el.tagName !== "BUTTON" ? traits.align : "";
  el.scionDisplay = lines > 0 ? "-webkit-box" : "";
  if (el.style.display !== "none") el.style.display = el.scionDisplay;
  el.style.webkitBoxOrient = lines > 0 ? "vertical" : "";
  el.style.webkitLineClamp = lines > 0 ? String(lines) : "";
  el.style.overflow = lines > 0 ? "hidden" : "";
}

// Plain text, or the spans of `scion_layout::rich`: "\u0001attributes\u0002text" each.
function fillText(el, text) {
  if (!text.startsWith("\u0001")) {
    el.textContent = text;
    return;
  }
  el.textContent = "";
  for (const chunk of text.split("\u0001").slice(1)) {
    const at = chunk.indexOf("\u0002");
    const span = document.createElement("span");
    span.textContent = chunk.slice(at + 1);
    const lineStyles = [];
    let rest = chunk.slice(0, Math.max(at, 0));
    while (rest && rest[0] !== "l") { // A link's target takes the rest of the attributes.
      const end = rest.indexOf(";") < 0 ? rest.length : rest.indexOf(";");
      const key = rest[0], value = rest.slice(1, end);
      rest = rest.slice(end + 1);
      if (key === "w") span.style.fontWeight = value;
      else if (key === "c") span.style.color = `#${value}`;
      else if (key === "s") span.style.fontSize = `${value}em`;
      else if (key === "x") lineStyles.push("line-through");
      else if (key === "u") lineStyles.push("underline");
      else if (key === "t") span.style.fontVariantNumeric = "tabular-nums";
    }
    if (lineStyles.length) span.style.textDecoration = lineStyles.join(" ");
    el.appendChild(span);
  }
}
