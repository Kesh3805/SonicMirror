import { PRISM } from "./prism";

export const VERTEX = `#version 300 es
uniform vec4 uRect; uniform vec2 uView; out vec2 vP;
void main() {
  vec2 c = vec2(gl_VertexID & 1, gl_VertexID >> 1);
  vP = c * uRect.zw;
  vec2 p = (uRect.xy + vP) / uView * 2. - 1.;
  gl_Position = vec4(p.x, -p.y, 0, 1);
}`;

const vec3 = (c: readonly number[]) => `vec3(${c.map((v) => (v / 255).toFixed(4)).join(",")})`;

/**
 * A disc: angle is time, clockwise from twelve; radius is pitch, low at the
 * hub. A halftone screen carries energy in the size of its dots. Where the
 * track has been played the dots grow until they run together.
 */
export const FRAGMENT = `#version 300 es
precision highp float;
in vec2 vP; out vec4 o;
uniform sampler2D uT;
uniform vec4 uRect;
uniform float uPx, uAlpha, uTurn, uHalf, uPlayed, uLive, uSpan, uDark, uCell, uBack;
const vec3 S[${PRISM.length}] = vec3[](${PRISM.map(vec3).join(",")});
const float HUB = .2;

vec3 prism(float y) {
  float x = clamp(y, 0., 1.) * ${(PRISM.length - 1).toFixed(1)};
  int i = min(int(x), ${PRISM.length - 2});
  return mix(S[i], S[i + 1], x - float(i));
}
float energy(float t, float f) {
  t /= uSpan;
  return t < 0. || t > 1. ? 0. : texture(uT, vec2(t, f)).r;
}
// x: energy, y: place on the pitch axis, z: time
vec3 sampleAt(vec2 p) {
  float a = atan(p.x, -p.y) / 6.2831853;
  float t = uHalf != 0. ? abs(a) * 2. : fract(a + uTurn);
  float f = (length(p) - HUB) / (1. - HUB);
  if (f < 0. || f > 1.) return vec3(0., f, t);
  return vec3(energy(t, f), f, t);
}
void main() {
  float R = uRect.z * .5;
  vec2 at = vP - R;
  if (length(at) > R + 1.) discard;
  float c = uCell;
  const mat2 M = mat2(.8776, -.4794, .4794, .8776);
  vec2 q = floor(M * at / c) + .5;
  float cover = 0.;
  for (int i = -1; i <= 1; i++) for (int k = -1; k <= 1; k++) {
    vec2 dot_ = ((q + vec2(i, k)) * c) * M;
    if (uHalf != 0. && dot_.x * uHalf < c * .3) continue;
    vec3 s = sampleAt(dot_ / R);
    if (s.y < 0. || s.y > 1.) continue;
    float v = clamp((s.x - .14) / .5, 0., 1.);
    float melt = 1.;
    if (uPlayed >= 0.) {
      float d = s.z - uPlayed;
      melt = max(step(d, 0.), exp(-d * d * 2600.) * (.5 + .5 * uLive));
    }
    float r = c * mix(.4, .8, melt) * sqrt(v);
    cover = max(cover, smoothstep(r + uPx * .7, r - uPx * .7, distance(at, dot_)) * step(.07 * c, r));
  }
  if ((cover <= 0. && uBack == 0.) || (uHalf != 0. && at.x * uHalf < 0.)) discard;
  // At small sizes whole dots would leave a jagged hub, so it is cut round.
  if (c < 5.) cover *= smoothstep(-uPx, uPx, length(at) - HUB * R);
  vec3 s = sampleAt(at / R);
  vec3 h = prism(s.y);
  vec3 col = mix(h * mix(vec3(.9, .86, .92), vec3(.62, .5, .72), uDark), h, smoothstep(.25, .9, s.x));
  col = mix(col, vec3(1.), .35 * smoothstep(.86, 1., s.x));
  float grain = fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5453) - .5;
  col = clamp(col + grain * .075, 0., 1.);
  // Backed discs lie on one another like coins; the ground is black or white.
  o = uBack > 0.
    ? vec4(mix(vec3(1. - uDark), col, cover * uAlpha), 1.) * smoothstep(R, R - uPx * 1.5, length(at))
    : vec4(col, 1.) * cover * uAlpha;
}`;
