"""Change finder, change clip and storyboard sheets (fake renderer, ffmpeg only)."""
import copy
import json
import tempfile
import unittest
from pathlib import Path

from helpers import film, picture, scene
from test_render import FakeRenderer, five_scenes

from deepdive import changes, render, storyboard


class Diff(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        picture(self.root / "scenes" / "img" / "pic.png")
        self.hasher = render.Hasher(self.root / "h.json")

    def tearDown(self):
        self.tmp.cleanup()

    def test_a_scene_that_only_moved_is_not_a_change(self):
        old = film(five_scenes())
        new = copy.deepcopy(old)
        new["scenes"][0]["durationFrames"] = 50          # s001 changed; s002-s005 only moved 20 frames later
        changed, gone = changes.diff(old, new, self.root, self.root, self.hasher)
        self.assertEqual([c[0] for c in changed], ["s001"])
        self.assertEqual(gone, [])

    def test_edited_inserted_and_removed_scenes(self):
        old = film(five_scenes())
        new = copy.deepcopy(old)
        new["scenes"][2]["content"]["overlays"][0]["lines"] = ["new"]
        new["scenes"].insert(4, scene("s004b", 30))
        del new["scenes"][1]
        changed, gone = changes.diff(old, new, self.root, self.root, self.hasher)
        self.assertEqual([c[0] for c in changed], ["s003", "s004b"])
        self.assertEqual([g[0] for g in gone], ["s002"])

    def test_a_scene_that_follows_a_new_neighbour_is_changed(self):
        old = film(five_scenes())
        new = copy.deepcopy(old)
        new["scenes"][2], new["scenes"][3] = new["scenes"][3], new["scenes"][2]   # s003 and s004 swap: both joins are new
        changed, _ = changes.diff(old, new, self.root, self.root, self.hasher)
        self.assertEqual([c[0] for c in changed], ["s004", "s003", "s005"])

    def test_a_speaker_away_range_marks_its_scene(self):
        old = film(five_scenes())
        old["captions"]["style"] = {"speakers": [{"character": "yoru45", "away": [{"startFrame": 70, "endFrame": 80}]}]}
        new = copy.deepcopy(old)
        new["captions"]["style"]["speakers"][0]["away"][0]["endFrame"] = 85
        self.assertEqual([c[0] for c in changes.diff(old, new, self.root, self.root, self.hasher)[0]], ["s003"])
        theme = copy.deepcopy(old)
        theme["manga"]["theme"] = "day"
        self.assertNotEqual(changes.film_wide(theme), changes.film_wide(old))

    def test_a_caption_edit_marks_its_scene(self):
        old = film(five_scenes(), cues=[{"id": "c", "startFrame": 65, "endFrame": 80, "text": "a", "speaker": "yoru45"}])
        new = copy.deepcopy(old)
        new["captions"]["cues"][0]["text"] = "b"
        self.assertEqual([c[0] for c in changes.diff(old, new, self.root, self.root, self.hasher)[0]], ["s003"])

    def test_new_picture_bytes_mark_the_scenes_that_show_it(self):
        old = film(five_scenes())
        a = changes.signatures(old, self.root, self.hasher)
        picture(self.root / "scenes" / "img" / "pic.png", left=(255, 0, 0))
        b = changes.signatures(old, self.root, render.Hasher(self.root / "h2.json"))
        self.assertTrue(all(x[3] != y[3] for x, y in zip(a, b)))

    def test_windows_merge_close_scenes_and_add_handles(self):
        got = changes.windows([("a", 100, 30), ("b", 150, 30), ("c", 900, 30)], 1000)
        self.assertEqual(got, [(70, 210, ["a", "b"]), (870, 960, ["c"])])

    def test_the_clip_holds_only_the_changed_windows(self):
        f = self.root / "new.film.json"
        f.write_text(json.dumps(film(five_scenes())))
        out = changes.build_clip(f, [(0, 45, ["s001"]), (90, 150, ["s004", "s005"])], render.Cache(self.root / "cache"), FakeRenderer(),
                                 self.root / "changes.mp4", 30, log=lambda m: None)
        self.assertEqual(render.frames_in(out), 105)


class Sheets(unittest.TestCase):
    def test_scene_table_takes_the_still_after_the_last_card_and_list_item(self):
        s1 = scene("s001", 200, overlays=[{"id": "chapter-card-0", "kind": "chapter", "number": "2", "title": "章", "at": 0},
                                          {"id": "list-a01-0", "kind": "list", "at": 10, "items": [{"text": "x", "at": 30}, {"text": "y", "at": 120}]}])
        s2 = scene("s002", 40, overlays=[{"id": "board-a02-0", "kind": "board", "at": 35}])
        rows = storyboard.scene_table(film([s1, s2], cues=[{"id": "a", "startFrame": 5, "endFrame": 60, "text": "**こん**にちは", "speaker": "y"}]))
        self.assertEqual([(r["id"], r["still"], r["chapter"]) for r in rows], [("s001", 140, "2"), ("s002", 239, "2")])
        self.assertEqual(rows[0]["lines"], ["こんにちは"])

    def test_sheets_per_chapter_from_a_render_and_prompts_for_missing_pictures(self):
        import subprocess
        with tempfile.TemporaryDirectory() as tmp:
            t = Path(tmp)
            scenes = five_scenes()
            scenes[3]["content"]["overlays"].append({"id": "chapter-card-1", "kind": "chapter", "number": "1", "title": "一章", "at": 0})
            scenes[4]["content"]["image"]["id"] = "sc_new"
            f = t / "f.film.json"
            f.write_text(json.dumps(film(scenes)))
            mp4 = t / "f.mp4"
            subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=s=320x180:r=30", "-frames:v", "150", "-pix_fmt", "yuv420p", str(mp4)], check=True)
            images = {"images": [{"id": "sc_new", "caption": json.dumps({"high_level_description": "ハルトが驚く"}), "pick": None}]}
            sheets = storyboard.build(f, mp4, t / "sb", images)
            self.assertEqual([p.name for p in sheets], ["ch00.jpg", "ch01.jpg"])
            self.assertEqual(len(list((t / "sb" / "stills").glob("*.jpg"))), 5)
            self.assertEqual(storyboard.prompts_for(images), {"sc_new": "ハルトが驚く"})


if __name__ == "__main__":
    unittest.main()
