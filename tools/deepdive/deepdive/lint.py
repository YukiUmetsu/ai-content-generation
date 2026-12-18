"""Checks a built film before anything is rendered, for the problems the creator has already sent back once.

Every rule names the ep1 review it comes from. A finding is {rule, severity, scene, at, text, fix}; `at` is film time in seconds.

  board-contrast   board text over the picture is hard to read (A7: dark marker ink on the café's night window)
  image-text       a scene picture has readable text in it (channel rule: pictures carry no text)
  fish-reading     a number + counter whose reading Fish gets wrong (draft 1: 3月 read さんつき; A2: 4章 read ししょう)
  acronym          an acronym's first use does not say what it stands for in English and Japanese (draft 1: METR)
  overlay-on-cast  a card covers a character standing in the shot (A3: keep overlays off characters)
  still-stretch    no new visual event for longer than house-rules.json stillSeconds (creator: no stale seconds)
  caption-width    a screenshot caption or quote line wider than its card (ep2 review 2: captions one line)
  vague-word, reading, letter, times-decimal, wawa, particle, spoken-date, filler: the text rules in checks.py, on lines.json
  kumiki-*         Kumiki film:check problems, when a renderer is given
"""
import json
import re
import subprocess
from pathlib import Path


from . import imaging

BOARD_INK = "#2a1d18"   # Kumiki's default boardInk (manga-scene.ts) for tone "marker"
CHALK_INK = "#f6f3ea"   # tone "chalk" (manga-scene-react.tsx)
CONTRAST_ERROR, CONTRAST_WARN = 3.0, 4.5

# Counters whose reading depends on the number in front of them; None = any number. Otherwise (exact numbers, last digits):
# a reading changes with the number's last digit (14人 じゅうよにん, 11本 じゅういっぽん, 18歳 じゅうはっさい; 0 = 10, 20…),
# and a few numbers have their own word (1人 ひとり, 2人 ふたり, 20歳 はたち). Fish reads these wrong often enough that the Fish
# text should spell them in kana (じゅうにがつ, よんしょう) or name an approved reading in readings.json.
RISKY_COUNTERS = {
    "月": None, "章": None, "日": None, "分": None, "匹": None, "杯": None, "冊": None, "足": None, "軒": None,
    "人": ({"1", "2"}, {"4"}), "本": (set(), {"1", "3", "6", "8", "0"}), "時": (set(), {"4", "7", "9"}),
    "階": (set(), {"1", "3", "6", "8", "0"}), "歳": ({"20"}, {"1", "8", "0"}),
}
NUMBER_COUNTER = re.compile(r"([0-9０-９]+)(?:\.[0-9]+)?(月|章|日|分|匹|杯|冊|足|軒|人|本|時(?!間)|階|歳)")
ACRONYM = re.compile(r"(?<![A-Za-z0-9])([A-Z][A-Z0-9]{1,})(?![a-z])")
OVERLAY_LINE = re.compile(r"^[a-z]+-([a-z]+\d+[a-z]?)-\d+$")
SKIP_CAST_KINDS = {"tag", "label", "chapter", "stamp"}


def finding(rule, severity, scene, at, text, fix):
    return {"rule": rule, "severity": severity, "scene": scene, "at": round(at, 2), "text": text, "fix": fix}


def scene_starts(film):
    fps = film["fps"]["num"] / film["fps"]["den"]
    t, out = 0, {}
    for s in film["scenes"]:
        out[s["id"]] = t / fps
        t += s["durationFrames"]
    return out, fps


def _walk_strings(x):
    if isinstance(x, str):
        yield x
    elif isinstance(x, dict):
        for v in x.values():
            yield from _walk_strings(v)
    elif isinstance(x, list):
        for v in x:
            yield from _walk_strings(v)


# ----------------------------------------------------------------------------------------------------------------------------

