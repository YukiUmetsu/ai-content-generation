"""Storyboard sheets: one still per scene, grouped by chapter, with its time, its spoken lines and, for a scene whose picture is not
made yet, the picture's prompt. The creator reviews a whole episode from these in minutes instead of watching a 30-minute render.

The stills come from the cached render (dd.py render), so the storyboard render is not wasted: the final render reuses its parts and
only re-renders what the review changed. A still is taken when the scene's last card has landed (its last overlay + 20 frames).
"""
import json
import subprocess
import textwrap
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

from . import render as rendermod

FONT = "/System/Library/Fonts/ヒラギノ角ゴシック W6.ttc"
FONT_LIGHT = "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc"
TILE_W, TILE_H = 640, 360
COLS = 3
TEXT_H = 190
STILL_W, STILL_H = 1280, 720   # the review page shows each still large; the sheets scale them down


def scene_table(film):
    """[{id, start, frames, still, chapter, chapter_title, lines: [text], image_id}] in film order."""
    fps = film["fps"]["num"] / film["fps"]["den"]
    cues = (film.get("captions") or {}).get("cues", [])
    rows, t, chapter, title = [], 0, "0", "Intro"
    for s in film["scenes"]:
        c = s.get("content") or {}
        overlays = c.get("overlays", [])
        for o in overlays:
            if o.get("kind") == "chapter":
                chapter, title = str(o.get("number", chapter)), o.get("title", "").replace("⁠", "")
        # When the last card, or the last item of a list, has landed.
        last = max([max([o.get("at", 0)] + [i.get("at", 0) for i in o.get("items", []) if isinstance(i, dict)])
                    for o in overlays if o.get("kind") != "chapter"] + [0])
        still = min(s["durationFrames"] - 1, last + 20)
        said = [q["text"].replace("**", "").replace("\n", "") for q in cues if q["startFrame"] < t + s["durationFrames"] and q["endFrame"] > t]
        rows.append({"id": s["id"], "start": t, "frames": s["durationFrames"], "still": t + still, "chapter": chapter, "chapter_title": title,
                     "lines": said, "image_id": (c.get("image") or {}).get("id"), "label": c.get("label", ""), "fps": fps})
        t += s["durationFrames"]
    return rows


def clock(frames, fps):
    s = frames / fps
    return f"{int(s // 60)}:{s % 60:04.1f}"


def extract(mp4, frames, out_dir, fps=30.0, jobs=4):
    """PNGs of the given frame numbers: {frame: path}. Each is an accurate input seek to just before the frame's time, so the first
    frame at or after it is exactly that frame."""
    from concurrent.futures import ThreadPoolExecutor
    out_dir.mkdir(parents=True, exist_ok=True)

    def one(f):
        png = out_dir / f"f{f:06d}.jpg"
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-ss", f"{max(0.0, f / fps - 0.001):.4f}", "-i", str(mp4), "-frames:v", "1",
                        "-vf", f"scale={STILL_W}:{STILL_H}", "-q:v", "3", str(png)], check=True)
        return f, png
    with ThreadPoolExecutor(jobs) as ex:
        got = dict(ex.map(one, sorted(set(frames))))
    missing = [f for f, p in got.items() if not p.exists()]
    if missing:
        raise RuntimeError(f"storyboard: no still for frames {missing[:5]}")
    return got


def prompts_for(images_doc):
    """{image id: short prompt} for pictures with no pick yet."""
    out = {}
    for im in images_doc.get("images", []):
        if im.get("pick") is not None or im.get("from_library"):
            continue
        cap = im.get("caption") or im.get("prompt") or ""
        try:
            cap = json.loads(cap).get("high_level_description", cap)
        except (ValueError, AttributeError):
            pass
        out[im["id"]] = cap
    return out


def sheet(rows, stills, prompts, title, out_png):
    font, small, tiny = ImageFont.truetype(FONT, 26), ImageFont.truetype(FONT_LIGHT, 21), ImageFont.truetype(FONT_LIGHT, 18)
    n = len(rows)
    rows_n = (n + COLS - 1) // COLS
    pad = 24
    W = COLS * TILE_W + (COLS + 1) * pad
    H = 90 + rows_n * (TILE_H + TEXT_H + pad) + pad
    img = Image.new("RGB", (W, H), (24, 26, 40))
    d = ImageDraw.Draw(img)
    d.text((pad, 28), title, font=ImageFont.truetype(FONT, 34), fill=(240, 240, 250))
    for k, r in enumerate(rows):
        x = pad + (k % COLS) * (TILE_W + pad)
        y = 90 + (k // COLS) * (TILE_H + TEXT_H + pad)
        still = stills.get(r["still"])
        if still:
            with Image.open(still) as s:
                img.paste(s.convert("RGB").resize((TILE_W, TILE_H)), (x, y))
        else:
            d.rectangle([x, y, x + TILE_W, y + TILE_H], fill=(60, 60, 70))
        d.text((x, y + TILE_H + 8), f"{r['id']}  {clock(r['start'], r['fps'])}  ({r['frames'] / r['fps']:.1f} s)", font=font, fill=(255, 214, 102))
        text = " / ".join(r["lines"]) or r["label"]
        ty = y + TILE_H + 44
        for line in textwrap.wrap(text, 30)[:4]:
            d.text((x, ty), line, font=small, fill=(230, 230, 235))
            ty += 28
        if r["image_id"] in prompts:
            d.text((x, ty + 2), "絵はまだ：" + textwrap.shorten(prompts[r["image_id"]], 70), font=tiny, fill=(255, 140, 140))
    out_png.parent.mkdir(parents=True, exist_ok=True)
    img.save(out_png, quality=88)
    return out_png


def build(film_path, mp4, out_dir, images_doc=None):
    film = json.loads(Path(film_path).read_text())
    rows = scene_table(film)
    stills = extract(mp4, [r["still"] for r in rows], Path(out_dir) / "stills", film["fps"]["num"] / film["fps"]["den"])
    prompts = prompts_for(images_doc or {})
    sheets, by_chapter = [], {}
    for r in rows:
        by_chapter.setdefault(r["chapter"], []).append(r)
    for ch, rs in by_chapter.items():
        first = rs[0]
        title = f"{film.get('id', '')}  第{ch}部  {first['chapter_title']}  ·  {len(rs)} scenes  ·  {clock(first['start'], first['fps'])}–{clock(rs[-1]['start'] + rs[-1]['frames'], first['fps'])}"
        sheets.append(sheet(rs, stills, prompts, title, Path(out_dir) / f"ch{int(ch):02d}.jpg" if ch.isdigit() else Path(out_dir) / f"ch-{ch}.jpg"))
    return sheets


def cli(ep, kumiki, opts):
    film_path = Path(opts["film"]).resolve() if "film" in opts else ep.path("film")
    out = ep.review_dir / "storyboard"
    if "mp4" in opts:
        mp4 = Path(opts["mp4"]).resolve()
    else:
        cache = rendermod.Cache(ep.channel / ".render-cache")
        got = rendermod.render(film_path, ep.dir / "renders" / film_path.name.replace(".film.json", ""), cache, rendermod.Renderer(kumiki),
                               jobs=int(opts.get("jobs", 3)))
        mp4 = got["film"]
    images = ep.json("images", missing={})
    for p in build(film_path, mp4, out, images):
        print(p)
    print("Review the sheets, then: dd.py approve <ep> storyboard")
    return 0
