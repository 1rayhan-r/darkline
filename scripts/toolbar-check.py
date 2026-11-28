# Page ink over the toolbar: in a recording of the app's window (scripts/toolbar-check.sh; frames
# at 1x points), the band between the
# tab bar and the pages (dark UI) must not fill with page-white. Baseline: the last frame before
# BASE_MS (after launch, before the script's first scroll). A frame is flagged when the share of
# near-white pixels (>= 235) in the band grows by more than 1% of the band over the baseline (the
# page number's digits change far less).
# Usage: toolbar-check.py DIR [BASE_MS, default 1500] [y0,y1 in points, default 46,82]
import glob, os, re, sys
from PIL import Image
d = sys.argv[1]
base_ms = float(sys.argv[2]) if len(sys.argv) > 2 else 1500.0
y0, y1 = (int(v) for v in (sys.argv[3] if len(sys.argv) > 3 else "46,82").split(","))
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
fr = [(float(re.search(r"f\d+-([0-9.]+)\.png", f).group(1)), f) for f in sorted(glob.glob(os.path.join(d, "f*.png")))]
def white(f):
    im = Image.open(f).convert("L")
    b = im.crop((0, y0, im.width, y1))
    return sum(b.histogram()[235:]) / (b.width * b.height)
before = [f for ms, f in fr if ms < base_ms]
if not before:
    sys.exit("no frame before the baseline time")
w0 = white(before[-1])
bad = [(ms, white(f) - w0, os.path.basename(f)) for ms, f in fr if ms >= base_ms]
bad = [b for b in bad if b[1] > 0.01]
print(f"{len(fr)} frames, {len(bad)} with page ink over the toolbar" + (f" (first at {bad[0][0]:.0f} ms: +{bad[0][1]:.1%} of the band page-white, {bad[0][2]})" if bad else ""))
sys.exit(1 if bad else 0)
