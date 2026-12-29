// System symbols (`sf:heart.fill`), drawn from `scion_core::SYMBOL_DRAWINGS`, which is fetched with the first one.

let symbolDrawings = null;

function loadSymbols() {
  symbolDrawings ??= (async () => {
    const packed = await fetch(new URL("./symbols.z", import.meta.url));
    if (!packed.ok) throw new Error(`symbols.z: ${packed.status}`);
    const text = await new Response(packed.body.pipeThrough(new DecompressionStream("deflate"))).text();
    const drawings = new Map();
    for (const line of text.split("\n")) {
      const [names, path] = line.split("\t");
      if (path) for (const name of names.split(" ")) drawings.set(name, path);
    }
    return drawings;
  })();
  return symbolDrawings;
}

// Draws an image element's symbol again whenever its name, colour or weight changes.
async function drawSymbol(el) {
  const name = el.scionSymbol;
  if (!name) return;
  const path = (await loadSymbols().catch(() => null))?.get(name);
  if (el.scionSymbol !== name) return;
  if (!path) {
    el.removeAttribute("src");
    return;
  }
  const color = el.style.color || "#000";
  const weight = Number(el.style.fontWeight) || 400;
  const stroke = weight >= 500 ? ` stroke="${color}" stroke-linejoin="round" stroke-width="${(weight - 400) * 0.12}"` : "";
  // The drawings keep a margin inside their 960 units; SF Symbols do not.
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="40 -920 880 880"><path fill="${color}"${stroke} d="${path}"/></svg>`;
  el.src = `data:image/svg+xml,${encodeURIComponent(svg)}`;
}
