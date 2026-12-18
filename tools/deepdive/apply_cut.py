"""Applies a runtime cut (cut-*.json) to the voiced lines: leaves out the cut lines and writes trimmed copies of the kept takes.

    python3 tools/deepdive/apply_cut.py <cut file, relative to the episode> <episode dir>

Run it after voice.mjs (which writes audio/lines.json with every script line) and before tools/deepdive/audio_timing.py.
- Cut lines are removed from audio/lines.json. The script and the takes stay, so a cut can be undone by rerunning voice.mjs.
- A trim keeps the take's file and writes a copy beside it, <take>.trim-<hash>.wav; the line then points at the copy and keeps the
  original as untrimmedTake. "from"/"to" keep a range, "drop" removes ranges inside it. Every cut point must sit in silence:
  the 20 ms RMS around it under -40 dBFS (the voiced threshold of audio_timing.py), or the tool stops.
- "pause": [[t, seconds], ...] adds silence at t, for a breath the voice did not take (A3 review: 「アンソロピックは、11月」 ran は into
  11月). t is the dip between two words, so it only has to be quiet, not silent: the 20 ms RMS under -25 dBFS.
- Each edge gets a 12 ms fade, so no edge clicks even in room tone.
- A trimmed line's new subtitle is written to lines.json; its caption chunks stay in the cut file, where the film builder reads them.
"""
import hashlib
import json
import sys
import wave
from pathlib import Path

import numpy as np

SILENT_DBFS = -40.0
DIP_DBFS = -25.0
PROBE_S = 0.010
FADE_S = 0.012


def read(path):
    with wave.open(str(path)) as w:
        params = w.getparams()
        raw = w.readframes(params.nframes)
    if params.sampwidth != 2:
        raise SystemExit(f"{path}: only 16-bit PCM is supported")
    x = np.frombuffer(raw, dtype="<i2").reshape(-1, params.nchannels).astype(np.float64) / 32768.0
    return x, params


def silent_at(x, rate, t):
    a, b = max(0, int((t - PROBE_S) * rate)), min(len(x), int((t + PROBE_S) * rate))
    seg = x[a:b].mean(axis=1)
    db = 10 * np.log10(max(np.mean(seg * seg), 1e-12)) if len(seg) else -120.0
    return db, db < SILENT_DBFS


def fade(seg, rate, head, tail):
    n = min(int(FADE_S * rate), len(seg) // 2)
    ramp = np.linspace(0.0, 1.0, n)[:, None]
    seg = seg.copy()
    if head and n:
        seg[:n] *= ramp
    if tail and n:
        seg[-n:] *= ramp[::-1]
    return seg


def main():
    if len(sys.argv) < 3:
        raise SystemExit(__doc__)
    ep = Path(sys.argv[2])
    cut_path = ep / sys.argv[1]
    cut = json.loads(cut_path.read_text())
    doc = json.loads((ep / "audio/lines.json").read_text())
    if doc.get("cut"):
        raise SystemExit(f"audio/lines.json already has cut {doc['cut']}: rerun voice.mjs first (it rewrites every line)")
    lines = doc["lines"]
    ids = {l["id"] for l in lines}
    unknown = [i for i in list(cut["cut"]) + list(cut.get("trims", {})) if i not in ids]
    if unknown:
        raise SystemExit(f"{cut_path.name}: unknown line ids {unknown}")
    both = set(cut["cut"]) & set(cut.get("trims", {}))
    if both:
        raise SystemExit(f"{cut_path.name}: lines both cut and trimmed {sorted(both)}")

    kept, trimmed = [], 0
    for line in lines:
        if line["id"] in cut["cut"]:
            continue
        spec = cut.get("trims", {}).get(line["id"])
        if spec:
            src = ep / line["take"]
            x, p = read(src)
            rate, total = p.framerate, len(x) / p.framerate
            a, b = spec.get("from", 0.0), spec.get("to", total)
            drops = spec.get("drop", [])
            pauses = spec.get("pause", [])
            for t, sec in pauses:
                db, _ = silent_at(x, rate, t)
                if not (a < t < b) or db >= DIP_DBFS or not 0 < sec <= 1.5 or any(d0 <= t <= d1 for d0, d1 in drops):
                    raise SystemExit(f"{line['id']}: pause at {t:.3f} s needs a dip under {DIP_DBFS} dBFS inside the kept range, outside every drop, and 0-1.5 s ({db:.1f} dBFS)")
            points = ([a] if "from" in spec else []) + ([b] if "to" in spec else []) + [t for d in drops for t in d]
            for t in points:
                db, ok = silent_at(x, rate, t)
                if not (0 < t < total) or not ok:
                    raise SystemExit(f"{line['id']}: cut point {t:.3f} s is not in a pause ({db:.1f} dBFS; take {total:.3f} s)")
            keep, t0 = [], a
            for d0, d1 in sorted(drops):
                if not (a < d0 < d1 < b):
                    raise SystemExit(f"{line['id']}: drop {d0}-{d1} is outside the kept range {a}-{b}")
                keep.append((t0, d0))
                t0 = d1
            keep.append((t0, b))
            # A pause splits the kept range it falls in; its silence goes between the two halves.
            for t, _ in sorted(pauses):
                k = next(i for i, (s, e) in enumerate(keep) if s < t < e)
                keep[k:k + 1] = [(keep[k][0], t), (t, keep[k][1])]
            gap = {t: sec for t, sec in pauses}
            parts = []
            for k, (s, e) in enumerate(keep):
                parts.append(fade(x[int(s * rate):int(e * rate)], rate, head=(k > 0 or "from" in spec), tail=(k < len(keep) - 1 or "to" in spec)))
                if e in gap:
                    parts.append(np.zeros((int(round(gap[e] * rate)), x.shape[1])))
            y = np.concatenate(parts)
            spec_key = {"take": line["take"], "from": spec.get("from"), "to": spec.get("to"), "drop": drops}
            if pauses:
                spec_key["pause"] = pauses
            key = json.dumps(spec_key, sort_keys=True)
            out = src.with_name(f"{src.stem}.trim-{hashlib.sha256(key.encode()).hexdigest()[:8]}.wav")
            pcm = np.clip(np.round(y * 32768.0), -32768, 32767).astype("<i2")
            with wave.open(str(out), "wb") as w:
                w.setnchannels(p.nchannels)
                w.setsampwidth(2)
                w.setframerate(rate)
                w.writeframes(pcm.tobytes())
            line = dict(line, untrimmedTake=line["take"], take=str(out.relative_to(ep)),
                        trim={k: spec[k] for k in ("from", "to", "drop", "pause") if k in spec}, subtitle=spec.get("subtitle", line["subtitle"]))
            trimmed += 1
            print(f"trim {line['id']}: {total:.2f} s -> {len(y) / rate:.2f} s ({spec.get('why', '')})")
        kept.append(line)
    doc = {"model": doc["model"], "cut": cut_path.name, "lines": kept}
    (ep / "audio/lines.json").write_text(json.dumps(doc, ensure_ascii=False, indent=2) + "\n")
    print(f"cut {cut['name']}: {len(lines)} lines -> {len(kept)} ({len(lines) - len(kept)} cut, {trimmed} trimmed)")


if __name__ == "__main__":
    main()
