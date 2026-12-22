"""The review page: every creator checkpoint of an episode in one browser tab, one item per screen, one key per verdict.

  dd.py review <ep> [--port=N] [--no-open]   serve the page on 127.0.0.1 and open it
  dd.py review <ep> --notes                  print every "needs change" note, for the agent to turn into edits

Stages, in order (a stage with nothing to look at yet says which command makes it):

  outline     review/outline.json: the angle, the chapter order, what is cut, three packaging ideas, the first 60 s
  script      the script as pages of a few lines, with the automatic flags (dd.py check) on each line, and its length
  pictures    every chosen picture with the line it goes with (scenes/images.json)
  storyboard  one still per scene with what is said over it (dd.py storyboard)
  final       the change clips (dd.py changes) and the render, chapter by chapter
  publish     title and thumbnail, thumbnail options, description, each Short (make_publish.py)

A verdict is stored in review/decisions.json with the SHA-256 of what was shown, so an item that changes after a verdict comes
back as "changed since you looked". When every item of the script, storyboard or final stage is OK, the page can approve that
gate (gates.approve), exactly as dd.py approve does.

Safety: the server listens on 127.0.0.1 only, on a random port; every request needs the session token (in the URL for the page
and its media, in a header for the API), the Host header must be the loopback address, and media is served only from the files
the current items name.
"""
import hashlib
import http.server
import json
import mimetypes
import os
import re
import secrets
import threading
import time
from pathlib import Path
from urllib.parse import parse_qs, urlparse

from . import checks, gates, script as scriptmod

PAGE = Path(__file__).with_name("review.html")
STAGES = [
    ("outline", "Outline", None),
    ("script", "Script", "script"),
    ("pictures", "Pictures", None),
    ("storyboard", "Storyboard", "storyboard"),
    ("final", "Final", "final"),
    ("publish", "Publish", None),
]
CHECK = {
    "outline-angle": "Is this the angle you want? Is it fresh for Japan, and does it say why now?",
    "outline-chapters": "Does the chapter order tell one story, each chapter answering the question the last one raised?",
    "outline-cuts": "Is anything here you want to keep? Anything else to cut before the script is written?",
    "outline-packaging": "Would you click this? Is the premise shown in the opening and paid off in the film?",
    "outline-opening": "Does the first minute hook: the strongest dated source at 0:00, then the question?",
    "script-overview": "Is the length right? Red flags are rules from past reviews; each says how to fix it.",
    "script-page": "Read each line: easy, concrete, needed? Readings right? Red and amber chips are automatic flags.",
    "picture": "Odd anatomy or physics? Does it show the action the line says? Any text drawn in the picture?",
    "storyboard": "Does the picture match what is said? Are the cards concrete and readable? Anything stale or odd?",
    "video": "Watch and listen: readings, pauses, pacing, cards landing on the word.",
    "publish-title": "Does the title open a question the film answers? Is the thumbnail a plain topic label?",
    "publish-thumbs": "Which thumbnail goes first? Is the text big and clear at phone size?",
    "publish-description": "Facts and sources right, chapters match, nothing private, no outro section?",
    "short": "Does it stand alone in the first two seconds? Headline right? It ends on 続きは本編で.",
}
PAGE_LINES, PAGE_CHARS = 5, 330
BIG = 50 << 20


