"""Per-take timing from the voiced takes, with numpy only (no ML model): duration, voiced runs and a mouth level per video frame.

    python3 tools/deepdive/audio_timing.py <episode dir>      writes <episode dir>/audio/timing.json

For every line in audio/lines.json:
- seconds: the take's length.
- voiced: [[start, end], ...] in seconds. A 20 ms window (10 ms hop) is voiced when its RMS is above -40 dBFS; gaps under 120 ms
  are bridged and runs under 40 ms are dropped.
- mouth: one whole number per video frame (30 fps, frame k covers [k/30, (k+1)/30) of the take), 0 (closed) to 15. It follows the
  RMS envelope (in dB) of the 400-1400 Hz band, where open vowels carry their first formant, so consonants and closed vowels dip
  and the mouth moves per syllable rather than staying open through a phrase. The envelope is smoothed with a fast attack (12 ms)
  and a slower release (50 ms), noise-gated (0 where the broadband RMS is under -46 dBFS), and scaled per speaker: the speaker's
  95th-percentile voiced band level reads 14, and 24 dB under it reads 0 (typical speech peaks land around 12-15).

The levels are the voice's loudness in that band, not phonemes. A whisper read-back is a separate, later check; nothing here depends on it.
"""
import hashlib
import json
import sys
import wave
from pathlib import Path

import numpy as np

FPS = 30
WIN_S, HOP_S = 0.020, 0.010
VOICED_DBFS = -40.0
BRIDGE_S = 0.120
MIN_RUN_S = 0.040
GATE_DBFS = -46.0
ATTACK_S, RELEASE_S = 0.012, 0.050
BAND_HZ = (400.0, 1400.0)
SPAN_DB = 24.0
REF_LEVEL = 14.0
CURVE = 1.5  # >1 keeps quiet consonants low, so the mouth closes between syllables


def read_wav(path):
    with wave.open(str(path)) as w:
        ch, width, rate, n = w.getnchannels(), w.getsampwidth(), w.getframerate(), w.getnframes()
        raw = w.readframes(n)
    if width != 2:
        raise SystemExit(f"{path}: only 16-bit PCM is supported (got {8 * width}-bit)")
    x = np.frombuffer(raw, dtype="<i2").astype(np.float64) / 32768.0
    if ch > 1:
        x = x.reshape(-1, ch).mean(axis=1)
    return x, rate


