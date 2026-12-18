#!/usr/bin/env python3
"""Deep-dive episode toolkit. Every command takes an episode folder (one with episode.json).

  dd.py status     <ep>                          the review gates and the next step
  dd.py check      <ep>                          the house rules on the script, before voicing (exit 1 on errors)
  dd.py review     <ep> [--no-open] [--notes]    the review page: every checkpoint, one key per item (--notes: print the notes)
  dd.py edit       <ep> <edits.json> [--dry-run] apply a review round's script edits (sub / set / cut / insert_after / move_before)
  dd.py approve    <ep> <gate> [--note=TEXT]     record that the creator approved script | storyboard | chapter | final
  dd.py build      <ep> [--out=NAME.film.json]   build the film (tools/deepdive/build_film.mjs), then lint it
  dd.py lint       <ep> [--film=F] [--kumiki]    check the built film before rendering (exit 1 on errors)
  dd.py storyboard <ep> [--film=F]               one still per scene, sheets per chapter with lines and prompts
  dd.py render     <ep> [--film=F] [--out=DIR] [--range=A-B] [--jobs=3] [--verify=N]
                                                 render with the shared part cache (only changed parts render)
  dd.py changes    <ep> <old film> <new film>    a short clip of only the scenes that changed
  dd.py library    add <ep> <image id>... | find <words> | use <ep> <library id> [<image id>] | list
  dd.py subs       <ep> source | srt | check     subtitle tracks from the film's caption cues and subs/tr/<lang>.json
  dd.py at         <ep> <m:ss>...                what is on screen at those times (scene, picture, caption)

The renderer is the kumiki-ui worktree in KUMIKI_UI. See docs/how-to-make-deep-dives.md.
"""
import os
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from deepdive import episode, gates  # noqa: E402

KUMIKI = os.environ.get("KUMIKI_UI")


def opts_of(argv):
    args = [a for a in argv if not a.startswith("--")]
    opts = dict(a[2:].split("=", 1) if "=" in a else (a[2:], "1") for a in argv if a.startswith("--"))
    return args, opts


def need_kumiki():
    if not KUMIKI or not Path(KUMIKI, "package.json").exists():
        sys.exit("set KUMIKI_UI to a kumiki-ui worktree (with PRs #719-#722), e.g. KUMIKI_UI=/Users/…/kumiki-ui/source-card-label")
    return Path(KUMIKI)


def main(argv):
    if not argv or argv[0] in ("-h", "--help", "help"):
        print(__doc__)
        return 0
    cmd, rest = argv[0], argv[1:]
    args, opts = opts_of(rest)
    if cmd == "library":
        from deepdive import library
        return library.cli(args, opts)
    if not args:
        sys.exit(f"dd.py {cmd}: name the episode folder")
    ep = episode.load(args[0])
    if cmd == "status":
        rows = gates.status(ep)
        for gate, state, detail in rows:
            print(f"{gate:11} {state:9} {detail}")
        print("next:", gates.next_step(rows))
        return 0
    if cmd == "check":
        from deepdive import checks
        found, summary = checks.run_script(ep)
        print(checks.report(found, summary))
        print("written:", checks.write(ep, found, summary))
        return 1 if any(f["severity"] == "error" for f in found) else 0
    if cmd == "review":
        from deepdive import review
        return review.cli(ep, opts)
    if cmd == "edit":
        from deepdive import script
        if len(args) < 2:
            sys.exit("dd.py edit <ep> <edits.json> [--dry-run]")
        try:
            old, new = script.apply_edits(ep.path("script"), args[1], dry_run="dry-run" in opts)
        except script.ScriptError as e:
            sys.exit(f"dd.py edit: nothing changed: {e}")
        import difflib
        diff = list(difflib.unified_diff(old.split("\n"), new.split("\n"), "script.md", "script.md (edited)", lineterm="", n=0))
        print("\n".join(diff) if diff else "no change")
        print("dry run: script.md not written" if "dry-run" in opts else "script.md written; run dd.py check next")
        return 0
    if cmd == "subs":
        from deepdive import subs
        return subs.cli(ep, args[1:])
    if cmd == "at":
        import json
        from deepdive import subs
        film = json.loads(ep.path("film").read_text())
        for row in subs.at_times(film, args[1:]):
            print(*row[:4], "|", *row[4:])
        return 0
    if cmd == "approve":
        if len(args) < 2:
            sys.exit("dd.py approve <ep> <gate>")
        got = gates.approve(ep, args[1], opts.get("note", ""))
        print(f"{args[1]} approved: {got['file']} {got['sha256'][:12]} at {got['at']}")
        return 0
    if cmd == "build":
        import subprocess
        argv = ["node", str(Path(__file__).resolve().parent / "build_film.mjs"), str(ep.dir)] + ([f"--out={opts['out']}"] if "out" in opts else [])
        if subprocess.run(argv).returncode:
            sys.exit("dd.py build: the film builder failed (see above)")
        cmd, opts = "lint", {"film": str(ep.dir / opts["out"])} if "out" in opts else {}
    if cmd == "lint":
        from deepdive import lint
        found = lint.run(ep, opts.get("film"), need_kumiki() if "kumiki" in opts else None)
        print(lint.report(found))
        out = ep.review_dir / "lint.json"
        out.parent.mkdir(parents=True, exist_ok=True)
        import json
        out.write_text(json.dumps(found, ensure_ascii=False, indent=1) + "\n")
        return 1 if any(f["severity"] == "error" for f in found) else 0
    if cmd == "storyboard":
        from deepdive import storyboard
        return storyboard.cli(ep, need_kumiki(), opts)
    if cmd == "render":
        from deepdive import render
        return render.cli(ep, need_kumiki(), opts)
    if cmd == "changes":
        from deepdive import changes
        if len(args) < 3:
            sys.exit("dd.py changes <ep> <old film> <new film>")
        return changes.cli(ep, need_kumiki(), args[1], args[2], opts)
    sys.exit(f"unknown command {cmd!r}; see dd.py --help")


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except episode.EpisodeError as e:
        sys.exit(f"dd.py: {e}")