class Review:
    def __init__(self, ep):
        self.ep = ep
        self.media = {}          # media id -> absolute path, for the files the current items name
        self._next = {}          # the same while state() collects; swapped in when it is done
        self.lock = threading.Lock()
        self._sha = {}

    # ---------------------------------------------------------------------------------------------------------- helpers
    def file_sha(self, p):
        """SHA-256 of a file, cached by size and mtime; files over 50 MB (renders) use size + mtime only."""
        st = p.stat()
        key = (str(p), st.st_size, st.st_mtime_ns)
        if key not in self._sha:
            if st.st_size > BIG:
                self._sha[key] = f"stat:{st.st_size}:{st.st_mtime_ns}"
            else:
                h = hashlib.sha256()
                with open(p, "rb") as fh:
                    for block in iter(lambda: fh.read(1 << 20), b""):
                        h.update(block)
                self._sha[key] = h.hexdigest()
        return self._sha[key]

    def add_media(self, p):
        p = Path(p).resolve()
        mid = hashlib.sha1(str(p).encode()).hexdigest()[:16]
        self._next[mid] = p
        return mid

    def item(self, stage, iid, kind, title, data, media=()):
        mids = [self.add_media(m) for m in media]
        sha = hashlib.sha256(json.dumps([data, [self.file_sha(self._next[m]) for m in mids]], ensure_ascii=False, sort_keys=True).encode()).hexdigest()
        return {"id": f"{stage}:{iid}", "stage": stage, "kind": kind, "title": title, "check": CHECK.get(kind, ""), "data": data,
                "media": mids, "sha": sha}

    # ------------------------------------------------------------------------------------------------------------ stages
    def outline(self):
        p = self.ep.review_dir / "outline.json"
        if not p.exists():
            return [], "write review/outline.json (see docs/how-to-make-deep-dives.md, checkpoint 1)"
        o = json.loads(p.read_text())
        angle = {"angle": o.get("angle", ""), "whyNow": o.get("whyNow", ""), "fresh": o.get("fresh", "")}
        items = [self.item("outline", "angle", "outline-angle", "Angle", angle)]
        if o.get("chapters"):
            items.append(self.item("outline", "chapters", "outline-chapters", "Chapter order", {"chapters": o["chapters"]}))
        if o.get("cuts"):
            items.append(self.item("outline", "cuts", "outline-cuts", "What is cut", {"cuts": o["cuts"]}))
        for k, pk in enumerate(o.get("packaging", []), 1):
            items.append(self.item("outline", f"packaging-{k}", "outline-packaging", f"Packaging idea {k} of {len(o['packaging'])}", pk))
        if o.get("opening"):
            items.append(self.item("outline", "opening", "outline-opening", "The first 60 seconds", {"opening": o["opening"]}))
        return items, ""

    def script(self):
        p = self.ep.path("script")
        if not p.exists():
            return [], "write script.md"
        doc = scriptmod.parse(p)
        found, summary = checks.run_script(self.ep)
        by_line = {}
        for f in found:
            by_line.setdefault(f.get("line"), []).append({k: f[k] for k in ("rule", "severity", "text", "fix")})
        whole = [{k: f[k] for k in ("rule", "severity", "text", "fix")} for f in found if f.get("line") is None or f["rule"] in ("opening", "short-mark")]
        items = [self.item("script", "overview", "script-overview", "Length and whole-script flags",
                           {"summary": summary, "findings": whole, "lineFlags": sum(len(v) for k, v in by_line.items() if k)})]
        for ch in doc["chapters"]:
            pages, cur, size = [], [], 0
            for ln in ch["lines"]:
                n = len(checks.plain(ln["subtitle"]))
                if cur and (len(cur) >= PAGE_LINES or size + n > PAGE_CHARS):
                    pages.append(cur)
                    cur, size = [], 0
                cur.append(ln)
                size += n
            if cur:
                pages.append(cur)
            for k, pg in enumerate(pages, 1):
                rows = [dict({c: ln[c] for c in scriptmod.COLS}, flags=by_line.get(ln["id"], [])) for ln in pg]
                title = f"{ch['n']}. {ch['title']}" + (f"  ({k}/{len(pages)})" if len(pages) > 1 else "")
                items.append(self.item("script", f"{ch['n']}-{pg[0]['id']}", "script-page", title,
                                       {"lines": rows, "chapter": ch["n"], "minutes": round(checks.estimate(pg, checks.house_rules(self.ep)) / 60, 2)}))
        return items, ""

    def subtitles(self):
        got = {}
        lines = self.ep.json("lines", missing={}).get("lines")
        if lines:
            got = {ln["id"]: ln for ln in lines}
        elif self.ep.path("script").exists():
            got = {ln["id"]: ln for ln in scriptmod.lines_of(scriptmod.parse(self.ep.path("script")))}
        return got

    def shot_names(self):
        """Every name the shot plan mentions (pictures, plates, clips), or None when there is no shot plan yet."""
        p = self.ep.path("shots")
        if not p.exists():
            return None
        names = set()

        def walk(v):
            if isinstance(v, str):
                names.add(v)
            elif isinstance(v, dict):
                for x in v.values():
                    walk(x)
            elif isinstance(v, list):
                for x in v:
                    walk(x)
        walk(json.loads(p.read_text()))
        return names

    def pictures(self):
        p = self.ep.path("images")
        if not p.exists():
            return [], "plan the pictures (scenes/images.json) and make them"
        doc = json.loads(p.read_text())
        said = self.subtitles()
        used = self.shot_names()
        items = []
        for im in doc.get("images", []):
            f = im.get("chosen_file")
            if not f or not (p.parent / f).exists():
                continue
            if used is not None and im["id"] not in used:
                continue    # a picture the shot plan dropped is not in the film, so it is not up for review
            desc = im.get("caption") or im.get("prompt") or ""
            try:
                desc = json.loads(desc).get("high_level_description", desc) if desc.startswith("{") else desc
            except ValueError:
                pass
            # The prompt's first sentences say what the picture shows; the rest is the shared style text.
            desc = " ".join(re.split(r"(?<=[.。])\s+", desc)[:2])[:400]
            ln = said.get(im.get("first_line"), {})
            items.append(self.item("pictures", im["id"], "picture", im["id"],
                                   {"line": im.get("first_line"), "who": ln.get("who", ""), "subtitle": ln.get("subtitle", ""),
                                    "description": desc[:600], "pickReason": im.get("pick_reason", ""), "kind": im.get("kind", ""),
                                    "file": f, "path": str(Path(self.ep.doc.get("images", "scenes/images.json")).parent / f)}, [p.parent / f]))
        return items, "" if items else "no picture is chosen yet (scenes/images.json chosen_file)"

    def film(self):
        p = self.ep.path("film")
        return json.loads(p.read_text()) if p.exists() else None

    def storyboard(self):
        film = self.film()
        if not film:
            return [], "build the film (dd.py build)"
        from .storyboard import clock, scene_table
        d = self.ep.review_dir / "storyboard" / "stills"
        said = self.subtitles()
        cues = (film.get("captions") or {}).get("cues", [])
        items = []
        for r in scene_table(film):
            # Whole lines (not phrase cues), with who says them.
            end = r["start"] + r["frames"]
            ids = list(dict.fromkeys(re.sub(r"-\d+$", "", q["id"]) for q in cues if q["startFrame"] < end and q["endFrame"] > r["start"]))
            r["lines"] = [{"id": i, "who": said.get(i, {}).get("who", ""), "text": said.get(i, {}).get("subtitle", "")} for i in ids if i in said] or \
                [{"id": "", "who": "", "text": t} for t in r["lines"]]
            still = d / f"f{r['still']:06d}.jpg"
            if not still.exists():
                continue
            items.append(self.item("storyboard", r["id"], "storyboard", f"{r['chapter']}. {r['chapter_title']}",
                                   {"scene": r["id"], "time": clock(r["start"], r["fps"]), "seconds": round(r["frames"] / r["fps"], 1),
                                    "lines": r["lines"], "image": r["image_id"], "label": r["label"]}, [still]))
        return items, "" if items else "make the storyboard stills (dd.py storyboard)"

    def final(self):
        items = []
        clips = sorted(self.ep.review_dir.glob("changes-*.mp4"), key=lambda q: q.stat().st_mtime, reverse=True)
        for c in clips[:3]:
            items.append(self.item("final", c.stem, "video", "Changes: " + c.stem.replace("changes-", "").replace("-", " → ", 1),
                                   {"file": c.name, "start": 0, "end": None}, [c]))
        film = self.film()
        mp4 = self.ep.dir / "renders" / self.ep.path("film").name.replace(".film.json", "") / "landscape.mp4"
        if film and mp4.exists():
            from .storyboard import scene_table
            chapters = []
            for r in scene_table(film):
                if not chapters or chapters[-1]["n"] != r["chapter"]:
                    chapters.append({"n": r["chapter"], "title": r["chapter_title"], "start": r["start"] / r["fps"]})
                chapters[-1]["end"] = (r["start"] + r["frames"]) / r["fps"]
            for c in chapters:
                items.append(self.item("final", f"ch{c['n']}", "video", f"Render, chapter {c['n']}. {c['title']}",
                                       {"file": os.path.relpath(mp4, self.ep.dir), "start": round(c["start"], 2), "end": round(c["end"], 2)}, [mp4]))
        return items, "" if items else "render the film (dd.py render) or a change clip (dd.py changes)"

    def publish(self):
        pub = self.ep.dir / "publish"
        specs = sorted(pub.glob("*.publish.json")) if pub.is_dir() else []
        if not specs:
            return [], "write publish/<name>.publish.json and run make_publish.py"
        spec = json.loads(specs[0].read_text())
        long, out = spec.get("long", {}), pub / "out"
        items = []
        thumb = (self.ep.dir / long["thumbnail"]) if long.get("thumbnail") else None   # paths in the spec are relative to the episode
        items.append(self.item("publish", "title", "publish-title", "Title and thumbnail",
                               {"title": long.get("title", ""), "alternatives": long.get("titleAlternatives", [])},
                               [thumb] if thumb and thumb.exists() else []))
        if thumb and thumb.exists():
            opts = sorted(q for q in thumb.parent.glob("*.png") if not re.search(r"-\d+$|^_|sheet", q.stem))
            if len(opts) > 1:
                items.append(self.item("publish", "thumbs", "publish-thumbs", "Thumbnail options",
                                       {"names": [q.stem for q in opts], "current": thumb.stem}, opts))
        descs = sorted(out.glob("*-long.description.txt")) if out.is_dir() else []
        if descs:
            pages = text_pages(descs[0].read_text())
            for k, t in enumerate(pages, 1):
                items.append(self.item("publish", f"description-{k}", "publish-description",
                                       "Description" + (f" ({k}/{len(pages)})" if len(pages) > 1 else ""), {"text": t}))
        for s in (spec.get("shorts") or {}).get("items", []):
            mp4 = out / "shorts" / f"{s['id']}.mp4"
            desc = out / f"{s['id']}.description.txt"
            if mp4.exists():
                lines = s.get("lines") or [f"[short:{s.get('mark')}]"]
                items.append(self.item("publish", s["id"], "short", "Short: " + s["id"],
                                       {"title": s.get("title", ""), "headline": [h[0] for h in s.get("headline", [])], "lines": lines,
                                        "description": desc.read_text() if desc.exists() else "", "start": 0, "end": None}, [mp4]))
        return items, ""

    # ------------------------------------------------------------------------------------------------------------- state
    def state(self):
        with self.lock:
            self._next = {}
            stages = []
            for sid, label, gate in STAGES:
                try:
                    items, todo = getattr(self, sid)()
                except Exception as e:  # one broken stage must not hide the others
                    items, todo = [], f"could not read this stage: {type(e).__name__}: {e}"
                stages.append({"id": sid, "label": label, "gate": gate, "items": items, "todo": todo})
            gate_rows = {g: (s, d) for g, s, d in gates.status(self.ep)}
            for s in stages:
                if s["gate"]:
                    s["gateState"], s["gateDetail"] = gate_rows[s["gate"]]
            self.media = self._next
            dec = self.decisions()
            return {"episode": self.ep.id, "dir": self.ep.dir.name, "path": str(self.ep.dir), "stages": stages, "decisions": dec["items"],
                    "general": dec.get("general", {})}

    def decisions_file(self):
        return self.ep.review_dir / "decisions.json"

    def decisions(self):
        f = self.decisions_file()
        return json.loads(f.read_text()) if f.exists() else {"kind": "deep-dive-review-decisions", "schemaVersion": 1, "items": {}}

    def save_decision(self, item_id, sha, verdict, note="", now=None):
        if verdict not in ("ok", "change", "clear"):
            raise ValueError("verdict must be ok, change or clear")
        st = self.state()
        cur = next((i for s in st["stages"] for i in s["items"] if i["id"] == item_id), None)
        if cur is None:
            if verdict == "clear":   # a note on an item that is gone from the page (its page changed after an edit) can still be removed
                with self.lock:
                    doc = self.decisions()
                    if doc["items"].pop(item_id, None) is not None:
                        self._write_decisions(doc)
                        return None
            raise KeyError(f"no item {item_id}")
        if cur["sha"] != sha:
            raise ValueError("the item changed since the page loaded it; reload")
        with self.lock:
            doc = self.decisions()
            if verdict == "clear":
                doc["items"].pop(item_id, None)
            else:
                doc["items"][item_id] = {"sha": sha, "verdict": verdict, "note": note.strip()[:4000], "title": cur["title"],
                                         "at": now or time.strftime("%Y-%m-%dT%H:%M:%S%z")}
            self._write_decisions(doc)
            return doc["items"].get(item_id)

    def save_general(self, note, now=None):
        """The overall note: feedback on the whole episode, not on one item. An empty note removes it."""
        with self.lock:
            doc = self.decisions()
            note = note.strip()[:4000]
            if note:
                doc["general"] = {"note": note, "at": now or time.strftime("%Y-%m-%dT%H:%M:%S%z")}
            else:
                doc.pop("general", None)
            self._write_decisions(doc)
            return doc.get("general", {})

    def _write_decisions(self, doc):
        f = self.decisions_file()
        f.parent.mkdir(parents=True, exist_ok=True)
        tmp = f.with_suffix(".tmp")
        tmp.write_text(json.dumps(doc, ensure_ascii=False, indent=1) + "\n")
        os.replace(tmp, f)

    def approve(self, stage_id):
        st = self.state()
        stage = next((s for s in st["stages"] if s["id"] == stage_id), None)
        if not stage or not stage["gate"]:
            raise ValueError(f"{stage_id} has no gate")
        dec = st["decisions"]
        open_ = [i["title"] for i in stage["items"] if (dec.get(i["id"]) or {}).get("sha") != i["sha"] or dec[i["id"]]["verdict"] != "ok"]
        if not stage["items"]:
            raise ValueError(f"{stage['label']} has nothing to approve yet")
        if open_:
            raise ValueError(f"{len(open_)} item(s) are not OK yet: {', '.join(open_[:3])}")
        return gates.approve(self.ep, stage["gate"], f"review page: all {len(stage['items'])} items OK")

    def notes(self):
        st = self.state()
        dec = st["decisions"]
        rows = [f"[overall]\n    {st['general']['note']}"] if st["general"].get("note") else []
        for s in st["stages"]:
            for i in s["items"]:
                d = dec.get(i["id"])
                if d and d["verdict"] == "change":
                    stale = "" if d["sha"] == i["sha"] else "  (changed since this note)"
                    lines = ",".join(ln["id"] for ln in i["data"].get("lines", []) if isinstance(ln, dict) and "id" in ln)
                    rows.append(f"[{s['id']}] {i['title']}{' (' + lines + ')' if lines else ''}{stale}\n    {d['note'] or '(no note)'}")
        shown = {i["id"] for s in st["stages"] for i in s["items"]}
        for iid, d in dec.items():   # notes whose item is gone (a script page that reflowed after an edit): never drop them silently
            if d["verdict"] == "change" and iid not in shown:
                rows.append(f"[{iid.split(':')[0]}] {d.get('title', iid)}  (gone from the page since this note: check whether it is done)\n"
                            f"    {d['note'] or '(no note)'}")
        return rows


