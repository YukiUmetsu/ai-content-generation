"""Script edits, the house-rule checks, subtitles and the review page.  python3 -m unittest discover tools/deepdive/tests"""
import http.client
import json
import tempfile
import threading
import unittest
from pathlib import Path

from helpers import film, make_episode, picture, scene

from deepdive import checks, episode, gates, lint, review, script, storyboard, subs

SCRIPT = """# test

## 0. Intro

| i01 | ヨル | これは12月10日の話。 | これわ、じゅうにがつとおかの話。 | Quote card, tag 「会社発表（2026年12月10日）」 |
| i02 | ハルト | え、本当？ | え、ほんとう？ | close-up |

## 1. 本題

| c101 | ヨル | 種の話です。 | 種の話です。 | card 「スピード」 [short:a] |
| c102 | ヨル | 速さは2.5倍、性能は3倍。 | はやさわ2.5倍、せいのうわ3倍。 | bars [short:a] |
| c103 | ハルト | 2.5倍、3倍！ | 2.5倍、3倍！ | - |
| c104 | ヨル | 未来Aでは、いろんなものが変わる。 | みらいAでわ、いろんなものが変わる。 | - [short:b] |
| c105 | ヨル | 種類と品種。 | 種類と品種。 | - |
| c106 | ヨル | 日本は大きい。 | 日本は大きい。 | - [short:b] |
"""


def episode_with(tmp, text=SCRIPT, rules=None, readings=None):
    d = make_episode(tmp)
    (d / "script.md").write_text(text)
    ch = d.parents[1]
    (ch / "house-rules.json").write_text(json.dumps(rules or {"targetMinutes": 26, "greetings": ["こんにちは"], "showName": "日本が寝てる間のAI話",
                                                              "vagueCardWords": {"スピード": "開発のスピード制限"},
                                                              "vagueSpoken": [{"pattern": "(いろんな|色々な)(もの|物)", "fix": "name them"}]}))
    (ch / "readings.json").write_text(json.dumps(readings or {"kind": "deep-dive-readings", "approved": [],
                                                              "risky": [{"write": "種", "say": "しゅ", "except": ["種類", "品種"]}]}))
    return episode.load(d)


def make_stills(ep):
    """One storyboard still per scene, named as dd.py storyboard names them."""
    f = json.loads(ep.path("film").read_text())
    for r in storyboard.scene_table(f):
        picture(ep.review_dir / "storyboard" / "stills" / f"f{r['still']:06d}.jpg")


def rules_by_line(found):
    return {(f["rule"], f.get("line")) for f in found}


class ScriptParse(unittest.TestCase):
    def test_chapters_and_rows(self):
        doc = script.parse_text(SCRIPT)
        self.assertEqual([(c["n"], c["title"], len(c["lines"])) for c in doc["chapters"]], [(0, "Intro", 2), (1, "本題", 6)])
        ln = script.lines_of(doc)[0]
        self.assertEqual((ln["id"], ln["who"], ln["chapter"]), ("i01", "ヨル", 0))

    def test_a_scene_cell_may_hold_a_bar(self):
        doc = script.parse_text("| a01 | ヨル | x | x | left | right |\n")
        self.assertEqual(script.lines_of(doc)[0]["scene"], "left | right")

    def test_a_short_row_is_refused(self):
        with self.assertRaises(script.ScriptError):
            script.parse_text("| a01 | ヨル | x |\n")


