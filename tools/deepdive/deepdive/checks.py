"""House-rule checks on the words: the script before voicing (dd.py check) and lines.json after it (dd.py lint).

Each rule comes from a review where the creator sent the same thing back. A finding has the lint shape
{rule, severity, scene, at, text, fix} plus "line", the script line it is about (None for the whole episode).

  reading        a spelling Fish has misread before (channel readings.json: 種 = しゅ, 側 = がわ, 生物学…)
  fish-reading   a number + counter whose reading changes (3月 さんつき, 4章 ししょう) — from lint
  letter         a lone Latin letter in the Fish text (ep2: 未来A was read "AI"); write エー, ビー…
  times-decimal  a decimal before 倍 (ep2: 1.1倍 came out "1.1米"); write いってんいちばい
  wawa           two わ touching (ep2 m04: Fish swallowed one of them); reword
  particle       a particle は / へ left in the Fish text (Fish says "ha" / "he"); write わ / え
  spoken-date    an exact month + day in the voice (ep2: くがつにじゅうくにち sounded off); the tag on screen keeps the date
  filler         a short reaction line that only repeats numbers just said (ep2 review 2: ハルト counting 5、10、20〜30)
  vague-word     a card word the creator found too vague (スピード, 持ち分, 国と国, 言葉); name the thing
  vague-spoken   a vague spoken phrase (いろんなもの)
  acronym        first use of an acronym without its English and Japanese names — from lint
  opening        chapter 0 is not "Intro", a greeting or the show name before the hook, no dated source on the first line
  ending         the last chapter has no まとめ
  chapter-title  a script chapter title that differs from the plan's chapter table
  length         estimated film length over the target (house-rules.json targetMinutes)
  short-mark     a [short:name] mark whose lines are not one run
"""
import json
import re
from pathlib import Path

from . import lint, script as scriptmod

TAG = re.compile(r"\[[^\]]*\]")
NOT_SPOKEN = re.compile(r"[\s、。！？!?「」『』…—–\-・,.\"“”'’（）()〜~:：;；/]")
LETTER = re.compile(r"(?<![A-Za-zＡ-Ｚａ-ｚ])[A-ZＡ-Ｚ](?![A-Za-zＡ-Ｚａ-ｚ])")
TIMES_DECIMAL = re.compile(r"[0-9０-９]+[.．][0-9０-９]+\s*倍")
WAWA = re.compile(r"わ\s?わ")
# A kanji or katakana word, then は, then a kanji, katakana, quote or punctuation: は is the particle (日本は大きい, AIは、).
PARTICLE_HA = re.compile(r"(?:(?<=[一-龥々ァ-ヶーA-Za-z0-9）」])|では|には|とは|からは|までは|より)は(?=[、。？！\s一-龥々ァ-ヶ「A-Za-z0-9])")
PARTICLE_HE = re.compile(r"(?<=[一-龥々ァ-ヶー])へ(?=[、。\s一-龥々ァ-ヶ「]|の)")
DAY_KANA = "ついたち|ふつか|みっか|よっか|いつか|むいか|なのか|ようか|ここのか|とおか|はつか|[ぁ-ん]{2,10}?にち"
KANA_MONTH = "(?:じゅう(?:いち|に)?|いち|に|さん|し|ご|ろく|しち|はち|く)がつ"
SPOKEN_DATE = re.compile(r"(?:[0-9０-９]+月|" + KANA_MONTH + ")(?:[0-9０-９]+日|" + DAY_KANA + ")")
NUMBER = re.compile(r"[0-9０-９]+")
QUOTED = re.compile(r"「([^」]{1,14})」")
SHORT_MARK = re.compile(r"\[short:([\w-]+)\]")
PLAN_ROW = re.compile(r"^\|\s*(\d+)\s*\|\s*\d+:\d{2}\s*\|\s*(.+?)\s*\|")
CARD_STRIP = re.compile(r"[\s①-⑳0-9０-９.．、。・:：*「」]")

DEFAULT_RULES = {"targetMinutes": 26, "charsPerSecond": 5.6, "filmFactor": 1.044, "reactor": "ハルト", "fillerMaxChars": 30,
                 "showName": "", "greetings": [], "vagueCardWords": {}, "vagueSpoken": [], "stillSeconds": 6}


def finding(rule, severity, line, text, fix, scene=None, at=0):
    f = lint.finding(rule, severity, scene, at, text, fix)
    f["line"] = line
    return f


def plain(text):
    return re.sub(r"\*\*", "", text or "")


def spoken_chars(fish):
    return len(NOT_SPOKEN.sub("", TAG.sub("", fish or "")))


