"""The app's sounds from the felt-marimba take (apps/desktop/assets/sounds/source; its README says
where it came from): the page-added note, and the agent's rising and falling pair, the same note
resampled to a major third, as a sampler plays it. Each is trimmed to the strike with a 10 ms soft
fade-in, warmed and softened (highpass 70 Hz, +1.5 dB at 220 Hz, -4 dB at 4 kHz, -1.5 dB at
2.8 kHz, lowpass 7 kHz), lightly glued (2:1), given a tiny room of early reflections and a smooth
tail ending in silence, and matched at -27 LUFS (peaks well under -12 dBFS).
scripts/sounds.sh runs it (with numpy, scipy and pyloudnorm) and makes each platform's files.
    sounds.py SOURCE.mp3 OUT_DIR    # writes page-added.wav, agent-take.wav, agent-release.wav (48 kHz)
"""
import os, subprocess, sys
from fractions import Fraction
import numpy as np
import pyloudnorm
from scipy import signal

SR = 48000
LUFS, CEILING = -27.0, -12.0
# The mallet's contact noise, skipped: the note swells in after it.
SKIP = 0.012
FADE_IN = 0.010
# Lengths and where each tail starts, in seconds; the pair's second note comes GAP after the first.
PAGE, PAGE_TAIL = 0.32, 0.13
PAIR, PAIR_TAIL, GAP = 0.40, 0.20, 0.10
THIRD = 1.25


def load(path):
    raw = subprocess.run(["ffmpeg", "-v", "error", "-i", path, "-ac", "1", "-ar", str(SR), "-f", "f32le", "-"], capture_output=True, check=True).stdout
    return np.frombuffer(raw, dtype=np.float32).astype(np.float64)


def biquad(kind, f0, q=0.707, gain=0.0):
    """RBJ cookbook filters."""
    a_ = 10 ** (gain / 40)
    w = 2 * np.pi * f0 / SR
    alpha, c = np.sin(w) / (2 * q), np.cos(w)
    if kind == "lp":
        b, a = [(1 - c) / 2, 1 - c, (1 - c) / 2], [1 + alpha, -2 * c, 1 - alpha]
    elif kind == "hp":
        b, a = [(1 + c) / 2, -(1 + c), (1 + c) / 2], [1 + alpha, -2 * c, 1 - alpha]
    elif kind == "peak":
        b, a = [1 + alpha * a_, -2 * c, 1 - alpha * a_], [1 + alpha / a_, -2 * c, 1 - alpha / a_]
    else:  # low shelf
        s = 2 * np.sqrt(a_) * alpha
        b = [a_ * ((a_ + 1) - (a_ - 1) * c + s), 2 * a_ * ((a_ - 1) - (a_ + 1) * c), a_ * ((a_ + 1) - (a_ - 1) * c - s)]
        a = [(a_ + 1) + (a_ - 1) * c + s, -2 * ((a_ - 1) + (a_ + 1) * c), (a_ + 1) + (a_ - 1) * c - s]
    return np.array(b) / a[0], np.array(a) / a[0]


def warm(x):
    for f in [("hp", 70, 0.7), ("shelf", 220, 0.8, 1.5), ("peak", 4000, 0.7, -4.0), ("peak", 2800, 1.2, -1.5), ("lp", 7000, 0.6)]:
        b, a = biquad(*f)
        x = signal.lfilter(b, a, x)
    return x


def strike(x):
    """From 2 ms before the strike (-40 dB under the peak), past the mallet's contact."""
    i = int(np.argmax(np.abs(x) > np.abs(x).max() * 0.01))
    return x[max(0, i - int(0.002 * SR)) + int(SKIP * SR):]


def glue(x):
    """2:1 above 20 dB under the peak, 5 ms attack, 80 ms release."""
    peak = np.abs(x).max()
    y = x / peak
    att, rel = np.exp(-1 / (0.005 * SR)), np.exp(-1 / (0.08 * SR))
    env, v = np.zeros_like(y), 0.0
    for i, s in enumerate(y * y):
        v = att * v + (1 - att) * s if s > v else rel * v + (1 - rel) * s
        env[i] = v
    over = np.maximum(10 * np.log10(env + 1e-12) + 20, 0)
    return y * 10 ** (-over * 0.5 / 20) * peak


def room(x):
    """A few early reflections and 12 ms of soft diffuse tail."""
    ir = np.zeros(int(0.06 * SR))
    ir[0] = 1
    for ms, d in [(7.3, -21), (11.9, -23), (17.1, -26), (23.5, -29), (31.0, -32)]:
        ir[int(ms / 1000 * SR)] += 10 ** (d / 20)
    n = len(ir)
    tail = np.random.default_rng(7).standard_normal(n) * np.exp(-np.arange(n) / (0.012 * SR)) * 10 ** (-38 / 20)
    ir += signal.lfilter(*biquad("lp", 3000, 0.7), tail)
    return signal.fftconvolve(x, ir)[: len(x)]


def fade_in(x):
    n = int(FADE_IN * SR)
    x[:n] *= 0.5 - 0.5 * np.cos(np.linspace(0, np.pi, n))
    return x


def shape(x, length, tail):
    """Cut to length with the soft fade-in and an exponential tail to silence."""
    n = int(length * SR)
    x = fade_in(np.pad(x, (0, max(0, n - len(x))))[:n])
    s = int(tail * SR)
    t = np.linspace(0, 1, n - s)
    x[s:] *= np.exp(-4.0 * t) * (0.5 + 0.5 * np.cos(np.pi * t))
    return x


def pitch(x, ratio):
    r = Fraction(ratio).limit_denominator(16)
    return signal.resample_poly(x, r.denominator, r.numerator)


def pair(note, lo, hi):
    """Two strikes GAP apart; the first dies away under the second, as a damped bar would."""
    gap, k = int(GAP * SR), int(0.16 * SR)
    a, b = pitch(note, lo).copy(), fade_in(pitch(note, hi).copy())
    a = np.pad(a, (0, max(0, gap + k - len(a))))[: gap + k]
    a[gap:] *= 0.5 + 0.5 * np.cos(np.linspace(0, np.pi, k))
    y = np.zeros(gap + len(b))
    y[: len(a)] += a
    y[gap:] += b * 0.92
    return shape(y, PAIR, PAIR_TAIL)


meter = pyloudnorm.Meter(SR, block_size=0.1)


def level(x):
    y = x * 10 ** ((LUFS - meter.integrated_loudness(np.pad(x, (0, int(0.2 * SR))))) / 20)
    peak = 20 * np.log10(np.abs(y).max())
    return y * 10 ** (min(0, CEILING - peak) / 20)


def write(path, x):
    pcm = np.clip(x * 32767, -32768, 32767).astype("<i2").tobytes()
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "s16le", "-ar", str(SR), "-ac", "1", "-i", "-", "-c:a", "pcm_s16le", "-fflags", "+bitexact", "-flags:a", "+bitexact", "-map_metadata", "-1", path], input=pcm, check=True)


source, out = sys.argv[1], sys.argv[2]
note = room(glue(warm(strike(load(source)))))
write(os.path.join(out, "page-added.wav"), level(shape(note.copy(), PAGE, PAGE_TAIL)))
write(os.path.join(out, "agent-take.wav"), level(pair(note, 1.0, THIRD)))
write(os.path.join(out, "agent-release.wav"), level(pair(note, THIRD, 1.0)))