class ScriptEdits(unittest.TestCase):
    def ids(self, text):
        return [ln["id"] for ln in script.lines_of(script.parse_text(text))]

    def test_every_op(self):
        out = script.apply_edits_text(SCRIPT, [
            {"op": "sub", "id": "c101", "col": "subtitle", "from": "種", "to": "生物の種"},
            {"op": "set", "id": "c103", "subtitle": "それ、すごい！", "fish": "それ、すごい！"},
            {"op": "cut", "id": "c105"},
            {"op": "insert_after", "after": "c101", "rows": [{"id": "c101a", "who": "ハルト", "subtitle": "なるほど", "fish": "なるほど", "scene": "-"}]},
            {"op": "move_before", "ids": ["c106"], "before": "c104"},
        ])
        self.assertEqual(self.ids(out), ["i01", "i02", "c101", "c101a", "c102", "c103", "c106", "c104"])
        rows = {ln["id"]: ln for ln in script.lines_of(script.parse_text(out))}
        self.assertEqual(rows["c101"]["subtitle"], "生物の種の話です。")
        self.assertEqual(rows["c101"]["fish"], "種の話です。")
        self.assertEqual(rows["c103"]["subtitle"], "それ、すごい！")
        self.assertIn("## 1. 本題", out)

    def test_sub_once_replaces_only_the_first(self):
        out = script.apply_edits_text(SCRIPT, [{"op": "sub", "id": "c102", "col": "fish", "from": "わ", "to": "は", "once": True}])
        self.assertIn("はやさは2.5倍、せいのうわ3倍。", out)

    def test_a_bad_edit_names_itself_and_changes_nothing(self):
        bad = [
            ([{"op": "sub", "id": "c101", "col": "subtitle", "from": "ない言葉", "to": "x"}], "has no"),
            ([{"op": "cut", "id": "z999"}], "no line"),
            ([{"op": "insert_after", "after": "c101", "rows": [{"id": "c102", "who": "a", "subtitle": "b", "fish": "c", "scene": "d"}]}], "already exists"),
            ([{"op": "insert_after", "after": "c101", "rows": [{"id": "C-1", "who": "a", "subtitle": "b", "fish": "c", "scene": "d"}]}], "must look like"),
            ([{"op": "insert_after", "after": "c101", "rows": [{"id": "c107", "who": "a", "subtitle": "b|c", "fish": "c", "scene": "d"}]}], "may not contain"),
            ([{"op": "insert_after", "after": "c101", "rows": [{"id": "c107", "who": "a"}]}], "needs"),
            ([{"op": "sub", "id": "c101", "col": "id", "from": "c", "to": "d"}], "col must be"),
            ([{"op": "rename"}], "unknown op"),
            ([{"op": "cut"}], "needs"),
        ]
        for edits, says in bad:
            with self.subTest(edits=edits):
                with self.assertRaises(script.ScriptError) as cm:
                    script.apply_edits_text(SCRIPT, [{"op": "cut", "id": "c105"}] + edits)
                self.assertIn("edit 2", str(cm.exception))
                self.assertIn(says, str(cm.exception))

    def test_apply_edits_file_is_all_or_nothing(self):
        with tempfile.TemporaryDirectory() as tmp:
            p, e = Path(tmp) / "script.md", Path(tmp) / "edits.json"
            p.write_text(SCRIPT)
            e.write_text(json.dumps({"kind": "deep-dive-script-edits", "edits": [{"op": "cut", "id": "c105"}, {"op": "cut", "id": "nope1"}]}))
            with self.assertRaises(script.ScriptError):
                script.apply_edits(p, e)
            self.assertEqual(p.read_text(), SCRIPT)
            e.write_text(json.dumps([{"op": "cut", "id": "c105"}]))
            old, new = script.apply_edits(p, e, dry_run=True)
            self.assertEqual(p.read_text(), SCRIPT)
            script.apply_edits(p, e)
            self.assertEqual(p.read_text(), new)
            self.assertNotIn("c105", p.read_text())
            e.write_text(json.dumps({"kind": "other", "edits": []}))
            with self.assertRaises(script.ScriptError):
                script.apply_edits(p, e)


