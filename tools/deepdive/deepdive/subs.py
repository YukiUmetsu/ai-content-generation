"""Subtitle tracks for an episode's film, from its own caption cues. Offline. (Was ep2's tools/make_subs.py.)

  dd.py subs <ep> source   writes subs/source.json: every spoken line (id, speaker) with its phrase cues (id, Japanese text,
                           start/end seconds), read from the episode's film
  dd.py subs <ep> srt      writes subs/out/<name>.ja.srt and, for each subs/tr/<lang>.json, subs/out/<name>.<lang>.srt
  dd.py subs <ep> check    checks every translation (exit 1 on an error) and prints a table

<name> is the film file's name without .film.json (ep2.film.json → ep2).
A translation file is {"lang": "<code>", "lines": {"<line id>": ["segment for cue 1", "segment for cue 2", ...]}}: one segment per
phrase cue of the line, in order, so each segment shows while its Japanese phrase is spoken. A segment may be "" when the language
puts that phrase's meaning in a neighbour; the cue before then stays up over it.
Timing: a cue runs from its phrase's first frame to the next phrase's first frame; a line's last cue holds up to 0.5 s after the
voice and ends at least 0.1 s before the next line.
"""
import json
import os
import re
import unicodedata

HOLD, GAP = .5, .1

# What each track must and must not contain, so a wrong-language or wrong-script file is caught.
SCRIPTS = {
    "en": "latin", "id": "latin", "vi": "latin", "fil": "latin", "pt-BR": "latin", "es": "latin", "fr": "latin", "de": "latin",
    "ko": "hangul", "zh-Hans": "han", "zh-Hant": "han", "ne": "devanagari", "hi": "devanagari", "my": "myanmar", "si": "sinhala",
    "th": "thai",
}
RANGES = {"hangul": (0xAC00, 0xD7A3), "devanagari": (0x0900, 0x097F), "myanmar": (0x1000, 0x109F), "sinhala": (0x0D80, 0x0DFF),
          "thai": (0x0E00, 0x0E7F)}
# A few characters that differ between the two Chinese scripts, to catch a track written in the other one.
SIMPLIFIED_ONLY = set("这个们说时会为发来对国过还学没让应经现进开长东关问门间")
TRADITIONAL_ONLY = set("這個們說時會為發來對國過還學沒讓應經現進開長東關問門間")


def plain(text):
    return re.sub(r"\s+", " ", re.sub(r"\*\*", "", text).replace("\n", "")).strip()


class Subs:
    def __init__(self, ep):
        self.ep = ep
        self.film = ep.path("film")
        self.dir = ep.dir / "subs"
        self.name = self.film.name.replace(".film.json", "").replace(".json", "")

    def speakers(self):
        show = self.ep.channel / "show.json"
        hosts = json.loads(show.read_text()).get("hosts", {}) if show.exists() else {}
        return {h["pack"]: h["who"] for h in hosts.values() if isinstance(h, dict) and h.get("pack")}

    def source(self):
        film = json.loads(self.film.read_text())
        fps = film["fps"]["num"] / film["fps"]["den"]
        who = self.speakers()
        lines, order = {}, []
        for c in film["captions"]["cues"]:
            lid = re.sub(r"-\d+$", "", c["id"])
            if lid not in lines:
                lines[lid] = {"id": lid, "speaker": who.get(c.get("speaker"), c.get("speaker")), "cues": []}
                order.append(lid)
            lines[lid]["cues"].append({"id": c["id"], "ja": plain(c["text"]), "start": round(c["startFrame"] / fps, 3),
                                       "end": round(c["endFrame"] / fps, 3)})
        self.dir.mkdir(parents=True, exist_ok=True)
        out = {"film": self.film.name, "lines": [lines[k] for k in order]}
        (self.dir / "source.json").write_text(json.dumps(out, ensure_ascii=False, indent=1))
        return out

    def load_src(self):
        return json.loads((self.dir / "source.json").read_text())

    def translations(self):
        d = self.dir / "tr"
        for f in sorted(d.glob("*.json")) if d.is_dir() else []:
            yield f.stem, json.loads(f.read_text())

    def srt(self):
        src = self.load_src()
        times = timed(src)
        out = self.dir / "out"
        out.mkdir(parents=True, exist_ok=True)
        written = [out / f"{self.name}.ja.srt"]
        write_srt(written[0], rows_for(src, times, lambda ln: [c["ja"] for c in ln["cues"]]))
        for lang, tr in self.translations():
            p = out / f"{self.name}.{lang}.srt"
            write_srt(p, rows_for(src, times, lambda ln: tr["lines"][ln["id"]]))
            written.append(p)
        return written

    def check(self):
        src = self.load_src()
        return [(lang, problems(lang, tr, src)) for lang, tr in self.translations()]


def timed(src):
    """(start, end) per cue, following the rules in the module doc."""
    flat = [(ln["id"], c) for ln in src["lines"] for c in ln["cues"]]
    out = {}
    for k, (lid, c) in enumerate(flat):
        nxt = flat[k + 1][1]["start"] if k + 1 < len(flat) else None
        last = k + 1 == len(flat) or flat[k + 1][0] != lid
        if not last:
            end = max(c["end"], nxt)
        else:
            end = c["end"] + HOLD
            if nxt is not None:
                end = min(end, nxt - GAP)
            end = max(end, c["start"] + .3)
        out[c["id"]] = (c["start"], end)
    return out