def board_contrast(film, film_dir):
    starts, fps = scene_starts(film)
    ink_marker = (film.get("manga") or {}).get("boardInk", BOARD_INK)
    out, cache = [], {}
    for s in film["scenes"]:
        c = s.get("content") or {}
        img = c.get("image")
        boards = [o for o in c.get("overlays", []) if o.get("kind") == "board" and o.get("rect")]
        if not img or not boards:
            continue
        p = (film_dir / img["src"]).resolve()
        if not p.exists():
            out.append(finding("board-contrast", "warning", s["id"], starts[s["id"]], f"picture {img['src']} is missing, so its board text was not checked", "make the picture, then lint again"))
            continue
        px = cache.get(p)
        if px is None:
            px = cache[p] = imaging.load_rgb(p)
        for o in boards:
            chalk = o.get("tone") == "chalk"
            ink = CHALK_INK if chalk else ink_marker
            # A board's rect is in fractions of the picture and rides on it as the camera moves, so the camera does not change
            # what is under the words.
            ratio = imaging.ink_contrast(imaging.picture_area(px, o["rect"]), ink)
            if ratio >= CONTRAST_WARN:
                continue
            words = " / ".join(o.get("lines", []))[:40]
            sev = "error" if ratio < CONTRAST_ERROR else "warning"
            other = "marker (dark ink)" if chalk else "chalk (light ink)"
            out.append(finding("board-contrast", sev, s["id"], starts[s["id"]] + o.get("at", 0) / fps,
                               f"board 「{words}」 in {'chalk' if chalk else 'marker'} ink reaches only {ratio:.1f}:1 against the picture under it",
                               f"use {other} if the area is even, or a card with its own background (list/quote), or move the board to a plain area"))
    return out


def image_text(film, film_dir, cache_dir, licence="channel-owned-generated"):
    """Generated pictures only: a quoted screenshot carries text on purpose."""
    starts, _ = scene_starts(film)
    first = {}
    for s in film["scenes"]:
        c = s.get("content") or {}
        pics = [c.get("image")] + [o.get("image") for o in c.get("overlays", []) if o.get("kind") == "image"]
        for im in pics:
            if im and im.get("licenseRef") == licence:
                first.setdefault((film_dir / im["src"]).resolve(), (s["id"], im["src"]))
    paths = [p for p in first if p.exists()]
    if not paths:
        return []
    try:
        got = imaging.ocr([str(p) for p in paths], cache_dir)
    except (OSError, subprocess.CalledProcessError, RuntimeError) as e:
        return [finding("image-text", "warning", None, 0, f"OCR is not available here ({e}); pictures were not checked for text", "run lint on the Mac with Xcode command line tools")]
    out = []
    for p in paths:
        hits = imaging.meaningful_text(got[str(p)])
        if hits:
            sid, src = first[p]
            words = ", ".join(f"「{h['text']}」" for h in hits[:4])
            out.append(finding("image-text", "error", sid, starts[sid], f"{src} has readable text in it: {words}",
                               "re-roll or retouch the picture; pictures carry no text (cards and boards add words)"))
    return out


def fish_reading(lines, approved=()):
    out, approved = [], set(approved)
    for ln in lines:
        text = ln.get("fish") or ""
        for m in NUMBER_COUNTER.finditer(text):
            num = m.group(1).translate(str.maketrans("０１２３４５６７８９", "0123456789"))
            counter = m.group(2)
            risky = RISKY_COUNTERS[counter]
            if (risky is None or num in risky[0] or num[-1] in risky[1]) and m.group(0) not in approved:
                out.append(finding("fish-reading", "error", None, 0, f"line {ln['id']}: Fish text has 「{m.group(0)}」, whose reading Fish may get wrong",
                                   f"write it in kana in the Fish text, or listen and add 「{m.group(0)}」 to readings.json"))
    return out


def acronyms(lines, overlays_by_line, glossary):
    terms, plain = glossary.get("terms", {}), set(glossary.get("plain", []))
    seen, out = set(), []
    order = [ln["id"] for ln in lines]
    text_of = {ln["id"]: (ln.get("subtitle") or "") + "\n" + "\n".join(s for o in overlays_by_line.get(ln["id"], []) for s in _walk_strings(o)) for ln in lines}
    for k, ln in enumerate(lines):
        for word in ACRONYM.findall(ln.get("subtitle") or ""):
            if word in seen or word in plain:
                continue
            seen.add(word)
            entry = terms.get(word)
            if entry is None:
                out.append(finding("acronym", "warning", None, 0, f"line {ln['id']}: {word} is not in the glossary",
                                   f"add {word} to glossary.json with its English and Japanese names (or to 'plain' if viewers know it)"))
                continue
            near = "\n".join(text_of[i] for i in order[k:k + 3])
            ens = entry.get("en") if isinstance(entry.get("en"), list) else [entry.get("en", "")]
            jas = entry.get("ja") if isinstance(entry.get("ja"), list) else [entry.get("ja", "")]
            has_en = any(_norm_en(e) and _norm_en(e) in _norm_en(near) for e in ens)
            has_ja = any(_norm_ja(j) and _norm_ja(j) in _norm_ja(near) for j in jas)
            if not (has_en and has_ja):
                missing = " and ".join(x for x, ok in (("English", has_en), ("Japanese", has_ja)) if not ok)
                out.append(finding("acronym", "error" if not (has_en or has_ja) else "warning", None, 0,
                                   f"line {ln['id']}: first use of {word} does not give its {missing} name",
                                   f"say or show 「{ens[0]}」 and 「{jas[0]}」 on this line or the next two"))
    return out


