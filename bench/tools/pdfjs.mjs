// pdf.js (Firefox's PDF engine) timings under Node for the comparison in docs/benchmarks.md, with
// @napi-rs/canvas standing in for Firefox's canvas. One JSON line on stdout.
//   node pdfjs.mjs open FILE [PAGE]           open, first page drawn at 2x
//   node pdfjs.mjs search FILE QUERY [FROM]   text of every page, as pdf.js's find bar extracts it
// PDFJS_DIST: the pdfjs-dist package directory (bench/tools/setup-pdfjs.sh).
import { readFileSync } from "node:fs";
import { performance } from "node:perf_hooks";
import { createRequire } from "node:module";

const dist = process.env.PDFJS_DIST;
const pdfjs = await import(dist + "/legacy/build/pdf.mjs");
const req = createRequire(dist + "/package.json");
const { createCanvas } = req("@napi-rs/canvas");
const [mode, file, arg, arg2] = process.argv.slice(2);
const t0 = performance.now();
const doc = await pdfjs.getDocument({ data: new Uint8Array(readFileSync(file)), disableFontFace: true, verbosity: 0,
  standardFontDataUrl: dist + "/standard_fonts/", cMapUrl: dist + "/cmaps/", cMapPacked: true }).promise;
const openMs = performance.now() - t0;
const mem = () => process.memoryUsage().rss / 1048576;
if (mode === "open") {
  const t = performance.now();
  const page = await doc.getPage(Number(arg || 1));
  const vp = page.getViewport({ scale: 2 });
  const canvas = createCanvas(Math.ceil(vp.width), Math.ceil(vp.height));
  await page.render({ canvasContext: canvas.getContext("2d"), viewport: vp }).promise;
  console.log(JSON.stringify({ engine: "pdfjs", open_ms: openMs, pages: doc.numPages, first_page_2x_ms: performance.now() - t, rss_mb: mem() }));
} else if (mode === "search") {
  const q = arg.toLowerCase();
  const from = Math.max(1, Number(arg2 || 1));
  let t = performance.now(), first = null, near = null, hits = 0;
  for (let p = 1; p <= doc.numPages; p++) {
    const tc = await (await doc.getPage(p)).getTextContent();
    const text = tc.items.map((i) => i.str).join(" ").toLowerCase();
    let k = text.indexOf(q);
    if (k >= 0 && first === null) first = performance.now() - t;
    if (k >= 0 && p >= from && near === null) near = performance.now() - t;
    while (k >= 0) { hits++; k = text.indexOf(q, k + q.length); }
  }
  console.log(JSON.stringify({ engine: "pdfjs", open_ms: openMs, pages: doc.numPages, ms: performance.now() - t, first_hit_ms: first, first_hit_from_ms: near, hits, rss_mb: mem() }));
}