def channel_json(ep, name, default):
    p = ep.channel / name
    return json.loads(p.read_text()) if p.exists() else default


def house_rules(ep):
    return dict(DEFAULT_RULES, **channel_json(ep, "house-rules.json", {}))


def approved_in(fish, matched, approved):
    return any(matched in a and a in fish for a in approved)


# ------------------------------------------------------------------------------------------------------------------- per line

def readings(lines, doc):
    out, approved = [], doc.get("approved", [])
    for ln in lines:
        fish = TAG.sub("", ln.get("fish") or "")
        for r in doc.get("risky", []):
            w = r["write"]
            for m in re.finditer(re.escape(w), fish):
                ok_words = [e for e in r.get("except", []) if w in e]
                covered = any(_covers(fish, m.start(), m.end(), e) for e in ok_words)
                if covered or approved_in(fish, w, approved):
                    continue
                ctx = fish[max(0, m.start() - 4):m.end() + 4]
                out.append(finding("reading", "error", ln["id"], f"line {ln['id']}: 「{ctx}」 has {w}, which Fish has misread ({r.get('why', '')})",
                                   f"write {r['say']} in the Fish text, or listen and add the phrase to readings.json approved"))
                break
    return out


def _covers(text, a, b, word):
    """Whether an occurrence of word in text spans text[a:b]."""
    return any(text.startswith(word, s) for s in range(max(0, b - len(word)), a + 1))


def fish_rules(lines, approved=()):
    out = []
    for ln in lines:
        fish = TAG.sub("", ln.get("fish") or "")
        lid = ln["id"]
        for m in LETTER.finditer(fish):
            if not approved_in(fish, m.group(0), approved):
                out.append(finding("letter", "error", lid, f"line {lid}: Fish text has the lone letter 「{m.group(0)}」 (ep2: 未来A was read \"AI\")",
                                   "spell it in katakana in the Fish text (エー, ビー, シー, ディー); the subtitle keeps the letter"))
        for m in TIMES_DECIMAL.finditer(fish):
            if not approved_in(fish, m.group(0), approved):
                out.append(finding("times-decimal", "error", lid, f"line {lid}: 「{m.group(0)}」 (ep2: 1.1倍 came out \"1.1米\")",
                                   "write the reading in kana, e.g. いってんいちばい, or listen and add it to readings.json approved"))
        if WAWA.search(fish):
            out.append(finding("wawa", "error", lid, f"line {lid}: two わ touch (「{WAWA.search(fish).group(0)}」); Fish swallows one",
                               "reword so the two わ do not meet (move the topic, or use が/も)"))
        for rx, said, name in ((PARTICLE_HA, "わ", "は"), (PARTICLE_HE, "え", "へ")):
            m = rx.search(fish)
            if m and not approved_in(fish, fish[max(0, m.start() - 2):m.end() + 1], approved):
                ctx = fish[max(0, m.start() - 4):m.end() + 3]
                out.append(finding("particle", "warning", lid, f"line {lid}: 「{ctx}」 may be the particle {name} left as {name} (Fish says it as written)",
                                   f"write the particle as {said} in the Fish text (これわ, 東京え); a word that is spelled with {name} stays"))
        m = SPOKEN_DATE.search(fish)
        if m and not approved_in(fish, m.group(0), approved):
            out.append(finding("spoken-date", "warning", lid, f"line {lid}: the voice says the exact date 「{m.group(0)}」",
                               "say the month or 「先週」 and let the tag on screen carry the exact date (ep2 review 2)"))
    return out


def fillers(lines, rules):
    out = []
    reactor, limit = rules.get("reactor"), rules.get("fillerMaxChars", 30)
    for k, ln in enumerate(lines):
        if ln.get("who") != reactor or k == 0:
            continue
        sub = plain(ln.get("subtitle"))
        nums = NUMBER.findall(sub)
        # A filler is mostly the numbers themselves: little is left once they, their units and punctuation are gone.
        rest = NOT_SPOKEN.sub("", re.sub(r"[0-9０-９.．%％]+|倍|約|以上|くらい|も", "", sub))
        if not nums or len(sub) > limit or len(rest) > 8:
            continue
        before = set(n for p in lines[max(0, k - 2):k] for n in NUMBER.findall(plain(p.get("subtitle")) + (p.get("scene") or "")))
        if set(nums) <= before:
            out.append(finding("filler", "warning", ln["id"], f"line {ln['id']}: {reactor} only repeats numbers just said: 「{sub}」",
                               "cut it, or give the reaction its own point (a question the next line answers, what it means for the viewer)"))
    return out


