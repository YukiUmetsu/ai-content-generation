"""A short review clip of only what changed between two builds of a film.

ep1's fix rounds (A3-A7) were each checked by watching the whole 30-minute film again. This finds the scenes that differ (matched by
content, so a scene that only moved in time is not a change), renders them through the part cache, and joins them with 1 s either
side and a label (scene id and film time) into review/changes-<old>-<new>.mp4, with the film's own sound.
"""
import hashlib
import json
import shutil
import subprocess
import tempfile
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

from . import render as rendermod
from .storyboard import FONT, clock

HANDLE = 30   # frames shown before and after a changed scene


def signatures(film, film_dir, hasher):
    """[(scene id, start, frames, signature)]: a scene's JSON, its caption cues and caption style (speakers' away ranges, relative)
    and the bytes of the files it shows."""
    out, t = [], 0
    caps = film.get("captions") or {}
    for s in film["scenes"]:
        n = s["durationFrames"]
        # Only what is on screen during the scene: a range just outside it belongs to its neighbour (the clip shows 1 s handles).
        cues = rendermod.windowed(caps.get("cues", []), t, n, margin=0)
        style = rendermod.windowed(caps.get("style", {}), t, n, margin=0)
        doc = {"scene": s, "cues": cues, "style": style, "assets": rendermod.asset_hashes([s, cues, style], film_dir, hasher)}
        out.append((s["id"], t, n, hashlib.sha256(rendermod.canon(doc).encode()).hexdigest()))
        t += n
    return out


def film_wide(film):
    """What every scene is drawn with: the film but its scenes, cues, speakers' ranges and sound."""
    caps = dict(film.get("captions") or {})
    caps.pop("cues", None)
    caps["style"] = {k: v for k, v in (caps.get("style") or {}).items() if k != "speakers"}
    speakers = [{k: v for k, v in sp.items() if k != "away"} for sp in (film.get("captions") or {}).get("style", {}).get("speakers", [])]
    return {**{k: v for k, v in film.items() if k not in ("scenes", "captions", "audio")}, "captions": caps, "speakers": speakers}


def diff(old, new, old_dir, new_dir, hasher):
    """(changed scenes in the new film [(id, start, frames)], scenes only in the old film [(id, start, frames)]). A scene that now
    follows another than before (a scene before it was removed or moved) counts as changed: its join is new."""
    a, b = signatures(old, old_dir, hasher), signatures(new, new_dir, hasher)
    new_sigs = {s for *_, s in b}
    old_at = {}
    for k, (*_, sig) in enumerate(a):
        old_at.setdefault(sig, k)
    changed = []
    for j, (i, t, n, sig) in enumerate(b):
        here = old_at.get(sig)
        before = old_at.get(b[j - 1][3]) if j else -1
        if here is None or (before is not None and here != before + 1):
            changed.append((i, t, n))
    gone = [(i, t, n) for i, t, n, s in a if s not in new_sigs and i not in {c[0] for c in changed}]
    return changed, gone


def windows(changed, total, gap=60):
    """Merge changed scenes that are close into windows [(start, end, [ids])], each with HANDLE frames either side."""
    out = []
    for i, t, n in sorted(changed, key=lambda c: c[1]):
        a, b = max(0, t - HANDLE), min(total, t + n + HANDLE)
        if out and a <= out[-1][1] + gap:
            out[-1] = (out[-1][0], max(out[-1][1], b), out[-1][2] + [i])
        else:
            out.append((a, b, [i]))
    return out


def label_png(text, path, width=1920):
    font = ImageFont.truetype(FONT, 34)
    img = Image.new("RGBA", (width, 64), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    w = d.textlength(text, font=font)
    d.rounded_rectangle([20, 8, 20 + w + 32, 58], 10, fill=(20, 20, 30, 210))
    d.text((36, 12), text, font=font, fill=(255, 214, 102, 255))
    img.save(path)
    return path


def build_clip(film_path, wins, cache, renderer, out_mp4, fps, log=print):
    film_path, out_mp4 = Path(film_path), Path(out_mp4)
    work = Path(tempfile.mkdtemp(dir=out_mp4.parent, prefix=".changes-"))
    clips = []
    for k, (a, b, ids) in enumerate(wins):
        got = rendermod.render(film_path, work / f"w{k}", cache, renderer, frame_range=(a, b), log=log)
        part_start = got["plan"][0][2]
        lab = label_png(f"{', '.join(ids)}  ·  {clock(a + HANDLE if a else a, fps)}  ({k + 1}/{len(wins)})", work / f"l{k}.png")
        clip = work / f"c{k}.mp4"
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-ss", f"{(a - part_start) / fps:.4f}", "-t", f"{(b - a) / fps:.4f}", "-i", str(got["film"]),
                        "-i", str(lab), "-filter_complex", "[0:v][1:v]overlay=0:24[v]", "-map", "[v]", "-map", "0:a",
                        "-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-pix_fmt", "yuv420p", "-r", str(fps),
                        "-c:a", "aac", "-b:a", "192k", "-ar", "48000", str(clip)], check=True)
        clips.append(clip)
    lst = work / "list.txt"
    lst.write_text("".join(f"file '{c}'\n" for c in clips))
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "concat", "-safe", "0", "-i", str(lst), "-c", "copy", "-movflags", "+faststart", str(out_mp4)], check=True)
    shutil.rmtree(work, ignore_errors=True)
    return out_mp4


def cli(ep, kumiki, old_path, new_path, opts):
    old_path, new_path = Path(old_path).resolve(), Path(new_path).resolve()
    old, new = json.loads(old_path.read_text()), json.loads(new_path.read_text())
    fps = new["fps"]["num"] / new["fps"]["den"]
    cache = rendermod.Cache(ep.channel / ".render-cache")
    hasher = rendermod.Hasher(cache.root / "hashes.json")
    changed, gone = diff(old, new, old_path.parent, new_path.parent, hasher)
    hasher.save()
    if rendermod.canon(film_wide(old)) != rendermod.canon(film_wide(new)):
        print("note: film-wide settings changed (theme, font, stamps, caption style or speakers): every scene can look different, "
              "so check the storyboard too")
    for i, t, n in changed:
        print(f"changed  {i:8} {clock(t, fps):>8}  {n / fps:5.1f} s")
    for i, t, n in gone:
        print(f"removed  {i:8} (was at {clock(t, fps)})")
    if not changed:
        print("no scene changed")
        return 0
    total = sum(s["durationFrames"] for s in new["scenes"])
    wins = windows(changed, total)
    ep.review_dir.mkdir(parents=True, exist_ok=True)
    out = ep.review_dir / f"changes-{old_path.stem.replace('.film', '')}-{new_path.stem.replace('.film', '')}.mp4"
    build_clip(new_path, wins, cache, rendermod.Renderer(kumiki), out, fps)
    secs = sum(b - a for a, b, _ in wins) / fps
    print(f"{out}  ({len(changed)} scenes in {len(wins)} clips, {secs:.0f} s instead of {total / fps / 60:.0f} min)")
    return 0