def stamp(t):
    ms = int(round(t * 1000))
    return "%02d:%02d:%02d,%03d" % (ms // 3600000, ms // 60000 % 60, ms // 1000 % 60, ms % 1000)


def write_srt(path, rows):
    with open(path, "w", encoding="utf-8") as f:
        for n, (a, b, text) in enumerate(rows, 1):
            f.write("%d\n%s --> %s\n%s\n\n" % (n, stamp(a), stamp(b), text))


def rows_for(src, times, segs_of):
    """Merge empty segments into the cue before (or after, at a line's start)."""
    rows = []
    for ln in src["lines"]:
        pend_start = None
        for c, s in zip(ln["cues"], segs_of(ln)):
            a, b = times[c["id"]]
            s = s.strip()
            if not s:
                if rows and rows[-1][3] == ln["id"]:
                    rows[-1][1] = b
                elif pend_start is None:
                    pend_start = a
                continue
            rows.append([pend_start if pend_start is not None else a, b, s, ln["id"]])
            pend_start = None
    return [(a, b, s) for a, b, s, _ in rows]


def problems(lang, tr, src):
    out = []
    if tr.get("lang") != lang:
        out.append("lang field is %r" % tr.get("lang"))
    want = SCRIPTS.get(lang)
    if want is None:
        return out + ["no script rule for %s" % lang]
    lines = tr.get("lines", {})
    extra = set(lines) - {ln["id"] for ln in src["lines"]}
    if extra:
        out.append("unknown line ids: %s" % sorted(extra)[:5])
    for ln in src["lines"]:
        segs = lines.get(ln["id"])
        if not isinstance(segs, list):
            out.append("%s: missing" % ln["id"])
            continue
        if len(segs) != len(ln["cues"]):
            out.append("%s: %d segments for %d cues" % (ln["id"], len(segs), len(ln["cues"])))
            continue
        if not any(s.strip() for s in segs):
            out.append("%s: all segments empty" % ln["id"])
        text = "".join(segs)
        if re.search(r"[぀-ヿ]", text):
            out.append("%s: Japanese kana left in" % ln["id"])
        if re.search(r"\*\*|<[a-z/]", text):
            out.append("%s: markup left in" % ln["id"])
        if want in RANGES:
            lo, hi = RANGES[want]
            if not any(lo <= ord(ch) <= hi for ch in text):
                out.append("%s: no %s text" % (ln["id"], want))
        elif want == "han":
            if not re.search(r"[一-鿿]", text):
                out.append("%s: no Chinese text" % ln["id"])
            wrong = (TRADITIONAL_ONLY if lang == "zh-Hans" else SIMPLIFIED_ONLY) & set(text)
            if wrong:
                out.append("%s: other-script characters %s" % (ln["id"], "".join(sorted(wrong))))
        elif want == "latin":
            letters = [ch for ch in text if ch.isalpha()]
            if letters and sum(unicodedata.name(ch, "").startswith("LATIN") for ch in letters) < .9 * len(letters):
                out.append("%s: mostly non-Latin letters" % ln["id"])
    return out


def cli(ep, args):
    s = Subs(ep)
    cmd = args[0] if args else ""
    if cmd == "source":
        out = s.source()
        print("subs/source.json: %d lines, %d cues" % (len(out["lines"]), sum(len(ln["cues"]) for ln in out["lines"])))
        return 0
    if cmd == "srt":
        for p in s.srt():
            print(os.path.relpath(p, ep.dir))
        return 0
    if cmd == "check":
        bad = 0
        for lang, p in s.check():
            bad += bool(p)
            print("%-8s %s" % (lang, "ok" if not p else "%d problems: %s" % (len(p), "; ".join(p[:6]))))
        return 1 if bad else 0
    raise SystemExit("dd.py subs <ep> source | srt | check")


def at_times(film, stamps):
    """What is on screen at each m:ss: [(stamp, frame, scene id, picture, cue id, cue text)]. (Was ep2's tools/at_time.py.)"""
    fps = film["fps"]["num"] / film["fps"]["den"]
    starts, t = [], 0
    for s in film["scenes"]:
        starts.append((t, s))
        t += s["durationFrames"]
    out = []
    for ts in stamps:
        m, sec = ts.split(":") if ":" in ts else ("0", ts)
        fr = int(round((int(m) * 60 + float(sec)) * fps))
        sc = [x for x in starts if x[0] <= fr][-1][1]
        cue = [c for c in film["captions"]["cues"] if c["startFrame"] <= fr < c["endFrame"]]
        img = (sc.get("content") or {}).get("image")
        img = img.get("src") if isinstance(img, dict) else img
        out.append((ts, fr, sc["id"], img, cue[0]["id"] if cue else "-", cue[0]["text"].replace("\n", "") if cue else ""))
    return out