class Checks(unittest.TestCase):
    def run_checks(self, text=SCRIPT, **kw):
        with tempfile.TemporaryDirectory() as tmp:
            return checks.run_script(episode_with(tmp, text, **kw))

    def test_rules_fire_on_the_lines_they_are_about(self):
        found, summary = self.run_checks()
        got = rules_by_line(found)
        for want in [("reading", "c101"), ("times-decimal", "c102"), ("letter", "c104"), ("spoken-date", "i01"), ("filler", "c103"),
                     ("vague-word", "c101"), ("vague-spoken", "c104"), ("particle", "c106"), ("short-mark", "c104"), ("ending", None)]:
            self.assertIn(want, got)
        self.assertNotIn(("reading", "c105"), got)        # 種類 and 品種 are the exceptions
        self.assertNotIn(("opening", None), {(f["rule"], f["line"]) for f in found if f["rule"] == "opening" and "chapter 0" in f["text"]})
        self.assertEqual(found[0]["severity"], "error")    # errors first
        self.assertEqual(summary["lines"], 8)
        self.assertEqual(summary["shorts"]["a"]["from"], "c101")
        self.assertEqual(summary["shorts"]["a"]["to"], "c102")

    def test_an_approved_phrase_is_not_flagged(self):
        found, _ = self.run_checks(readings={"approved": ["2.5倍"], "risky": []})
        self.assertNotIn(("times-decimal", "c102"), rules_by_line(found))

    def test_opening_rules(self):
        text = SCRIPT.replace("## 0. Intro", "## 0. はじめに").replace("これは12月10日の話。", "こんにちは、日本が寝てる間のAI話です。") \
            .replace("Quote card, tag 「会社発表（2026年12月10日）」", "title card")
        found, _ = self.run_checks(text)
        texts = [f["text"] for f in found if f["rule"] == "opening"]
        self.assertTrue(any("chapter 0" in t for t in texts))
        self.assertTrue(any("greeting" in t for t in texts))
        self.assertTrue(any("show's name" in t for t in texts))
        self.assertTrue(any("no dated source" in t for t in texts))

    def test_length_warns_then_errors(self):
        long_line = "あ" * 400
        rows = "\n".join(f"| c{100 + k} | ヨル | x | {long_line} | - |" for k in range(1, 6))
        text = f"## 0. Intro\n\n{rows}\n\n## 1. まとめ\n\n| c201 | ヨル | x | x | - |\n"
        found, summary = self.run_checks(text, rules={"targetMinutes": 6})
        self.assertEqual([f["severity"] for f in found if f["rule"] == "length"], ["warning"])   # ~6.2 min
        found, _ = self.run_checks(text, rules={"targetMinutes": 4})
        self.assertEqual([f["severity"] for f in found if f["rule"] == "length"], ["error"])

    def test_chapter_titles_follow_the_plan(self):
        plan = "| 0 | 0:00 | Intro |\n| 1 | 1:00 | 別の題 |\n| 2 | 5:00 | まとめ |\n"
        found = checks.chapter_titles(script.parse_text(SCRIPT), plan)
        texts = [f["text"] for f in found]
        self.assertEqual(len(found), 2)
        self.assertTrue(any("別の題" in t for t in texts))
        self.assertTrue(any("chapter 2" in t for t in texts))
        self.assertEqual(checks.chapter_titles(script.parse_text(SCRIPT), "| 0 | 0:00 | Intro |\n| 1 | 1:00 | 本 題 |\n"), [])

    def test_a_reaction_with_its_own_point_is_not_filler(self):
        lines = [{"id": "a1", "who": "ヨル", "subtitle": "3倍です", "scene": "-"},
                 {"id": "a2", "who": "ハルト", "subtitle": "3倍なら、ぼくの仕事はどうなるんですか？", "scene": "-"}]
        self.assertEqual(checks.fillers(lines, checks.DEFAULT_RULES), [])

    def test_card_words_in_the_built_film(self):
        f = film([scene("s001", overlays=[{"id": "o1", "kind": "list", "at": 30, "items": [{"text": "① スピード"}, {"text": "富の分け方"}]}])])
        got = checks.card_words(f, {"vagueCardWords": {"スピード": "開発のスピード制限"}})
        self.assertEqual([(x["rule"], x["scene"], x["at"]) for x in got], [("vague-word", "s001", 1.0)])


class ShortMarks(unittest.TestCase):
    def test_a_publish_item_can_name_its_script_mark(self):
        import make_publish
        with tempfile.TemporaryDirectory() as tmp:
            ep = episode_with(tmp)
            self.assertEqual(make_publish.short_lines(str(ep.dir), {"id": "x", "mark": "a"}), ["c101", "c102"])
            self.assertEqual(make_publish.short_lines(str(ep.dir), {"id": "x", "lines": ["i01", "i02"]}), ["i01", "i02"])
            with self.assertRaises(SystemExit):
                make_publish.short_lines(str(ep.dir), {"id": "x", "mark": "missing"})


