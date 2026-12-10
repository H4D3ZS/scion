// The same aurora as Scion's `ShaderPreset::AuroraMesh` (scion-ios MSL / runner AGSL).
#version 460 core
#include <flutter/runtime_effect.glsl>

uniform vec2 uSize;
uniform float uTime;
uniform float uIntensity;
uniform vec4 c0;
uniform vec4 c1;
uniform vec4 c2;

out vec4 fragColor;

float hash21(vec2 p) { p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }
float vnoise(vec2 p) {
  vec2 i = floor(p); vec2 f = fract(p); vec2 w = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash21(i), hash21(i + vec2(1.0, 0.0)), w.x), mix(hash21(i + vec2(0.0, 1.0)), hash21(i + vec2(1.0, 1.0)), w.x), w.y);
}
float fbm(vec2 p) { float v = 0.0; float a = 0.5; for (int i = 0; i < 4; i++) { v += a * vnoise(p); p = p * 2.03 + 17.0; a *= 0.5; } return v; }

void main() {
  vec2 uv = FlutterFragCoord().xy / uSize;
  vec2 p = uv * vec2(uSize.x / max(uSize.y, 1.0), 1.0) * 1.6;
  float t = uTime * 0.12;
  vec2 q = vec2(fbm(p + t), fbm(p + vec2(5.2, 1.3) - t));
  float n = fbm(p + 2.5 * q + vec2(t * 0.7, -t * 0.4));
  float m = smoothstep(0.25, 0.85, n);
  vec3 col = mix(c0.rgb, c1.rgb, m);
  col = mix(col, c2.rgb, smoothstep(0.5, 0.95, q.x) * uIntensity);
  float a = mix(c0.a, c1.a, m);
  fragColor = vec4(col * a, a);
}
