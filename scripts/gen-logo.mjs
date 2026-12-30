// Generates brand/notch-logo.svg — NOTCH emblem: swirl-G dragon mark (navy, cyan, blue) on white disc.
import { writeFileSync, mkdirSync } from "node:fs";
import { dirname } from "node:path";

const C = 256;
const rad = (d) => (d * Math.PI) / 180;
const P = (r, deg) => [C + r * Math.cos(rad(deg)), C + r * Math.sin(rad(deg))];
const f = (n) => Number(n.toFixed(1));

/**
 * Tapered crescent: pointed tips on mid radius `r` at angles a and b,
 * bulging out to r + w/2 on the outer edge and in to r - w/2 on the inner edge.
 */
function crescent(r, w, a, b) {
  const rOut = r + w / 2;
  const rIn = r - w / 2;
  const [tx1, ty1] = P(r, a);
  const [tx2, ty2] = P(r, b);
  const [ox2, oy2] = P(rOut, b);
  const [ix2, iy2] = P(rIn, b);
  const [ix1, iy1] = P(rIn, a);
  const [ox1, oy1] = P(rOut, a);
  const large = Math.abs(b - a) > 180 ? 1 : 0;
  return [
    `M ${f(tx1)} ${f(ty1)}`,
    `Q ${f(ox1)} ${f(oy1)} ${f(ox2)} ${f(oy2)}`,
    `A ${f(rOut)} ${f(rOut)} 0 ${large} 1 ${f(ox2)} ${f(oy2)}`,
    `Q ${f(ox2)} ${f(oy2)} ${f(tx2)} ${f(ty2)}`,
    `Q ${f(ix2)} ${f(iy2)} ${f(ix2)} ${f(iy2)}`,
    `A ${f(rIn)} ${f(rIn)} 0 ${large} 0 ${f(ix2)} ${f(iy2)}`,
    `Q ${f(ix1)} ${f(iy1)} ${f(tx1)} ${f(ty1)}`,
    "Z",
  ].join(" ");
}

/** Simpler tapered crescent: tips at angles a/b on radius r, outer arc rOut, inner arc rIn. */
function swoosh(r, w, a, b) {
  const rOut = r + w / 2;
  const rIn = r - w / 2;
  const [tx1, ty1] = P(r, a);
  const [tx2, ty2] = P(r, b);
  const [ox1, oy1] = P(rOut, a);
  const [ox2, oy2] = P(rOut, b);
  const [ix1, iy1] = P(rIn, a);
  const [ix2, iy2] = P(rIn, b);
  const large = Math.abs(b - a) > 180 ? 1 : 0;
  return [
    `M ${f(tx1)} ${f(ty1)}`,
    `Q ${f(ox1)} ${f(oy1)} ${f(ox1)} ${f(oy1)}`,
    `A ${f(rOut)} ${f(rOut)} 0 ${large} 1 ${f(ox2)} ${f(oy2)}`,
    `Q ${f(ox2)} ${f(oy2)} ${f(tx2)} ${f(ty2)}`,
    `Q ${f(ix2)} ${f(iy2)} ${f(ix2)} ${f(iy2)}`,
    `A ${f(rIn)} ${f(rIn)} 0 ${large} 0 ${f(ix2)} ${f(iy2)}`,
    `Q ${f(ix1)} ${f(iy1)} ${f(tx1)} ${f(ty1)}`,
    "Z",
  ].join(" ");
}

const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" width="512" height="512">
  <defs>
    <linearGradient id="blue" x1="0" y1="0" x2="1" y2="0.35">
      <stop offset="0" stop-color="#1ea7ff"/>
      <stop offset="0.5" stop-color="#1656f2"/>
      <stop offset="1" stop-color="#0a2fc4"/>
    </linearGradient>
    <radialGradient id="eyeglow" cx="0.5" cy="0.5" r="0.5">
      <stop offset="0" stop-color="#9ff4ff"/>
      <stop offset="0.55" stop-color="#1c7dff"/>
      <stop offset="1" stop-color="#0a2a7a"/>
    </radialGradient>
    <linearGradient id="cyan" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#22e7f5"/>
      <stop offset="1" stop-color="#17b8f5"/>
    </linearGradient>
    <linearGradient id="navy" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#10233f"/>
      <stop offset="1" stop-color="#061226"/>
    </linearGradient>
  </defs>

  <circle cx="256" cy="256" r="240" fill="#ffffff"/>

  <!-- navy hood: top-left sweeping over the top -->
  <path d="${swoosh(162, 92, 158, 322)}" fill="url(#navy)"/>

  <!-- cyan crest at top -->
  <path d="${swoosh(184, 44, 250, 340)}" fill="url(#cyan)"/>

  <!-- fangs hanging from the hood's right end -->
  <path d="M 390 158 L 400 234 L 354 196 Z" fill="url(#navy)"/>
  <path d="M 352 160 L 368 230 L 328 190 Z" fill="url(#navy)"/>

  <!-- lower cyan swoosh, bottom-left -->
  <path d="${swoosh(182, 38, 70, 168)}" fill="url(#cyan)"/>

  <!-- lower navy tail, bottom -->
  <path d="${swoosh(138, 58, 48, 116)}" fill="url(#navy)"/>

  <!-- right blue side of the G -->
  <path d="${swoosh(168, 78, -24, 78)}" fill="url(#blue)"/>

  <!-- G bar merging into the right side -->
  <rect x="236" y="229" width="184" height="60" rx="30" fill="url(#blue)"/>

  <!-- eye head -->
  <circle cx="246" cy="259" r="52" fill="url(#blue)"/>
  <circle cx="246" cy="259" r="30" fill="#06132a"/>
  <circle cx="246" cy="259" r="16" fill="url(#eyeglow)"/>
  <circle cx="246" cy="259" r="7" fill="#ffffff"/>
</svg>
`;

const out = "brand/notch-logo.svg";
mkdirSync(dirname(out), { recursive: true });
writeFileSync(out, svg);
console.log("wrote", out);
