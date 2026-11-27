// Draws the installer window's background, 660×400 pt, into $OUT/background@1x.png and @2x.png
// for render.sh: the app's dark surface (rune_theme_opencode's bg-base #161616, deepening to its
// edges), a faint pixel grid, a pixel arrow from the app (left) to Applications (right) in its
// border-base grey, chips under the icons' labels, and the caption in text-weak. Finder draws the icons and their labels on top,
// at layout.py's positions: (170, 178) and (490, 178), 128 pt.
import { Resvg } from "@resvg/resvg-js"
import { join } from "node:path"

const name = process.env.NAME!, font = process.env.FONT || "", out = process.env.OUT!
const W = 660, H = 400

/** The arrow on a 4 pt pixel grid, centred between the icons (the icon's own pixel style). */
const ARROW = [
  "........#...",
  "........##..",
  "........###.",
  "############",
  "........###.",
  "........##..",
  "........#...",
]
const cell = 4
const ax = W / 2 - (ARROW[0]!.length * cell) / 2, ay = 178 - (ARROW.length * cell) / 2
const arrow = ARROW.flatMap((row, y) =>
  [...row].map((c, x) => (c === "#" ? `<rect x="${ax + x * cell}" y="${ay + y * cell}" width="${cell}" height="${cell}"/>` : "")),
).join("")

// Finder draws the icons' labels in black over a background picture, whatever the appearance or
// the window's background colour, so each label sits on a mid-grey chip: black text reads on it
// (about 7:1), and white would too (about 3:1). Sized from the label, about 7.3 pt a character at
// 13 pt; the label's centre is 84 pt below its icon's.
const chip = (x: number, label: string) => {
  const w = Math.round(label.length * 7.3 + 20), h = 20
  return `<rect x="${x - w / 2}" y="${178 + 84 - h / 2}" width="${w}" height="${h}" rx="${h / 2}"/>`
}

// A dot every 24 pt, as the icon's 24-cell grid, barely there.
let dots = ""
for (let y = 12; y < H; y += 24) for (let x = 6; x < W; x += 24) dots += `<rect x="${x}" y="${y}" width="1" height="1"/>`

const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}">
  <defs><radialGradient id="bg" cx="50%" cy="45%" r="75%"><stop offset="0" stop-color="#1b1b1b"/><stop offset="1" stop-color="#101010"/></radialGradient></defs>
  <rect width="${W}" height="${H}" fill="url(#bg)"/>
  <g fill="#ffffff" fill-opacity="0.06" shape-rendering="crispEdges">${dots}</g>
  <g fill="#4d4c4a" shape-rendering="crispEdges">${arrow}</g>
  <g fill="#8c8c8c">${chip(170, name)}${chip(490, "Applications")}</g>
  <text x="${W / 2}" y="336" text-anchor="middle" font-family="Inter, Helvetica Neue, Helvetica, Arial" font-size="13" font-weight="500" fill="#707070">Drag ${name} to Applications</text>
</svg>`

for (const scale of [1, 2]) {
  const png = new Resvg(svg, {
    fitTo: { mode: "width", value: W * scale },
    font: { fontFiles: font ? [font] : [], loadSystemFonts: true, defaultFontFamily: font ? "Inter" : "Helvetica Neue" },
  }).render().asPng()
  await Bun.write(join(out, `background@${scale}x.png`), png)
}
