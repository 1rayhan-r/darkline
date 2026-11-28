# Flicker check of a mac-window-record recording: converts the raw frames to PNGs, then flags
# frames where the page area's sharpness or ink dips below 60% of the median of the frames
# around it (a page shown blank or at preview resolution for a few frames). Lasting changes (a
# dialog, the new state) aren't flagged; a dialog's fade can be (look at the frame). Keeps only
# the flagged frames. Usage: flicker-check.py DIR [crop x0,y0,x1,y1 in pixels]
import glob, os, re, statistics, sys
from PIL import Image, ImageFilter, ImageStat
d = sys.argv[1]
for f in sorted(glob.glob(os.path.join(d, "*.bgra"))):
    m = re.search(r"(f\d+-[0-9.]+)-(\d+)x(\d+)\.bgra$", f)
    w, h = int(m.group(2)), int(m.group(3))
    data = open(f, "rb").read()
    os.remove(f)
    # A frame still being written when the recorder exited (ScreenCaptureKit can deliver one after
    # the capture stops): not a frame of the run.
    if len(data) < w * h * 4:
        continue
    Image.frombytes("RGBA", (w, h), data, "raw", "BGRA").convert("RGB").save(os.path.join(d, m.group(1) + ".png"))
crop = tuple(int(v) for v in sys.argv[2].split(",")) if len(sys.argv) > 2 else (20, 140, 1160, 850)
rows = []
for f in sorted(glob.glob(os.path.join(d, "f*.png"))):
    ms = float(re.search(r"f\d+-([0-9.]+)\.png", f).group(1))
    im = Image.open(f).convert("L").crop(crop)
    h = im.histogram()
    rows.append((ms, sum(h[:160]) / (im.width * im.height), ImageStat.Stat(im.filter(ImageFilter.FIND_EDGES)).mean[0], f))
flagged = []
for i, (ms, ink, sh, f) in enumerate(rows):
    near = rows[max(0, i - 8):i] + rows[i + 1:i + 9]
    if len(near) < 6 or ms < 500:
        continue
    mi, msh = statistics.median(r[1] for r in near), statistics.median(r[2] for r in near)
    if (mi > 0.005 and ink < 0.6 * mi) or (msh > 0.5 and sh < 0.6 * msh):
        flagged.append((ms, f, f"ink {ink:.4f} (around {mi:.4f}), sharpness {sh:.2f} (around {msh:.2f})"))
keep = {f for _, f, _ in flagged}
for _, _, _, f in rows:
    if f not in keep:
        os.remove(f)
print(f"{len(rows)} frames, {len(flagged)} flagged")
for ms, f, why in flagged:
    print(f"  {ms:.0f} ms {os.path.basename(f)}: {why}")
sys.exit(1 if flagged else 0)
