// A box's shadow, gradient and rounded corners (`scion_core::SurfaceStyle`).

function cornerCss(el) {
  const radius = `${el.scionRadius ?? 0}px`;
  const corners = el.scionCorners ?? 15;
  if (corners === 15) return radius;
  // CSS goes round clockwise from the top left.
  return [1, 2, 8, 4].map((bit) => (corners & bit ? radius : "0px")).join(" ");
}

function shadowCss(shadow) {
  if (!shadow || (shadow.colorRgba & 0xff) === 0) return "";
  const { x, y, blur, spread, colorRgba } = shadow;
  return `${x}px ${y}px ${Math.max(blur, 0)}px ${spread}px ${rgbaToCss(colorRgba)}`;
}

function gradientCss(gradient) {
  if (!gradient) return "";
  const stops = gradient.stops.map(([color, position]) => `${rgbaToCss(color)} ${position * 100}%`).join(", ");
  const [a, b, c] = gradient.at;
  if (!gradient.radial) return `linear-gradient(${a + 90}deg, ${stops})`; // CSS's 0deg points up.
  const reach = `${Math.max(c, 0) * 100}%`;
  return `radial-gradient(ellipse ${reach} ${reach} at ${a * 100}% ${b * 100}%, ${stops})`;
}
