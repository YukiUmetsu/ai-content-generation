"""Gates and lint.  python3 -m unittest discover tools/deepdive/tests"""
import json
import shutil
import tempfile
import unittest
from pathlib import Path

from helpers import make_episode, scene

from deepdive import episode, gates, imaging, lint

LEFT = {"x": .05, "y": .2, "width": .3, "height": .3}    # over the dark half
RIGHT = {"x": .65, "y": .2, "width": .3, "height": .3}   # over the light half


class Gates(unittest.TestCase):
    def test_approval_goes_stale_when_the_input_changes(self):
        with tempfile.TemporaryDirectory() as tmp:
            ep = episode.load(make_episode(tmp))
            self.assertEqual([s for _, s, _ in gates.status(ep)], ["open"] * 4)
            gates.approve(ep, "script", "ok", now="2026-12-16T10:00:00")
            gates.approve(ep, "storyboard", now="2026-12-16T10:00:00")
            self.assertEqual([s for _, s, _ in gates.status(ep)], ["approved", "approved", "open", "open"])
            (ep.dir / "script.md").write_text("| a01 | ヨル | 変更 | へんこう | - |\n")
            rows = gates.status(ep)
            self.assertEqual(rows[0][1], "stale")
            self.assertIn("changed after the approval", rows[0][2])
            self.assertTrue(gates.next_step(rows).startswith("script:"))

    def test_a_redrawn_picture_makes_the_film_gates_stale(self):
        from helpers import picture
        with tempfile.TemporaryDirectory() as tmp:
            ep = episode.load(make_episode(tmp))
            gates.approve(ep, "storyboard", now="2026-12-16T10:00:00")
            self.assertEqual(gates.status(ep)[1][1], "approved")
            picture(ep.dir / "scenes" / "img" / "pic.png", left=(200, 30, 30))   # same name, new drawing
            row = gates.status(ep)[1]
            self.assertEqual(row[1], "stale")
            self.assertIn("picture", row[2])

    def test_unknown_gate_and_missing_input_are_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            ep = episode.load(make_episode(tmp))
            with self.assertRaises(ValueError):
                gates.approve(ep, "thumbnail")
            (ep.dir / "t.film.json").unlink()
            with self.assertRaises(FileNotFoundError):
                gates.approve(ep, "final")

    def test_episode_json_must_be_a_v1_deep_dive(self):
        with tempfile.TemporaryDirectory() as tmp:
            d = make_episode(tmp)
            (d / "episode.json").write_text(json.dumps({"kind": "other", "schemaVersion": 1, "id": "x"}))
            with self.assertRaises(episode.EpisodeError):
                episode.load(d)


class BoardContrast(unittest.TestCase):
    def check(self, rect, tone, camera=None):
        with tempfile.TemporaryDirectory() as tmp:
            ep = make_episode(tmp)
            s = scene("s001", overlays=[{"id": "board-a01-0", "kind": "board", "rect": rect, "lines": ["書く"], "tone": tone, "at": 4}], camera=camera)
            return lint.board_contrast({"fps": {"num": 30, "den": 1}, "scenes": [s]}, ep)

    def test_dark_marker_on_a_dark_window_is_an_error(self):
        got = self.check(LEFT, "marker")
        self.assertEqual([(f["rule"], f["severity"], f["scene"]) for f in got], [("board-contrast", "error", "s001")])
        self.assertIn("chalk", got[0]["fix"])

    def test_readable_pairs_pass(self):
        self.assertEqual(self.check(LEFT, "chalk"), [])
        self.assertEqual(self.check(RIGHT, "marker"), [])

    def test_chalk_on_a_light_board_is_an_error(self):
        self.assertEqual(self.check(RIGHT, "chalk")[0]["severity"], "error")

    def test_a_board_rides_on_the_picture_so_the_camera_does_not_matter(self):
        # Kumiki places a board in fractions of the picture: a push-in moves the board with the paper under it.
        cam = {"from": {"x": .5, "y": .5, "scale": 1}, "to": {"x": .9, "y": .5, "scale": 1.4}}
        self.assertEqual(self.check(LEFT, "chalk", cam), [])
        self.assertEqual(self.check(RIGHT, "marker", cam), [])
        self.assertEqual(self.check(LEFT, "marker", cam)[0]["severity"], "error")

    def test_image_box_matches_kumiki(self):
        # A 16:9 picture at scale 1 covers the frame exactly; at 1.2 pushed to the left edge it is clamped to x = 0.
        self.assertEqual(imaging.image_box(1920, 1080, {"x": .5, "y": .5, "scale": 1}), (0, 0, 1920, 1080))
        x, y, w, h = imaging.image_box(1920, 1080, {"x": 0, "y": .5, "scale": 1.2})
        self.assertEqual((x, round(w)), (0, 2304))