def vague(lines, rules):
    out = []
    words = rules.get("vagueCardWords", {})
    for ln in lines:
        for m in QUOTED.finditer(ln.get("scene") or ""):
            card = CARD_STRIP.sub("", m.group(1))
            if card in words:
                out.append(finding("vague-word", "warning", ln["id"], f"line {ln['id']}: card word 「{m.group(1)}」 is too vague on its own",
                                   f"name the thing, e.g. 「{words[card]}」 (ep2 review 3)"))
        for v in rules.get("vagueSpoken", []):
            m = re.search(v["pattern"], plain(ln.get("subtitle")))
            if m:
                out.append(finding("vague-spoken", "warning", ln["id"], f"line {ln['id']}: 「{m.group(0)}」 does not say what it is", v.get("fix", "name it")))
    return out


def card_words(film, rules):
    """Film overlays whose whole text (or a list item) is one of the vague card words. lint runs this on the built film."""
    words = rules.get("vagueCardWords", {})
    starts, fps = lint.scene_starts(film)
    out = []
    for s in film["scenes"]:
        for o in (s.get("content") or {}).get("overlays", []):
            texts = list(o.get("lines") or []) + [i.get("text", "") if isinstance(i, dict) else str(i) for i in o.get("items", [])]
            texts += [o[k] for k in ("term", "title", "text") if isinstance(o.get(k), str)]
            for t in texts:
                card = CARD_STRIP.sub("", plain(t))
                if card in words:
                    out.append(finding("vague-word", "error", None, f"{o.get('kind')} card 「{t}」 is too vague on its own",
                                       f"name the thing, e.g. 「{words[card]}」 (ep2 review 3)", s["id"], starts[s["id"]] + o.get("at", 0) / fps))
    return out


# --------------------------------------------------------------------------------------------------------------- whole episode

def opening(doc, rules):
    chs = doc["chapters"]
    out = []
    if not chs:
        return [finding("opening", "error", None, "the script has no chapters", "write `## 0. Intro` and its table")]
    if chs[0]["n"] != 0 or chs[0]["title"].strip() != "Intro":
        out.append(finding("opening", "error", None, f"chapter 0 is 「{chs[0]['title']}」", "call the first chapter `## 0. Intro` (the creator's word for it)"))
    first = scriptmod.lines_of(doc)[:3]
    for ln in first:
        text = plain(ln.get("subtitle"))
        for g in rules.get("greetings", []):
            if g in text:
                out.append(finding("opening", "warning", ln["id"], f"line {ln['id']}: a greeting (「{g}」) before the hook",
                                   "open on the hook at 0:00 (the strongest dated source); greet after it"))
        if rules.get("showName") and rules["showName"] in text:
            out.append(finding("opening", "warning", ln["id"], f"line {ln['id']}: the show's name comes in the first three lines",
                               "put the title card after the hook and the question it opens"))
    if first and not re.search(r"(19|20)\d\d年|\d+月\d+日", first[0].get("scene") or ""):
        out.append(finding("opening", "warning", first[0]["id"], f"line {first[0]['id']}: the first line's scene shows no dated source",
                           "open at 0:00 with the strongest source card and its date on screen (ep2 review 1)"))
    if "まとめ" not in chs[-1]["title"] and not any("まとめ" in c["title"] for c in chs[-2:]):
        out.append(finding("ending", "warning", None, f"the last chapter 「{chs[-1]['title']}」 has no まとめ",
                           "end with a voiced まとめ of 4-6 earned insights"))
    return out


def chapter_titles(doc, plan_text):
    plan = {int(m.group(1)): m.group(2) for ln in plan_text.split("\n") if (m := PLAN_ROW.match(ln))}
    if not plan:
        return []
    norm = lambda t: re.sub(r"[\s　＋+＆&]", "", t)  # noqa: E731
    out = []
    for ch in doc["chapters"]:
        if ch["n"] is None:
            continue
        want = plan.get(ch["n"])
        if want is None:
            out.append(finding("chapter-title", "error", None, f"chapter {ch['n']} 「{ch['title']}」 is not in the plan's chapter table",
                               "add it to the plan, or renumber the script"))
        elif norm(want) != norm(ch["title"]):
            out.append(finding("chapter-title", "error", None, f"chapter {ch['n']} is 「{ch['title']}」 in the script but 「{want}」 in the plan",
                               "make them the same; the chapter card and the description's chapters use the plan"))
    for n in sorted(set(plan) - {c["n"] for c in doc["chapters"]}):
        out.append(finding("chapter-title", "error", None, f"the plan's chapter {n} 「{plan[n]}」 has no lines in the script",
                           "write it or remove it from the plan"))
    return out


