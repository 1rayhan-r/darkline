// Regenerates the app icon's files from the SVGs beside this script: png/icon-<N>.png (Linux's
// hicolor icons and window icon), icon.icns (with macOS's iconutil) and icon.ico (Windows: the
// executable and the installer). icon.svg is the master; an icon-<N>.svg is drawn for N px and
// wins over it at that size (pixel art needs its own drawing per size). Every build takes its
// icon from these files. On a Mac: bun install && bun run generate.ts, then commit what changed.
import { Resvg } from "@resvg/resvg-js"
import { existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"

const dir = import.meta.dirname
const SIZES = [16, 20, 24, 32, 36, 48, 64, 128, 256, 512, 1024]

/** The SVG drawn for size px: icon-<size>.svg where there is one, else the master, icon.svg. */
const source = (size: number) => {
  const own = join(dir, `icon-${size}.svg`)
  return existsSync(own) ? own : join(dir, "icon.svg")
}
const png = new Map<number, Uint8Array>()
mkdirSync(join(dir, "png"), { recursive: true })
for (const size of SIZES) {
  const svg = await Bun.file(source(size)).text()
  png.set(size, new Resvg(svg, { fitTo: { mode: "width", value: size } }).render().asPng())
  await Bun.write(join(dir, "png", `icon-${size}.png`), png.get(size)!)
}

// macOS: 16 to 512 px at 1x and 2x, as iconutil names them (Deadbolt's and Knife's .icns).
const scratch = mkdtempSync(join(tmpdir(), "icon-"))
const set = join(scratch, "icon.iconset")
mkdirSync(set)
for (const size of [16, 32, 128, 256, 512]) {
  await Bun.write(join(set, `icon_${size}x${size}.png`), png.get(size)!)
  await Bun.write(join(set, `icon_${size}x${size}@2x.png`), png.get(size * 2)!)
}
const iconutil = Bun.spawnSync(["/usr/bin/iconutil", "-c", "icns", set, "-o", join(dir, "icon.icns")], { stderr: "pipe" })
rmSync(scratch, { recursive: true })
if (iconutil.exitCode !== 0) throw new Error(`iconutil (macOS) could not make icon.icns: ${iconutil.stderr}`)

// Windows: 16 to 256 px, each a PNG, which Windows Vista and later read in an .ico. 20, 24 and 36
// are small icons and the taskbar at 125, 100 and 150 %, 48 the taskbar at 200 %: drawn for
// those sizes, Windows doesn't shrink the 32 or 64 (soft, for pixel art).
const sizes = [16, 20, 24, 32, 36, 48, 64, 128, 256]
const header = new DataView(new ArrayBuffer(6 + 16 * sizes.length))
header.setUint16(2, 1, true)
header.setUint16(4, sizes.length, true)
let offset = header.byteLength
sizes.forEach((size, i) => {
  const at = 6 + 16 * i, bytes = png.get(size)!
  header.setUint8(at, size % 256)
  header.setUint8(at + 1, size % 256)
  header.setUint16(at + 4, 1, true)
  header.setUint16(at + 6, 32, true)
  header.setUint32(at + 8, bytes.length, true)
  header.setUint32(at + 12, offset, true)
  offset += bytes.length
})
await Bun.write(join(dir, "icon.ico"), new Blob([header.buffer, ...sizes.map(size => png.get(size)!)]))
console.log(`Regenerated png/, icon.icns and icon.ico from ${SIZES.map(source).filter((f, i, all) => all.indexOf(f) === i).length} SVGs.`)
