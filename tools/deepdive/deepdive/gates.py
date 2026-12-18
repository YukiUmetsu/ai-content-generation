"""Review gates: what the creator has approved, and whether it is still what is on disk.

ep1 was reviewed mostly as full 30-minute renders (draft 1 and A2-A7), and 53 lines were cut after they had been voiced and drawn.
The gates move each decision to the cheapest stage that can make it:

  script      the script and its length, before voice and pictures
  storyboard  one still per scene with its lines (dd.py storyboard), before any render
  chapter     one rendered chapter, for motion, voice and pacing
  final       the whole film, before the upload kit

An approval records the SHA-256 of what was looked at, so a later edit makes the gate stale instead of silently approved.
For the film gates that is the film plus every picture, clip and character pack it names: a picture redrawn under the same file
name changes what the creator saw as much as an edit to the film does.
"""
import hashlib
import json
import os
import time

from .episode import sha256_file

GATES = ("script", "storyboard", "chapter", "final")
INPUT = {"script": "script", "storyboard": "film", "chapter": "film", "final": "film"}
NEXT = {
    "script": "approve the script and its length (dd.py approve script), then voice it and queue the pictures overnight",
    "storyboard": "build the film, run dd.py lint and dd.py storyboard, and approve the sheets (dd.py approve storyboard)",
    "chapter": "render one chapter (dd.py render --range) and approve it (dd.py approve chapter)",
    "final": "render the film (dd.py render), watch the change clips (dd.py changes) and approve it (dd.py approve final)",
}


def _file(ep):
    return ep.review_dir / "gates.json"


def read(ep):
    f = _file(ep)
    return json.loads(f.read_text()) if f.exists() else {"kind": "deep-dive-gates", "schemaVersion": 1, "gates": {}}


def fingerprint(ep, gate):
    """The SHA-256 a gate records: the script file, or the film and the files it uses."""
    src = ep.path(INPUT[gate])
    if INPUT[gate] != "film":
        return sha256_file(src)
    from .render import Hasher, asset_hashes
    hasher = Hasher(ep.channel / ".render-cache" / "hashes.json")
    doc = {"film": sha256_file(src), "assets": asset_hashes([json.loads(src.read_text())], src.parent, hasher)}
    hasher.save()
    return hashlib.sha256(json.dumps(doc, sort_keys=True).encode()).hexdigest()


def approve(ep, gate, note="", now=None):
    if gate not in GATES:
        raise ValueError(f"unknown gate {gate!r}; gates: {', '.join(GATES)}")
    src = ep.path(INPUT[gate])
    if not src.exists():
        raise FileNotFoundError(f"{src} does not exist; nothing to approve")
    doc = read(ep)
    doc["gates"][gate] = {"file": os.path.relpath(src, ep.dir), "sha256": fingerprint(ep, gate), "note": note,
                          "at": now or time.strftime("%Y-%m-%dT%H:%M:%S%z")}
    f = _file(ep)
    f.parent.mkdir(parents=True, exist_ok=True)
    tmp = f.with_suffix(".tmp")
    tmp.write_text(json.dumps(doc, ensure_ascii=False, indent=1) + "\n")
    os.replace(tmp, f)
    return doc["gates"][gate]


def status(ep):
    """[(gate, state, detail)]: state is approved, stale (the input changed after the approval) or open."""
    doc, rows = read(ep), []
    for gate in GATES:
        got, src = doc["gates"].get(gate), ep.path(INPUT[gate])
        if not got:
            rows.append((gate, "open", NEXT[gate]))
        elif not src.exists():
            rows.append((gate, "stale", f"{src.name} is gone since the approval at {got['at']}"))
        elif fingerprint(ep, gate) != got["sha256"]:
            what = src.name if INPUT[gate] != "film" else f"{src.name} or a picture, clip or pack it uses"
            rows.append((gate, "stale", f"{what} changed after the approval at {got['at']}; review it again"))
        else:
            rows.append((gate, "approved", f"{got['at']}{' - ' + got['note'] if got.get('note') else ''}"))
    return rows


def next_step(rows):
    for gate, state, detail in rows:
        if state != "approved":
            return f"{gate}: {NEXT[gate]}"
    return "all gates approved: make the upload kit (make_publish.py) and ask the creator before any upload"