def rms_db(x, rate):
    """RMS in dBFS of 20 ms windows every 10 ms; window k is centred at k * HOP_S."""
    win, hop = int(round(WIN_S * rate)), int(round(HOP_S * rate))
    pad = np.concatenate([np.zeros(win // 2), x, np.zeros(win)])
    n = max(1, int(np.ceil(len(x) / hop)))
    c = np.concatenate([[0.0], np.cumsum(pad * pad)])
    starts = np.arange(n) * hop
    energy = (c[starts + win] - c[starts]) / win
    return 10 * np.log10(np.maximum(energy, 1e-12))


def band_db(x, rate):
    """Energy in dB of the BAND_HZ band, same windows as rms_db (Hann-windowed FFT)."""
    win, hop = int(round(WIN_S * rate)), int(round(HOP_S * rate))
    n = max(1, int(np.ceil(len(x) / hop)))
    pad = np.concatenate([np.zeros(win // 2), x, np.zeros(win)])
    w = np.hanning(win)
    freqs = np.fft.rfftfreq(win, 1 / rate)
    band = (freqs >= BAND_HZ[0]) & (freqs <= BAND_HZ[1])
    out = np.empty(n)
    for a in range(0, n, 4096):  # in blocks, to bound memory
        idx = np.arange(a, min(n, a + 4096))[:, None] * hop + np.arange(win)[None, :]
        spec = np.abs(np.fft.rfft(pad[idx] * w, axis=1)) ** 2
        out[a:a + len(idx)] = spec[:, band].sum(axis=1) * 2 / (win * (w ** 2).sum())
    return 10 * np.log10(np.maximum(out, 1e-12))


def voiced_runs(db, seconds):
    on = db > VOICED_DBFS
    runs, start = [], None
    for k, v in enumerate(on):
        t = k * HOP_S
        if v and start is None:
            start = t
        elif not v and start is not None:
            runs.append([start, t])
            start = None
    if start is not None:
        runs.append([start, len(on) * HOP_S])
    merged = []
    for r in runs:
        if merged and r[0] - merged[-1][1] < BRIDGE_S:
            merged[-1][1] = r[1]
        else:
            merged.append(r)
    return [[round(max(0.0, a), 3), round(min(seconds, b), 3)] for a, b in merged if b - a >= MIN_RUN_S]


def envelope(db, floor):
    """Attack/release smoothing of a dB envelope (one pole each way), floored at `floor`."""
    a_att = 1 - np.exp(-HOP_S / ATTACK_S)
    a_rel = 1 - np.exp(-HOP_S / RELEASE_S)
    out = np.empty_like(db)
    y = floor
    for k, v in enumerate(np.maximum(db, floor)):
        y += (a_att if v > y else a_rel) * (v - y)
        out[k] = y
    return out


def per_frame(env, seconds, reduce=np.mean, empty=-120.0):
    """The envelope reduced over each video frame."""
    frames = int(np.ceil(seconds * FPS - 1e-9))
    out = np.full(frames, empty)
    for f in range(frames):
        a, b = int(np.floor(f / FPS / HOP_S)), int(np.ceil((f + 1) / FPS / HOP_S))
        seg = env[a:min(b, len(env))]
        if len(seg):
            out[f] = reduce(seg)
    return out


def main():
    if len(sys.argv) < 2:
        raise SystemExit("usage: audio_timing.py <episode dir>")
    ep = Path(sys.argv[1])
    lines = json.loads((ep / "audio/lines.json").read_text())["lines"]
    takes = {}
    for line in lines:
        path = ep / line["take"]
        x, rate = read_wav(path)
        seconds = len(x) / rate
        db, bdb = rms_db(x, rate), band_db(x, rate)
        takes[line["id"]] = {"who": line["who"], "take": line["take"], "sha256": hashlib.sha256(path.read_bytes()).hexdigest(), "rate": rate,
                             "seconds": round(seconds, 4), "voiced": voiced_runs(db, seconds), "_db": db, "_bdb": bdb,
                             "_gate": per_frame(db, seconds, np.max) < GATE_DBFS}
    # Per speaker: the 95th percentile of the voiced windows' band dB is the reference that maps to REF_LEVEL.
    refs = {}
    for who in sorted({t["who"] for t in takes.values()}):
        voiced = np.concatenate([t["_bdb"][t["_db"] > VOICED_DBFS] for t in takes.values() if t["who"] == who])
        refs[who] = float(np.percentile(voiced, 95))
    peaks = {}
    for t in takes.values():
        ref = refs[t["who"]]
        lo = ref - SPAN_DB
        frames = per_frame(envelope(t.pop("_bdb"), lo), t["seconds"])
        norm = np.clip((frames - lo) / SPAN_DB, 0, None) ** CURVE * REF_LEVEL
        norm[t.pop("_gate")] = 0
        t["mouth"] = [int(v) for v in np.clip(np.round(norm), 0, 15)]
        t.pop("_db")
        peaks.setdefault(t["who"], []).append(np.percentile(t["mouth"], 95) if t["mouth"] else 0)
    out = {
        "schemaVersion": 1,
        "made": "tools/audio_timing.py (numpy RMS envelope; no ML model)",
        "fps": FPS,
        "params": {"windowMs": WIN_S * 1000, "hopMs": HOP_S * 1000, "voicedDbfs": VOICED_DBFS, "bridgeMs": BRIDGE_S * 1000, "minRunMs": MIN_RUN_S * 1000,
                   "gateDbfs": GATE_DBFS, "bandHz": list(BAND_HZ), "spanDb": SPAN_DB, "attackMs": ATTACK_S * 1000, "releaseMs": RELEASE_S * 1000, "refLevel": REF_LEVEL, "curve": CURVE},
        "speakers": {who: {"p95VoicedBandDbfs": round(ref, 2), "medianTakeP95Level": float(np.median(peaks[who]))} for who, ref in refs.items()},
        "takes": takes,
    }
    (ep / "audio/timing.json").write_text(json.dumps(out, ensure_ascii=False, separators=(",", ":")) + "\n")
    total = sum(t["seconds"] for t in takes.values())
    print(f"wrote audio/timing.json: {len(takes)} takes, {total:.1f} s of takes; speakers " +
          ", ".join(f"{w} ref {r:.1f} dBFS, median take p95 level {np.median(peaks[w]):.1f}" for w, r in refs.items()))


if __name__ == "__main__":
    main()