class LintAdditions(unittest.TestCase):
    def test_still_stretches(self):
        f = film([scene("s001", frames=300, overlays=[{"id": "o", "kind": "board", "at": 30}]), scene("s002", frames=60)])
        got = lint.still_stretches(f, 6)
        self.assertEqual([(x["scene"], round(x["at"], 1)) for x in got], [("s001", 1.0)])
        self.assertEqual(lint.still_stretches(f, 10), [])

    def test_caption_width(self):
        f = film([scene("s001", overlays=[{"id": "o", "kind": "screenshot", "at": 0, "rect": {"x": 0, "y": 0, "width": .3, "height": .3},
                                           "caption": "とても長いキャプションがここに入っていてカードに収まらない"}])])
        self.assertEqual([x["rule"] for x in lint.caption_width(f)], ["caption-width"])
        f["scenes"][0]["content"]["overlays"][0]["caption"] = "短い"
        self.assertEqual(lint.caption_width(f), [])


class Subtitles(unittest.TestCase):
    def test_source_srt_and_check(self):
        with tempfile.TemporaryDirectory() as tmp:
            ep = episode.load(make_episode(tmp))
            cues = [{"id": "a01-1", "startFrame": 0, "endFrame": 30, "text": "こんにちは、", "speaker": "yoru"},
                    {"id": "a01-2", "startFrame": 30, "endFrame": 60, "text": "世界", "speaker": "yoru"},
                    {"id": "a02-1", "startFrame": 90, "endFrame": 150, "text": "はい", "speaker": "haruto"}]
            ep.path("film").write_text(json.dumps(film([scene("s001", frames=180)], cues)))
            (ep.channel / "show.json").write_text(json.dumps({"hosts": {"a": {"pack": "yoru", "who": "ヨル"}, "b": {"pack": "haruto", "who": "ハルト"}}}))
            s = subs.Subs(ep)
            s.source()
            src = json.loads((ep.dir / "subs" / "source.json").read_text())
            self.assertEqual([(ln["id"], ln["speaker"], len(ln["cues"])) for ln in src["lines"]], [("a01", "ヨル", 2), ("a02", "ハルト", 1)])
            tr = ep.dir / "subs" / "tr"
            tr.mkdir()
            (tr / "en.json").write_text(json.dumps({"lang": "en", "lines": {"a01": ["Hello,", "world"], "a02": ["Yes"]}}))
            (tr / "ko.json").write_text(json.dumps({"lang": "ko", "lines": {"a01": ["Hello", "world"], "a02": ["Yes"]}}))
            s.srt()
            en = (ep.dir / "subs" / "out" / "t.en.srt").read_text()
            self.assertIn("00:00:00,000 --> 00:00:01,000\nHello,", en)
            self.assertIn("world", en)
            self.assertTrue((ep.dir / "subs" / "out" / "t.ja.srt").exists())
            self.assertEqual(dict(s.check()), {"en": [], "ko": ["a01: no hangul text", "a02: no hangul text"]})   # Korean in Latin letters

    def test_at_times(self):
        f = film([scene("s001", frames=90), scene("s002", frames=90)], [{"id": "a01-1", "startFrame": 100, "endFrame": 150, "text": "x"}])
        got = subs.at_times(f, ["0:04"])
        self.assertIn("s002", got[0])


