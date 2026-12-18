#!/usr/bin/env python3
"""Tests for make_publish.py with a small made-up episode (no film render, no network).  python3 tools/test_make_publish.py"""
import json, os, sys, tempfile, unittest

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import make_publish as mp  # noqa: E402


def episode(tmp, chapter_starts, sources=3, intro='イントロ文'):
    os.makedirs(os.path.join(tmp, 'publish'))
    json.dump({'fps': {'num': 30, 'den': 1}, 'captions': {'cues': [
        {'id': 'a01-0', 'startFrame': 300, 'endFrame': 360}, {'id': 'a01-1', 'startFrame': 360, 'endFrame': 420},
        {'id': 'a02-0', 'startFrame': 450, 'endFrame': 600}]}}, open(os.path.join(tmp, 'film.json'), 'w'))
    json.dump({'chapterStarts': {k: '0:00 (frame %d)' % f for k, f in chapter_starts.items()}}, open(os.path.join(tmp, 'log.json'), 'w'))
    open(os.path.join(tmp, 'plan.md'), 'w').write('| 0 | 0:00 | Intro | q |\n| 1 | 0:55 | 一章 | q |\n| 2 | 3:55 | 二章 | q |\n')
    json.dump([{'source': {'publisher': 'Pub%d' % i, 'url': 'https://example.com/%d/%s' % (i, 'x' * 60)}} for i in range(sources)]
              + [{'source': {'publisher': 'Dup', 'url': 'https://example.com/0/' + 'x' * 60}}], open(os.path.join(tmp, 'src.json'), 'w'))
    spec = {'kind': 'episode-publish-spec', 'schemaVersion': 1, 'film': 'film.json', 'buildLog': 'log.json', 'plan': 'plan.md',
            'sources': 'src.json', 'render': 'film.mp4', 'youtube': {'categoryId': '28', 'madeForKids': False, 'containsSyntheticMedia': False},
            'long': {'id': 'long', 'title': 'タイトル', 'intro': [intro], 'outro': ['おわり'], 'hashtags': ['#AI'], 'tags': ['AI']},
            'shorts': {'channel': ['a', 'b'], 'cta': 'c', 'hashtags': ['#Shorts'], 'lead': 0.25, 'tail': 0.5, 'items': [
                {'id': 's1', 'lines': ['a01', 'a02'], 'headline': [['見出し', 'white']], 'title': 'ショート', 'summary': 'まとめ'}]}}
    path = os.path.join(tmp, 'publish', 'spec.json'); json.dump(spec, open(path, 'w'))
    return path


class Metadata(unittest.TestCase):
    def test_writes_a_plan_with_chapters_sources_and_the_long_url(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = episode(tmp, {'0': 0, '1': 900, '2': 3000})
            mp.metadata(path, 'https://youtu.be/abc')
            out = os.path.join(tmp, 'publish', 'out')
            plan = json.load(open(os.path.join(out, 'plan.json')))
            self.assertEqual(plan['kind'], 'contentgen-publish-plan')
            self.assertEqual([i['id'] for i in plan['items']], ['long', 's1'])
            desc = plan['items'][0]['youtube']['description']
            self.assertIn('0:00 Intro\n0:30 一章\n1:40 二章', desc)
            self.assertEqual(desc.count('https://example.com/0/'), 1)            # duplicates dropped
            self.assertIn('https://youtu.be/abc', plan['items'][1]['youtube']['description'])
            self.assertFalse(os.path.exists(os.path.join(out, 'long.sources-comment.txt')))

    def test_sources_that_do_not_fit_go_to_the_pinned_comment_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = episode(tmp, {'0': 0, '1': 900, '2': 3000}, sources=80)
            mp.metadata(path)
            out = os.path.join(tmp, 'publish', 'out')
            desc = json.load(open(os.path.join(out, 'plan.json')))['items'][0]['youtube']['description']
            self.assertLessEqual(len(desc), 5000)
            rest = open(os.path.join(out, 'long.sources-comment.txt')).read()
            self.assertIn('固定コメント', desc)
            self.assertEqual(desc.count('https://example.com/') + rest.count('https://example.com/'), 80)

    def test_refuses_chapters_youtube_would_ignore(self):
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaisesRegex(SystemExit, '10 s'):
                mp.metadata(episode(tmp, {'0': 0, '1': 100, '2': 3000}))      # 3.3 s chapter
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaisesRegex(SystemExit, 'at least 3'):
                mp.metadata(episode(tmp, {'0': 0, '1': 900}))

    def test_refuses_angle_brackets(self):
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaisesRegex(SystemExit, '< or >'):
                mp.metadata(episode(tmp, {'0': 0, '1': 900, '2': 3000}, intro='a <b> c'))


class Shorts(unittest.TestCase):
    def test_line_spans_join_a_lines_cues(self):
        with tempfile.TemporaryDirectory() as tmp:
            spec, base = mp.load(episode(tmp, {'0': 0, '1': 900, '2': 3000}))
            spans, _ = mp.line_spans(spec, base)
            self.assertEqual(spans['a01'], (10.0, 14.0))
            self.assertEqual(spans['a02'], (15.0, 20.0))

    def test_needs_the_rendered_film(self):
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaisesRegex(SystemExit, 'render it first'):
                mp.shorts(episode(tmp, {'0': 0, '1': 900, '2': 3000}))


if __name__ == '__main__':
    unittest.main()