def _norm_en(t):
    return re.sub(r"[^a-z0-9]", "", t.lower().replace("&", "and"))


def _norm_ja(t):
    return re.sub(r"[\s\u2060*、。「」『』（）()・,.]", "", t)


def overlay_on_cast(film, pack_aspect):
    starts, fps = scene_starts(film)
    out = []
    for s in film["scenes"]:
        cast = s.get("cast") or []
        if not cast:
            continue
        boxes = []
        for m in cast:
            h = m.get("height", .8)
            w = h * pack_aspect.get(m["character"], .5) * 1080 / 1920
            x, y = m["at"]
            boxes.append((m["character"], {"x": x - w / 2, "y": y - h, "width": w, "height": h}))
        content = s.get("content") or {}
        img, cam = content.get("image") or {}, content.get("camera") or {}
        points = [cam["from"], cam["to"]] if cam.get("from") and cam.get("to") else [{"x": .5, "y": .5, "scale": 1}]
        for o in content.get("overlays", []):
            r0 = o.get("rect")
            if not r0 or o.get("kind") in SKIP_CAST_KINDS:
                continue
            # A board rides on the picture (fractions of it); every other card's rect is in fractions of the frame.
            rects = [imaging.frame_rect(r0, img["width"], img["height"], pt) for pt in points] if o.get("kind") == "board" and img.get("width") else [r0]
            for who, b in boxes:
              for r in rects:
                ix = max(0, min(r["x"] + r["width"], b["x"] + b["width"]) - max(r["x"], b["x"]))
                iy = max(0, min(r["y"] + r["height"], b["y"] + b["height"]) - max(r["y"], b["y"]))
                share = ix * iy / max(1e-9, r["width"] * r["height"])
                if share > .15:
                    out.append(finding("overlay-on-cast", "warning", s["id"], starts[s["id"]] + o.get("at", 0) / fps,
                                       f"{o['kind']} {o.get('id', '')} covers {share:.0%} of its area over {who}",
                                       "move the card to the middle or shrink it; characters stay visible"))
                    break
    return out


def still_stretches(film, limit):
    """Stretches with no new visual event: a scene cut, an overlay landing or leaving, a list point, a bar, a highlight, a zoom.
    Camera drift and mouth motion are continuous and not counted. (Was ep2's tools/still_stretches.py.)"""
    fps = film["fps"]["num"] / film["fps"]["den"]
    ev, t0, info = [], 0, []
    for s in film["scenes"]:
        c = s.get("content") or {}
        ev.append(t0)
        for o in c.get("overlays", []):
            for k in ("at", "until"):
                if o.get(k) is not None:
                    ev.append(t0 + o[k])
            for it in o.get("items", []) + o.get("bars", []) + o.get("highlights", []):
                if isinstance(it, dict) and it.get("at") is not None:
                    ev.append(t0 + it["at"])
            if o.get("zoom"):
                ev.append(t0 + o["zoom"]["at"])
        info.append((t0, t0 + s["durationFrames"], s["id"], bool(s.get("cast"))))
        t0 += s["durationFrames"]
    ev = sorted(set(ev + [t0]))
    out = []
    for a, b in zip(ev, ev[1:]):
        gap = (b - a) / fps
        if gap > limit:
            sid, cast = next((i[2], i[3]) for i in info if i[0] <= a < i[1])
            out.append(finding("still-stretch", "warning", sid, a / fps, f"{gap:.1f} s with no new card, point or cut{' (hosts on screen)' if cast else ''}",
                               "add a visual beat on the spoken word: a card landing, a zoom onto what is named, a drawn gag, a source page"))
    return out


def _em(t):
    import unicodedata
    return sum(1 if unicodedata.east_asian_width(ch) in "WF" else .3 if ch == " " else .58 for ch in t)