class ReviewPage(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.ep = episode_with(self.tmp.name)
        r = self.ep.review_dir
        make_stills(self.ep)
        (r / "outline.json").write_text(json.dumps({"angle": "a", "whyNow": "b", "chapters": [{"n": 0, "title": "Intro"}],
                                                    "packaging": [{"title": "t1"}, {"title": "t2"}, {"title": "t3"}]}))
        self.rv = review.Review(self.ep)

    def tearDown(self):
        self.tmp.cleanup()

    def stage(self, st, sid):
        return next(s for s in st["stages"] if s["id"] == sid)

    def test_state_lists_each_stage(self):
        st = self.rv.state()
        self.assertEqual([s["id"] for s in st["stages"]], ["outline", "script", "pictures", "storyboard", "final", "publish"])
        self.assertEqual([i["id"] for i in self.stage(st, "outline")["items"]],
                         ["outline:angle", "outline:chapters", "outline:packaging-1", "outline:packaging-2", "outline:packaging-3"])
        script_items = self.stage(st, "script")["items"]
        self.assertEqual(script_items[0]["kind"], "script-overview")
        page = next(i for i in script_items if i["kind"] == "script-page" and i["data"]["chapter"] == 1)
        flags = {ln["id"]: [f["rule"] for f in ln["flags"]] for ln in page["data"]["lines"]}
        self.assertIn("times-decimal", flags["c102"])
        self.assertTrue(all(len(i["data"]["lines"]) <= review.PAGE_LINES for i in script_items[1:]))
        self.assertEqual([i["id"] for i in self.stage(st, "storyboard")["items"]], ["storyboard:s001"])
        self.assertIn("render", self.stage(st, "final")["todo"])
        self.assertEqual(self.stage(st, "script")["gateState"], "open")
        self.assertEqual(len(self.rv.media), 1)

    def test_pictures_are_the_ones_the_shot_plan_uses(self):
        sc = self.ep.dir / "scenes"
        picture(sc / "img" / "kept.png")
        picture(sc / "img" / "dropped.png")
        (sc / "images.json").write_text(json.dumps({"images": [
            {"id": "kept", "first_line": "c101", "chosen_file": "img/kept.png"},
            {"id": "dropped", "first_line": "c102", "chosen_file": "img/dropped.png"}]}))
        ids = lambda: [i["id"] for i in self.stage(self.rv.state(), "pictures")["items"]]
        self.assertEqual(ids(), ["pictures:kept", "pictures:dropped"])    # no shot plan yet: every chosen picture
        (sc / "shots.json").write_text(json.dumps({"shots": [{"id": "s001", "image": "kept", "plate": None}]}))
        self.assertEqual(ids(), ["pictures:kept"])

    def test_a_verdict_is_tied_to_what_was_shown(self):
        it = self.stage(self.rv.state(), "outline")["items"][0]
        with self.assertRaises(ValueError):
            self.rv.save_decision(it["id"], "0" * 64, "ok")
        with self.assertRaises(KeyError):
            self.rv.save_decision("outline:nope", it["sha"], "ok")
        with self.assertRaises(ValueError):
            self.rv.save_decision(it["id"], it["sha"], "maybe")
        self.rv.save_decision(it["id"], it["sha"], "change", "  もっと新しい角度  ", now="2026-12-17T10:00:00")
        self.assertEqual(self.rv.decisions()["items"][it["id"]]["note"], "もっと新しい角度")
        self.assertEqual(self.rv.notes(), ["[outline] Angle\n    もっと新しい角度"])
        (self.ep.review_dir / "outline.json").write_text(json.dumps({"angle": "changed"}))
        self.assertIn("changed since this note", self.rv.notes()[0])
        self.rv.save_decision(it["id"], self.stage(self.rv.state(), "outline")["items"][0]["sha"], "clear")
        self.assertEqual(self.rv.decisions()["items"], {})

    def test_a_note_whose_item_is_gone_is_kept_until_removed(self):
        self.rv.save_general("x")    # writes decisions.json
        doc = self.rv.decisions()
        doc["items"]["script:1-c999"] = {"sha": "old", "verdict": "change", "note": "読み方を直す", "title": "1. Old page"}
        self.rv._write_decisions(doc)
        gone = [n for n in self.rv.notes() if "gone from the page" in n]
        self.assertEqual(gone, ["[script] 1. Old page  (gone from the page since this note: check whether it is done)\n    読み方を直す"])
        with self.assertRaises(KeyError):
            self.rv.save_decision("script:1-c000", "", "clear")     # never noted: still unknown
        with self.assertRaises(KeyError):
            self.rv.save_decision("script:1-c999", "", "ok")        # only clearing works on a gone item
        self.assertIsNone(self.rv.save_decision("script:1-c999", "", "clear"))
        self.assertNotIn("script:1-c999", self.rv.decisions()["items"])

    def test_overall_note(self):
        self.assertEqual(self.rv.state()["general"], {})
        self.rv.save_general("  全体的にテンポが遅い  ", now="2026-12-17T10:00:00")
        self.assertEqual(self.rv.state()["general"]["note"], "全体的にテンポが遅い")
        self.assertEqual(self.rv.notes()[0], "[overall]\n    全体的にテンポが遅い")
        self.rv.save_general("")
        self.assertEqual(self.rv.state()["general"], {})
        self.assertEqual(self.rv.notes(), [])

    def test_approve_needs_every_item_ok(self):
        with self.assertRaises(ValueError):
            self.rv.approve("outline")                 # no gate
        with self.assertRaises(ValueError):
            self.rv.approve("final")                   # nothing to approve
        items = self.stage(self.rv.state(), "storyboard")["items"]
        with self.assertRaises(ValueError):
            self.rv.approve("storyboard")
        for it in items:
            self.rv.save_decision(it["id"], it["sha"], "ok")
        self.rv.approve("storyboard")
        self.assertEqual(dict((g, s) for g, s, _ in gates.status(self.ep))["storyboard"], "approved")

    def test_text_pages(self):
        text = "■ A\n" + "\n".join("x" * 100 for _ in range(30)) + "\n■ B\nshort"
        pages = review.text_pages(text, 1500)
        self.assertGreater(len(pages), 2)
        self.assertTrue(all(len(p) <= 1500 + 2 for p in pages))
        self.assertEqual("".join(pages).replace("\n", ""), text.replace("\n", ""))
        self.assertEqual(review.text_pages("■ A\nfoo\n■ B\nbar"), ["■ A\nfoo\n\n■ B\nbar"])


class ReviewServer(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        cls.ep = episode_with(cls.tmp.name)
        make_stills(cls.ep)
        got = threading.Event()

        def ready(httpd, url, token):
            cls.httpd, cls.token = httpd, token
            cls.port = httpd.server_address[1]
            got.set()

        cls.thread = threading.Thread(target=review.serve, args=(cls.ep, 0, False, ready), daemon=True)
        cls.thread.start()
        got.wait(5)

    @classmethod
    def tearDownClass(cls):
        cls.httpd.shutdown()
        cls.thread.join(5)
        cls.tmp.cleanup()

    def req(self, method, path, body=None, headers=None, host=None):
        c = http.client.HTTPConnection("127.0.0.1", self.port, timeout=10)
        h = {"Host": host or f"127.0.0.1:{self.port}"}
        h.update(headers or {})
        c.request(method, path, body=body, headers=h)
        r = c.getresponse()
        data = r.read()
        c.close()
        return r.status, data, r

    def api(self, path, body):
        return self.req("POST", path, json.dumps(body).encode(), {"X-Review-Token": self.token, "Content-Type": "application/json"})

    def test_page_and_api_need_the_token(self):
        self.assertEqual(self.req("GET", "/")[0], 403)
        self.assertEqual(self.req("GET", "/?t=wrong")[0], 403)
        code, body, r = self.req("GET", f"/?t={self.token}")
        self.assertEqual(code, 200)
        self.assertIn("default-src 'none'", r.getheader("Content-Security-Policy"))
        self.assertEqual(self.req("GET", f"/api/state?t={self.token}")[0], 403)     # the API wants the header, not the URL
        self.assertEqual(self.req("GET", "/api/state", headers={"X-Review-Token": self.token})[0], 200)

    def test_other_hosts_are_refused(self):
        self.assertEqual(self.req("GET", f"/?t={self.token}", host=f"evil.example:{self.port}")[0], 403)
        self.assertEqual(self.req("POST", "/api/verdict", b"{}", {"X-Review-Token": self.token, "Content-Type": "application/json"},
                                  host="evil.example")[0], 403)

    def test_media_only_for_current_items_with_ranges(self):
        st = json.loads(self.req("GET", "/api/state", headers={"X-Review-Token": self.token})[1])
        mid = next(s for s in st["stages"] if s["id"] == "storyboard")["items"][0]["media"][0]
        self.assertEqual(self.req("GET", f"/media/{mid}")[0], 403)
        self.assertEqual(self.req("GET", f"/media/{'0' * 16}?t={self.token}")[0], 404)
        self.assertEqual(self.req("GET", f"/media/../../etc/passwd?t={self.token}")[0], 404)
        code, data, r = self.req("GET", f"/media/{mid}?t={self.token}")
        self.assertEqual(code, 200)
        self.assertEqual(r.getheader("Content-Type"), "image/jpeg")
        code, part, r = self.req("GET", f"/media/{mid}?t={self.token}", headers={"Range": "bytes=0-9"})
        self.assertEqual((code, part, r.getheader("Content-Range")), (206, data[:10], f"bytes 0-9/{len(data)}"))
        code, part, _ = self.req("GET", f"/media/{mid}?t={self.token}", headers={"Range": "bytes=-5"})
        self.assertEqual((code, part), (206, data[-5:]))
        self.assertEqual(self.req("GET", f"/media/{mid}?t={self.token}", headers={"Range": f"bytes={len(data)}-"})[0], 416)

    def test_post_errors(self):
        self.assertEqual(self.req("POST", "/api/verdict", b"{}", {"Content-Type": "application/json"})[0], 403)
        self.assertEqual(self.req("POST", "/api/verdict", b"{}", {"X-Review-Token": self.token, "Content-Type": "text/plain"})[0], 415)
        self.assertEqual(self.req("POST", "/api/verdict", b"{not json", {"X-Review-Token": self.token, "Content-Type": "application/json"})[0], 400)
        self.assertEqual(self.api("/api/verdict", [1, 2])[0], 400)
        self.assertEqual(self.api("/api/verdict", {"id": "x"})[0], 400)
        self.assertEqual(self.api("/api/verdict", {"id": "outline:nope", "sha": "x", "verdict": "ok"})[0], 400)
        self.assertEqual(self.api("/api/verdict", {"id": "storyboard:s001", "sha": "stale", "verdict": "ok"})[0], 409)
        self.assertEqual(self.req("POST", "/api/verdict", b"x" * 70000, {"X-Review-Token": self.token, "Content-Type": "application/json"})[0], 413)

    def test_a_broken_decisions_file_is_reported(self):
        f = self.ep.review_dir / "decisions.json"
        before = f.read_bytes() if f.exists() else None
        try:
            f.write_text("{broken")
            code, body, _ = self.req("GET", "/api/state", headers={"X-Review-Token": self.token})
            self.assertEqual(code, 500)
            self.assertIn("JSONDecodeError", json.loads(body)["error"])
            self.assertEqual(self.api("/api/general", {"note": "x"})[0], 409)   # a JSON error is a ValueError
        finally:
            f.write_bytes(before) if before is not None else f.unlink()

    def test_overall_note_api(self):
        code, body, _ = self.api("/api/general", {"note": "もっと短く"})
        self.assertEqual((code, json.loads(body)["general"]["note"]), (200, "もっと短く"))
        self.assertEqual(self.api("/api/general", {})[0], 400)
        self.assertEqual(self.api("/api/general", {"note": ""})[0], 200)

    def test_verdict_then_approve(self):
        st = json.loads(self.req("GET", "/api/state", headers={"X-Review-Token": self.token})[1])
        it = next(s for s in st["stages"] if s["id"] == "storyboard")["items"][0]
        self.assertEqual(self.api("/api/approve", {"stage": "storyboard"})[0], 409)
        code, body, _ = self.api("/api/verdict", {"id": it["id"], "sha": it["sha"], "verdict": "ok"})
        self.assertEqual(code, 200)
        self.assertEqual(json.loads(body)["decision"]["verdict"], "ok")
        self.assertEqual(self.api("/api/approve", {"stage": "storyboard"})[0], 200)
        self.assertEqual(dict((g, s) for g, s, _ in gates.status(self.ep))["storyboard"], "approved")


if __name__ == "__main__":
    unittest.main()