def text_pages(text, budget=1500):
    """A long text cut into screens: at its ■ sections, and inside a long section at line breaks, about `budget` characters each."""
    sections = re.split(r"\n(?=■)", text.strip())
    pages, cur = [], ""
    for sec in sections:
        chunks, piece = [], ""
        for ln in sec.split("\n"):
            if piece and len(piece) + len(ln) > budget:
                chunks.append(piece)
                piece = ""
            piece += ("\n" if piece else "") + ln
        chunks.append(piece)
        for ch in chunks:
            if cur and len(cur) + len(ch) > budget:
                pages.append(cur)
                cur = ""
            cur += ("\n\n" if cur else "") + ch
    if cur:
        pages.append(cur)
    return pages


# ----------------------------------------------------------------------------------------------------------------- server

def make_handler(review, token, port_ref):
    class Handler(http.server.BaseHTTPRequestHandler):
        server_version = "deepdive-review"

        def log_message(self, fmt, *args):
            pass

        def _host_ok(self):
            return self.headers.get("Host", "") in (f"127.0.0.1:{port_ref[0]}", f"localhost:{port_ref[0]}")

        def _send(self, code, body, ctype="application/json; charset=utf-8", extra=None):
            if isinstance(body, (dict, list)):
                body = json.dumps(body, ensure_ascii=False).encode()
            elif isinstance(body, str):
                body = body.encode()
            self.send_response(code)
            self.send_header("Content-Type", ctype)
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Cache-Control", "no-store")
            self.send_header("X-Content-Type-Options", "nosniff")
            self.send_header("Referrer-Policy", "no-referrer")
            for k, v in (extra or {}).items():
                self.send_header(k, v)
            self.end_headers()
            if self.command != "HEAD":
                self.wfile.write(body)

        def _deny(self, why="forbidden"):
            self._send(403, {"error": why})

        def do_GET(self):
            u = urlparse(self.path)
            if not self._host_ok():
                return self._deny("host")
            q = parse_qs(u.query)
            if u.path == "/":
                if not secrets.compare_digest(q.get("t", [""])[0], token):
                    return self._deny("token")
                csp = ("default-src 'none'; img-src 'self'; media-src 'self'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; "
                       "connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'")
                return self._send(200, PAGE.read_text(encoding="utf-8"), "text/html; charset=utf-8", {"Content-Security-Policy": csp})
            if u.path == "/favicon.ico":
                return self._send(204, b"", "image/x-icon")
            if u.path == "/api/state":
                if not secrets.compare_digest(self.headers.get("X-Review-Token", ""), token):
                    return self._deny("token")
                try:
                    return self._send(200, review.state())
                except Exception as e:   # say what broke instead of dropping the connection
                    return self._send(500, {"error": f"{type(e).__name__}: {e}"})
            m = re.fullmatch(r"/media/([0-9a-f]{16})", u.path)
            if m:
                if not secrets.compare_digest(q.get("t", [""])[0], token):
                    return self._deny("token")
                p = review.media.get(m.group(1))
                if p is None or not p.is_file():
                    return self._send(404, {"error": "not an item's file"})
                return self._file(p)
            return self._send(404, {"error": "not found"})

        do_HEAD = do_GET

        def _file(self, p):
            size = p.stat().st_size
            ctype = mimetypes.guess_type(p.name)[0] or "application/octet-stream"
            rng = re.fullmatch(r"bytes=(\d*)-(\d*)", self.headers.get("Range", ""))
            a, b, code = 0, size - 1, 200
            if rng and (rng.group(1) or rng.group(2)):
                if rng.group(1):
                    a = int(rng.group(1))
                    b = min(int(rng.group(2)), size - 1) if rng.group(2) else size - 1
                else:
                    a = max(0, size - int(rng.group(2)))
                if a > b or a >= size:
                    self.send_response(416)
                    self.send_header("Content-Range", f"bytes */{size}")
                    self.end_headers()
                    return
                code = 206
            self.send_response(code)
            self.send_header("Content-Type", ctype)
            self.send_header("Accept-Ranges", "bytes")
            self.send_header("Content-Length", str(b - a + 1))
            self.send_header("Cache-Control", "no-store")
            self.send_header("X-Content-Type-Options", "nosniff")
            if code == 206:
                self.send_header("Content-Range", f"bytes {a}-{b}/{size}")
            self.end_headers()
            if self.command == "HEAD":
                return
            with open(p, "rb") as fh:
                fh.seek(a)
                left = b - a + 1
                try:
                    while left > 0:
                        chunk = fh.read(min(1 << 20, left))
                        if not chunk:
                            break
                        self.wfile.write(chunk)
                        left -= len(chunk)
                except (BrokenPipeError, ConnectionResetError):
                    pass   # the browser stops reading when it seeks a video

        def do_POST(self):
            if not self._host_ok():
                return self._deny("host")
            if not secrets.compare_digest(self.headers.get("X-Review-Token", ""), token):
                return self._deny("token")
            if not self.headers.get("Content-Type", "").startswith("application/json"):
                return self._send(415, {"error": "json only"})
            try:
                n = int(self.headers.get("Content-Length") or 0)
            except ValueError:
                return self._send(400, {"error": "bad Content-Length"})
            if n < 0 or n > 64 << 10:
                return self._send(413, {"error": "too large"})
            try:
                body = json.loads(self.rfile.read(n) or b"{}")
            except ValueError:
                return self._send(400, {"error": "not JSON"})
            if not isinstance(body, dict):
                return self._send(400, {"error": "wants a JSON object"})
            try:
                if self.path == "/api/verdict":
                    got = review.save_decision(str(body["id"]), str(body["sha"]), str(body["verdict"]), str(body.get("note", "")))
                    return self._send(200, {"ok": True, "decision": got})
                if self.path == "/api/general":
                    return self._send(200, {"ok": True, "general": review.save_general(str(body["note"]))})
                if self.path == "/api/approve":
                    got = review.approve(str(body["stage"]))
                    return self._send(200, {"ok": True, "gate": got})
            except KeyError as e:
                return self._send(400, {"error": f"missing or unknown {e}"})
            except (ValueError, FileNotFoundError) as e:
                return self._send(409, {"error": str(e)})
            except Exception as e:   # say what broke instead of dropping the connection
                return self._send(500, {"error": f"{type(e).__name__}: {e}"})
            return self._send(404, {"error": "not found"})

    return Handler


def serve(ep, port=0, open_browser=True, ready=None):
    review = Review(ep)
    token = secrets.token_urlsafe(24)
    port_ref = [0]
    httpd = http.server.ThreadingHTTPServer(("127.0.0.1", port), make_handler(review, token, port_ref))
    port_ref[0] = httpd.server_address[1]
    url = f"http://127.0.0.1:{port_ref[0]}/?t={token}"
    if ready:
        ready(httpd, url, token)
    else:
        print(f"review page: {url}\n(only this computer can open it; Ctrl-C to stop)")
        if open_browser:
            import webbrowser
            webbrowser.open(url)
    try:
        httpd.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        httpd.server_close()
    return 0


def cli(ep, opts):
    if "notes" in opts:
        rows = Review(ep).notes()
        print("\n".join(rows) if rows else "no item is marked 'needs change'")
        return 0
    return serve(ep, int(opts.get("port", 0)), "no-open" not in opts)