class TextRules(unittest.TestCase):
    def test_fish_reading_flags_risky_counters_only(self):
        lines = [{"id": "a01", "fish": "4章では3月の話。2026年に10倍、4時間。"}, {"id": "a02", "fish": "1人と3人"}]
        got = [f["text"] for f in lint.fish_reading(lines)]
        self.assertEqual(len(got), 3)
        self.assertTrue(any("4章" in t for t in got) and any("3月" in t for t in got) and any("1人" in t for t in got))
        # The reading follows the last digit (14人 じゅうよにん, 11本 じゅういっぽん, 24時 にじゅうよじ, 18歳 じゅうはっさい),
        # and 20歳 is はたち; 12人, 5本, 12時 and 25歳 read regularly.
        risky = [{"id": "b01", "fish": "14人、11本、24時、18歳、20歳、30歳"}]
        flagged = "".join(f["text"] for f in lint.fish_reading(risky))
        for w in ("14人", "11本", "24時", "18歳", "20歳", "30歳"):
            self.assertIn(w, flagged)
        self.assertEqual(lint.fish_reading([{"id": "b02", "fish": "12人、5本、12時、25歳"}]), [])
        self.assertEqual(lint.fish_reading([{"id": "a01", "fish": "4章"}], approved=["4章"]), [])

    def test_acronym_needs_both_names_near_its_first_use(self):
        g = {"plain": ["AI"], "terms": {"METR": {"en": ["Model Evaluation and Threat Research"], "ja": ["AIモデルの評価と脅威の研究"]}}}
        lines = [{"id": "a01", "subtitle": "AIを測るMETR。"}, {"id": "a02", "subtitle": "日本語では「AIモデルの評価と、脅威の研究」。"}, {"id": "a03", "subtitle": "METRはまた"}]
        got = lint.acronyms(lines, {}, g)
        self.assertEqual([(f["severity"], "English" in f["text"]) for f in got], [("warning", True)])
        board = {"a01": [{"id": "board-a01-0", "lines": ["Model Evaluation &", "Threat Research"]}]}
        self.assertEqual(lint.acronyms(lines, board, g), [])
        self.assertEqual(lint.acronyms([{"id": "a01", "subtitle": "XYZが来た"}], {}, g)[0]["severity"], "warning")
        self.assertEqual(lint.acronyms([{"id": "a01", "subtitle": "METRが来た"}], {}, g)[0]["severity"], "error")

    def test_overlay_on_cast(self):
        cast = [{"character": "yoru45", "at": [.85, 1], "height": .9}]
        over = {"id": "bars-a01-0", "kind": "bars", "rect": {"x": .6, "y": .2, "width": .35, "height": .5}, "at": 4}
        clear = {"id": "bars-a01-1", "kind": "bars", "rect": {"x": .2, "y": .2, "width": .35, "height": .5}, "at": 4}
        f = {"fps": {"num": 30, "den": 1}, "scenes": [scene("s001", overlays=[over, clear], cast=cast)]}
        got = lint.overlay_on_cast(f, {"yoru45": .6})
        self.assertEqual([g["text"].split()[1] for g in got], ["bars-a01-0"])

    def test_a_board_is_checked_where_the_camera_carries_it(self):
        # A board in the middle of the picture is clear of ヨル at scale 1, but a push-in to the left carries it onto her.
        cast = [{"character": "yoru45", "at": [.85, 1], "height": .9}]
        board = {"id": "board-a01-0", "kind": "board", "rect": {"x": .5, "y": .2, "width": .15, "height": .4}, "lines": ["x"], "at": 4}
        f = lambda cam: {"fps": {"num": 30, "den": 1}, "scenes": [scene("s001", overlays=[board], cast=cast, camera=cam)]}
        self.assertEqual(lint.overlay_on_cast(f(None), {"yoru45": .6}), [])
        push = {"from": {"x": .5, "y": .5, "scale": 1}, "to": {"x": .1, "y": .5, "scale": 1.4}}
        self.assertEqual(len(lint.overlay_on_cast(f(push), {"yoru45": .6})), 1)


@unittest.skipUnless(shutil.which("swiftc"), "needs macOS Vision")
class Ocr(unittest.TestCase):
    def test_text_in_a_picture_is_found_and_a_blank_one_is_clean(self):
        from PIL import Image, ImageDraw, ImageFont
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            img = Image.new("RGB", (800, 300), "white")
            font = ImageFont.truetype("/System/Library/Fonts/Supplemental/Arial.ttf", 64)
            ImageDraw.Draw(img).text((40, 100), "OPEN SALE", fill="black", font=font)
            img.save(t / "text.png")
            Image.new("RGB", (800, 300), (30, 40, 80)).save(t / "blank.png")
            got = imaging.ocr([str(t / "text.png"), str(t / "blank.png")], t / "cache")
            self.assertTrue(imaging.meaningful_text(got[str(t / "text.png")]))
            self.assertEqual(imaging.meaningful_text(got[str(t / "blank.png")]), [])
            self.assertTrue((t / "cache" / "ocr.json").exists())


if __name__ == "__main__":
    unittest.main()