def caption_width(film):
    """Screenshot/clip captions and quote lines wider than their card (estimated em widths). (Was ep2's tools/caption_width.py.)"""
    starts, fps = scene_starts(film)
    out = []
    for s in film["scenes"]:
        for o in (s.get("content") or {}).get("overlays", []):
            r = o.get("rect") or {}
            if not r:
                continue
            w = r["width"] * 1920
            at = starts[s["id"]] + o.get("at", 0) / fps
            if o.get("kind") in ("screenshot", "clip") and o.get("caption"):
                rows, room = o["caption"].split("\n"), (w - 60) / 36 * .9
                for t in rows:
                    if _em(t) > room or len(rows) > 2:
                        out.append(finding("caption-width", "warning", s["id"], at, f"{o['kind']} caption 「{t}」 is {_em(t):.0f} em on a {room:.0f} em card ({len(rows)} rows)",
                                           "keep the caption to one short line; the figure matters more (ep2 review 2)"))
                        break
            if o.get("kind") == "quote":
                room = (w - 116) / 46 * .9
                for t in (o.get("translated") or "").split("\n"):
                    if _em(t) > room:
                        out.append(finding("caption-width", "warning", s["id"], at, f"quote line 「{t[:30]}」 is {_em(t):.0f} em on a {room:.0f} em card",
                                           "break the quote at a phrase boundary, or shorten it"))
    return out


def kumiki_check(film_path, kumiki):
    r = subprocess.run(["npm", "--prefix", str(kumiki), "run", "-s", "film:check", "--", str(film_path), "--format=json"], capture_output=True, text=True)
    try:
        doc = json.loads(r.stdout[r.stdout.index("{"):])
    except ValueError:
        return [finding("kumiki-check", "error", None, 0, f"film:check gave no report (exit {r.returncode}): {(r.stderr or r.stdout)[-300:]}", "run film:check by hand")]
    out = []
    for p in doc.get("problems", doc.get("diagnostics", [])):
        sev = p.get("severity", "error")
        out.append(finding("kumiki-" + p.get("code", "check"), "error" if sev == "error" else "warning", None, 0,
                           f"{p.get('path', '')} {p.get('message', p.get('text', ''))}".strip(), p.get("fix") or p.get("hint") or "see film:check"))
    return out


# ----------------------------------------------------------------------------------------------------------------------------

def run(ep, film_path=None, kumiki=None):
    film_path = Path(film_path).resolve() if film_path else ep.path("film")
    film = json.loads(film_path.read_text())
    film_dir = film_path.parent
    lines = ep.json("lines")["lines"]
    channel = ep.channel
    glossary = json.loads((channel / "glossary.json").read_text()) if (channel / "glossary.json").exists() else {}
    readings = json.loads((channel / "readings.json").read_text()) if (channel / "readings.json").exists() else {}
    overlays_by_line = {}
    for s in film["scenes"]:
        for o in (s.get("content") or {}).get("overlays", []):
            m = OVERLAY_LINE.match(o.get("id", ""))
            if m:
                overlays_by_line.setdefault(m.group(1), []).append(o)
    aspect = {}
    for s in film["scenes"]:
        for m in s.get("cast") or []:
            aspect.setdefault(m["character"], _pack_aspect(film_dir, m["character"]))
    found = []
    found += board_contrast(film, film_dir)
    found += image_text(film, film_dir, channel / ".cache" / "deepdive")
    found += fish_reading(lines, readings.get("approved", []))
    found += acronyms(lines, overlays_by_line, glossary)
    found += overlay_on_cast(film, aspect)
    from . import checks
    rules = checks.house_rules(ep)
    found += still_stretches(film, rules.get("stillSeconds", 6))
    found += caption_width(film)
    found += checks.card_words(film, rules)
    # The text rules, on what was voiced (lines.json); fish-reading already ran above.
    found += [f for f in checks.lines_findings(lines, ep, rules) if f["rule"] != "fish-reading"]
    if kumiki:
        found += kumiki_check(film_path, kumiki)
    found.sort(key=lambda f: (f["severity"] != "error", f["at"], f["rule"]))
    return found


def _pack_aspect(film_dir, char_id):
    """Width / height of the pack's base drawing, or 0.5 when the pack cannot be read."""
    f = film_dir / "characters" / char_id / "character.json"
    try:
        assets = json.loads(f.read_text()).get("assets", {})
        base = [a for k, a in assets.items() if k.startswith("base") and a.get("width") and a.get("height")]
        if base:
            return base[0]["width"] / base[0]["height"]
    except (OSError, ValueError, AttributeError):
        pass
    return .5


def report(found):
    def clock(t):
        return f"{int(t // 60)}:{t % 60:05.2f}"
    rows = []
    for f in found:
        where = " ".join(x for x in (f["scene"] or "", clock(f["at"]) if f["scene"] else "") if x)
        rows.append(f"{f['severity'].upper():7} [{f['rule']}] {where + ': ' if where else ''}{f['text']}\n        fix: {f['fix']}")
    errors = sum(f["severity"] == "error" for f in found)
    rows.append(f"{errors} error(s), {len(found) - errors} warning(s)")
    return "\n".join(rows)