def estimate(lines, rules):
    """Estimated film seconds for the lines: Fish characters / chars per second × film factor."""
    return sum(spoken_chars(ln.get("fish")) for ln in lines) / rules["charsPerSecond"] * rules["filmFactor"]


def length(doc, rules):
    secs = estimate(scriptmod.lines_of(doc), rules)
    target = rules["targetMinutes"] * 60
    if secs <= target:
        return []
    sev = "error" if secs > target * 1.15 else "warning"
    per = sorted(((estimate(c["lines"], rules), c) for c in doc["chapters"]), key=lambda x: -x[0])[:3]
    longest = ", ".join(f"{c['n']}. {c['title']} {s / 60:.1f} min" for s, c in per)
    return [finding("length", sev, None, f"estimated {secs / 60:.1f} min, over the {rules['targetMinutes']} min target (longest: {longest})",
                    "cut before voicing: a line that repeats the screen, a second example of the same point, a reaction with no new point")]


def short_marks(doc):
    """{name: [line ids]} for the [short:name] marks in the scene column, in script order."""
    got = {}
    for ln in scriptmod.lines_of(doc):
        for m in SHORT_MARK.finditer(ln.get("scene") or ""):
            got.setdefault(m.group(1), []).append(ln["id"])
    return got


def shorts_findings(doc):
    order = [ln["id"] for ln in scriptmod.lines_of(doc)]
    out = []
    for name, ids in short_marks(doc).items():
        a, b = order.index(ids[0]), order.index(ids[-1])
        if order[a:b + 1] != ids:
            gap = [i for i in order[a:b + 1] if i not in ids]
            out.append(finding("short-mark", "error", ids[0], f"[short:{name}] marks {ids[0]}…{ids[-1]} but skips {', '.join(gap[:4])}",
                               "a Short is one run of lines; mark every line in it, or split it into two Shorts"))
    return out


def lines_findings(lines, ep, rules=None):
    """Every per-line text rule. Used by both dd.py check (script rows) and dd.py lint (lines.json)."""
    rules = rules or house_rules(ep)
    rd = channel_json(ep, "readings.json", {})
    approved = rd.get("approved", [])
    found = readings(lines, rd) + fish_rules(lines, approved) + fillers(lines, rules) + vague(lines, rules)
    for f in lint.fish_reading(lines, approved):
        f["line"] = _line_of(f)
        found.append(f)
    return found


def _line_of(f):
    m = re.match(r"line (\S+?):", f["text"])
    return m.group(1) if m else None


def run_script(ep):
    """dd.py check: every rule on the script, before any voice is made. Returns (findings, summary)."""
    doc = scriptmod.parse(ep.path("script"))
    rules = house_rules(ep)
    lines = scriptmod.lines_of(doc)
    found = lines_findings(lines, ep, rules)
    glossary = channel_json(ep, "glossary.json", {})
    for f in lint.acronyms(lines, {ln["id"]: [ln.get("scene") or ""] for ln in lines}, glossary):
        f["line"] = _line_of(f)
        found.append(f)
    found += opening(doc, rules) + length(doc, rules) + shorts_findings(doc)
    plan = ep.path("plan")
    if plan.exists():
        found += chapter_titles(doc, plan.read_text(encoding="utf-8"))
    order = {ln["id"]: k for k, ln in enumerate(lines)}
    found.sort(key=lambda f: (f["severity"] != "error", order.get(f.get("line"), -1), f["rule"]))
    summary = {"lines": len(lines), "minutes": round(estimate(lines, rules) / 60, 1), "targetMinutes": rules["targetMinutes"],
               "chapters": [{"n": c["n"], "title": c["title"], "lines": len(c["lines"]), "minutes": round(estimate(c["lines"], rules) / 60, 1)}
                            for c in doc["chapters"]],
               "shorts": {k: {"from": v[0], "to": v[-1], "lines": len(v),
                              "seconds": round(estimate([ln for ln in lines if ln["id"] in v], rules), 0)} for k, v in short_marks(doc).items()}}
    return found, summary


def report(found, summary):
    rows = [f"{summary['lines']} lines, about {summary['minutes']} min (target {summary['targetMinutes']})"]
    for c in summary["chapters"]:
        rows.append(f"  {c['n']:>2}. {c['title']}  {c['lines']} lines, {c['minutes']} min")
    for k, v in summary["shorts"].items():
        rows.append(f"  short {k}: {v['from']}…{v['to']} ({v['lines']} lines, ~{v['seconds']:.0f} s)")
    rows.append(lint.report(found))
    return "\n".join(rows)


def write(ep, found, summary):
    out = Path(ep.review_dir) / "check.json"
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps({"summary": summary, "findings": found}, ensure_ascii=False, indent=1) + "\n")
    return out
