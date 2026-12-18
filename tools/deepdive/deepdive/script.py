"""The voicing script (script.md): chapters of `| id | who | subtitle | fish | scene |` rows under `## N. title` headings.

Also review edits as data: an edits file is a list of small operations on the script, so a review round is a JSON file the
creator can read, not a one-off Python script (ep2 had edit_review1-3.py and edit_pacing1-5.py).

  {"op": "sub", "id": "c101", "col": "subtitle", "from": "英語では", "to": "英語で言うと、"}    replace text in one cell
  {"op": "set", "id": "c815", "subtitle": "...", "fish": "...", "scene": "..."}              replace whole cells (any of them)
  {"op": "cut", "id": "c107"}                                                                 remove a line
  {"op": "insert_after", "after": "c815", "rows": [{"id", "who", "subtitle", "fish", "scene"}]}
  {"op": "move_before", "ids": ["c845", "c846"], "before": "c839"}

Every operation must apply (a `sub` whose text is not in the cell, an unknown id or a duplicate id stops the whole file), so
a half-applied round never reaches the disk.
"""
import json
import os
import re
from pathlib import Path

ROW = re.compile(r"^\|\s*([a-z]+\d+[a-z]?)\s*\|")
HEADING = re.compile(r"^##\s+(\d+)\.\s*(.+?)\s*$")
COLS = ("id", "who", "subtitle", "fish", "scene")


class ScriptError(Exception):
    pass


def cells(row):
    parts = row.strip().strip("|").split("|")
    if len(parts) < 5:
        raise ScriptError(f"row has {len(parts)} cells, wants 5: {row[:60]}")
    # The scene cell may itself contain "|"; keep it whole.
    return [p.strip() for p in parts[:4]] + ["|".join(parts[4:]).strip()]


def format_row(r):
    return "| " + " | ".join(r[c] for c in COLS) + " |"


def parse_text(text):
    """{"chapters": [{"n", "title", "lines": [{id, who, subtitle, fish, scene, chapter}]}]}; rows before any heading go to n=None."""
    chapters, cur = [], None
    for ln in text.split("\n"):
        h = HEADING.match(ln)
        if h:
            cur = {"n": int(h.group(1)), "title": h.group(2), "lines": []}
            chapters.append(cur)
            continue
        if ROW.match(ln):
            if cur is None:
                cur = {"n": None, "title": "", "lines": []}
                chapters.append(cur)
            row = dict(zip(COLS, cells(ln)))
            row["chapter"] = cur["n"]
            cur["lines"].append(row)
    return {"chapters": chapters}


def parse(path):
    return parse_text(Path(path).read_text(encoding="utf-8"))


def lines_of(doc):
    return [ln for ch in doc["chapters"] for ln in ch["lines"]]


# ------------------------------------------------------------------------------------------------------------------- edits

def apply_edits_text(text, edits):
    """The script text with every edit applied, or ScriptError naming the first one that does not apply."""
    L = text.split("\n")

    def idx(i):
        found = [n for n, ln in enumerate(L) if (m := ROW.match(ln)) and m.group(1) == i]
        if not found:
            raise ScriptError(f"no line {i!r} in the script")
        if len(found) > 1:
            raise ScriptError(f"line {i!r} is in the script {len(found)} times")
        return found[0]

    def row_of(i):
        return dict(zip(COLS, cells(L[idx(i)])))

    def new_row(r):
        missing = [c for c in COLS if not isinstance(r.get(c), str)]
        if missing:
            raise ScriptError(f"new line {r.get('id')!r} needs {', '.join(missing)}")
        if not re.fullmatch(r"[a-z]+\d+[a-z]?", r["id"]):
            raise ScriptError(f"line id {r['id']!r} must look like c101 or i02")
        if any((m := ROW.match(ln)) and m.group(1) == r["id"] for ln in L):
            raise ScriptError(f"line {r['id']!r} already exists")
        if any("|" in r[c] or "\n" in r[c] for c in COLS[:4]):
            raise ScriptError(f"line {r['id']!r}: a cell may not contain | or a line break")
        return format_row(r)

    for k, e in enumerate(edits):
        op = e.get("op")
        try:
            if op == "sub":
                col = e.get("col")
                if col not in COLS[1:]:
                    raise ScriptError(f"col must be one of {', '.join(COLS[1:])}")
                r = row_of(e["id"])
                if e["from"] not in r[col]:
                    raise ScriptError(f"{e['id']} {col} has no 「{e['from']}」")
                r[col] = r[col].replace(e["from"], e["to"], 1 if e.get("once") else -1)
                L[idx(e["id"])] = format_row(r)
            elif op == "set":
                r = row_of(e["id"])
                for c in COLS[1:]:
                    if c in e:
                        r[c] = e[c]
                L[idx(e["id"])] = format_row(r)
            elif op == "cut":
                del L[idx(e["id"])]
            elif op == "insert_after":
                n = idx(e["after"]) + 1
                rows = [new_row(r) for r in e["rows"]]
                L[n:n] = rows
            elif op == "move_before":
                rows = [L[idx(i)] for i in e["ids"]]
                for i in e["ids"]:
                    del L[idx(i)]
                n = idx(e["before"])
                L[n:n] = rows
            else:
                raise ScriptError(f"unknown op {op!r}")
        except KeyError as missing:
            raise ScriptError(f"edit {k + 1} ({op}) needs {missing}") from None
        except ScriptError as err:
            raise ScriptError(f"edit {k + 1} ({op}): {err}") from None
    return "\n".join(L)


def load_edits(path):
    doc = json.loads(Path(path).read_text(encoding="utf-8"))
    if isinstance(doc, dict):
        if doc.get("kind") not in (None, "deep-dive-script-edits"):
            raise ScriptError(f"{path} is not a deep-dive-script-edits file")
        doc = doc.get("edits", [])
    if not isinstance(doc, list):
        raise ScriptError(f"{path}: wants a list of edits or {{\"edits\": [...]}}")
    return doc


def apply_edits(script_path, edits_path, dry_run=False):
    """Apply an edits file to the script. Returns (old text, new text). Writes atomically unless dry_run."""
    old = Path(script_path).read_text(encoding="utf-8")
    new = apply_edits_text(old, load_edits(edits_path))
    if not dry_run and new != old:
        tmp = str(script_path) + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            f.write(new)
        os.replace(tmp, script_path)
    return old, new
