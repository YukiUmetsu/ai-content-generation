#!/usr/bin/env python3
"""Make an episode's YouTube metadata and its Shorts from the finished film. Offline: nothing is uploaded.

  python3 tools/deepdive/make_publish.py metadata <episode>/publish/<id>.publish.json [--long-url=https://youtu.be/...]
      writes publish/out/<id>.description.txt for the long video and each short, publish/out/plan.json (the publish CLI's
      "contentgen-publish-plan"; check it with `pnpm video:publish -- check publish/out/plan.json`) and, when the sources do
      not fit in YouTube's 5,000 characters, publish/out/<long id>.sources-comment.txt for a pinned comment.
  python3 tools/deepdive/make_publish.py shorts <spec> [--only=<id>]
      cuts each short from the rendered film into publish/out/shorts/<id>.mp4: 1080x1920, a headline above the film,
      the channel name and "続きは本編で" below it.

What comes from where:
  chapters  ep1.build-log.json chapterStarts (the frames the builder placed) + the chapter titles in the episode plan;
  sources   sources/sources.json (what the film shows on screen), one line each, deduplicated by URL;
  extras    long.thumbnail (an image) and long.captions ([{language, file, name?}], SRT/VTT) pass into the plan as they are;
  shorts    the film's caption cues: a short runs from its first line's first cue to its last line's last cue. An item names
            its lines as "lines": [first, last], or as "mark": "<name>" for the script lines marked [short:<name>].
Hand-written words (titles, intros, headlines) live in the spec; nothing here writes claims of its own.
"""
import html, json, os, re, subprocess, sys, tempfile

CHROME = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
FONT = '"Hiragino Sans", "Hiragino Kaku Gothic ProN", sans-serif'
GOLD = 'linear-gradient(180deg, #fff3b0 0%, #ffd23f 45%, #f0a500 100%)'
DESCRIPTION_MAX, TITLE_MAX, TAGS_MAX = 5000, 100, 500
SW, SH, VIDEO_Y = 1080, 1920, 690          # the short's frame and where the 16:9 film sits in it


def load(spec_path):
    spec = json.load(open(spec_path))
    if spec.get('kind') != 'episode-publish-spec' or spec.get('schemaVersion') != 1:
        raise SystemExit('%s is not an episode-publish-spec (schemaVersion 1)' % spec_path)
    base = os.path.dirname(os.path.dirname(os.path.abspath(spec_path)))   # the episode folder (spec lives in publish/)
    return spec, base


def stamp(seconds):
    s = int(seconds)
    return '%d:%02d:%02d' % (s // 3600, s // 60 % 60, s % 60) if s >= 3600 else '%d:%02d' % (s // 60, s % 60)


def chapters(spec, base):
    log = json.load(open(os.path.join(base, spec['buildLog'])))
    fps = json.load(open(os.path.join(base, spec['film'])))['fps']
    titles = {}
    for row in open(os.path.join(base, spec['plan'])):
        m = re.match(r'^\| (\d+) \| \d+:\d+ \| (.+?) \|', row)
        if m and m.group(1) not in titles:
            titles[m.group(1)] = m.group(2).strip()
    titles.update(spec['long'].get('chapterNames', {}))
    out = []
    for key, text in sorted(log['chapterStarts'].items(), key=lambda kv: int(kv[0])):
        frame = int(re.search(r'frame (\d+)', text).group(1))
        if key not in titles:
            raise SystemExit('chapter %s has no title in %s' % (key, spec['plan']))
        out.append((frame * fps['den'] / fps['num'], titles[key]))
    # YouTube's rules for chapters: the first at 0:00, at least three, each at least 10 s long.
    if not out or out[0][0] != 0 or len(out) < 3:
        raise SystemExit('chapters must start at 0:00 and number at least 3')
    for (a, _), (b, name) in zip(out, out[1:]):
        if b - a < 10:
            raise SystemExit('chapter "%s" starts %.1f s after the one before; YouTube needs 10 s' % (name, b - a))
    return out


def source_lines(spec, base):
    seen, lines = set(), []
    for item in json.load(open(os.path.join(base, spec['sources']))):
        src = item.get('source') or {}
        url = src.get('url')
        if not url or url in seen:
            continue
        seen.add(url)
        lines.append('・%s %s' % (src.get('publisher') or src.get('title') or '', url))
    return lines


def long_description(spec, base, chap, sources):
    L = spec['long']
    head = L['intro'] + ['', '■ 目次'] + ['%s %s' % (stamp(t), name) for t, name in chap]
    tail = ([''] + L['outro'] if L.get('outro') else []) + ['', ' '.join(L['hashtags'])]   # outro is optional
    def build(shown, rest):
        src = ['', '■ 出典（画面に出した記事・発表）'] + shown
        if rest:
            src.append('（ほか%d件は固定コメントに）' % rest)
        return '\n'.join(head + src + tail)
    shown = list(sources)
    while len(build(shown, len(sources) - len(shown))) > DESCRIPTION_MAX:
        shown.pop()
    return build(shown, len(sources) - len(shown)), sources[len(shown):]


def tag_length(tags):
    return sum(len(t) + (2 if re.search(r'\s', t) else 0) for t in tags) + max(0, len(tags) - 1)


def check_text(label, title, description):
    errors = []
    if len(title) > TITLE_MAX:
        errors.append('%s title has %d characters (YouTube allows %d)' % (label, len(title), TITLE_MAX))
    if len(description) > DESCRIPTION_MAX:
        errors.append('%s description has %d characters' % (label, len(description)))
    for name, text in (('title', title), ('description', description)):
        if re.search(r'[<>]', text):
            errors.append('%s %s contains < or >, which YouTube refuses' % (label, name))
    return errors


def metadata(spec_path, long_url=None):
    spec, base = load(spec_path)
    out = os.path.join(base, 'publish', 'out'); os.makedirs(out, exist_ok=True)
    long_url = long_url or spec.get('longUrl')
    chap = chapters(spec, base)
    desc, overflow = long_description(spec, base, chap, source_lines(spec, base))
    L, S, yt = spec['long'], spec['shorts'], spec['youtube']
    errors = check_text(L['id'], L['title'], desc)
    if tag_length(L['tags']) > TAGS_MAX:
        errors.append('tags are %d characters long (YouTube allows %d)' % (tag_length(L['tags']), TAGS_MAX))
    files = {L['id']: desc}
    if overflow:
        files[L['id'] + '.sources-comment'] = '\n'.join(['出典（続き）'] + overflow)
    long_yt = dict(title=L['title'], description=desc, tags=L['tags'])
    rel = lambda path: os.path.relpath(os.path.join(base, path), out)
    if L.get('thumbnail'):
        long_yt['thumbnail'] = rel(L['thumbnail'])
    if L.get('captions'):
        long_yt['captions'] = [dict(c, file=rel(c['file'])) for c in L['captions']]
    items = [dict(id=L['id'], video=rel(spec['render']), youtube=long_yt)]
    for sh in S['items']:
        body = [sh['summary'], '',
                '▶ 本編：' + (long_url if long_url else L['title'] + '（チャンネルのページから）'), '',
                ' '.join(S['hashtags'])]
        text = '\n'.join(body)
        errors += check_text(sh['id'], sh['title'], text)
        files[sh['id']] = text
        items.append(dict(id=sh['id'], video=os.path.join('shorts', sh['id'] + '.mp4'),
                          youtube=dict(title=sh['title'], description=text, tags=L['tags'][:8])))
    if errors:
        raise SystemExit('\n'.join(errors))
    for name, text in files.items():
        open(os.path.join(out, name + '.description.txt' if not name.endswith('-comment') else name + '.txt'), 'w').write(text + '\n')
    plan = dict(kind='contentgen-publish-plan', schemaVersion=1, defaults=dict(youtube=yt), items=items)
    json.dump(plan, open(os.path.join(out, 'plan.json'), 'w'), ensure_ascii=False, indent=2)
    print('wrote %s (%d items; long description %d characters, %d chapters, %d sources%s)' % (
        os.path.join(out, 'plan.json'), len(items), len(desc), len(chap), len(source_lines(spec, base)) - len(overflow),
        ', %d more in the pinned-comment file' % len(overflow) if overflow else ''))


# ---------------------------------------------------------------- shorts

def short_lines(base, sh):
    """[first, last] line ids of a short: its "lines", or the run of script lines marked [short:<mark>]."""
    if 'mark' not in sh:
        return sh['lines']
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    from deepdive import checks, episode, script
    ids = checks.short_marks(script.parse(episode.load(base).path('script'))).get(sh['mark'])
    if not ids:
        raise SystemExit('%s: no script line is marked [short:%s]' % (sh['id'], sh['mark']))
    return [ids[0], ids[-1]]


def line_spans(spec, base):
    """Each line id -> (first cue start, last cue end) in seconds, from the film's caption cues (cue ids are <line>-<n>)."""
    film = json.load(open(os.path.join(base, spec['film'])))
    fps = film['fps']['num'] / film['fps']['den']
    spans = {}
    for cue in film['captions']['cues']:
        line = cue['id'].rsplit('-', 1)[0]
        a, b = spans.get(line, (cue['startFrame'], cue['endFrame']))
        spans[line] = (min(a, cue['startFrame']), max(b, cue['endFrame']))
    return {k: (a / fps, b / fps) for k, (a, b) in spans.items()}, film


def card_html(spec, sh, stars_seed=7):
    import random
    rnd = random.Random(stars_seed)
    stars = ','.join('radial-gradient(circle at %dpx %dpx,rgba(255,244,210,%.2f) 0,rgba(255,244,210,0) %.1fpx)'
                     % (rnd.randrange(SW), rnd.randrange(SH), rnd.uniform(.35, .9), rnd.choice((1.6, 2, 2.6, 3.4))) for _ in range(120))
    def row(text, fill):
        px = min(150, int(990 / len(text)))   # one line each, as big as the 1080 width allows (outline included)
        e = html.escape(text)
        return '<div class="row"><span class="t %s" data-t="%s" style="font-size:%dpx">%s</span></div>' % (fill, e, px, e)
    rows = ''.join(row(t, f) for t, f in sh['headline'])
    small, big = spec['shorts']['channel']
    return f'''<!doctype html><meta charset="utf-8"><style>
html,body{{margin:0;width:{SW}px;height:{SH}px;overflow:hidden;background:#070b22}}
.sky{{position:absolute;inset:0;background:{stars},radial-gradient(ellipse 700px 520px at 540px 360px,rgba(70,60,170,.55),rgba(70,60,170,0))}}
.head{{position:absolute;left:0;right:0;top:120px;height:{VIDEO_Y - 150}px;display:flex;flex-direction:column;align-items:center;
  justify-content:center;gap:18px;font-family:{FONT};font-weight:800;isolation:isolate}}
.row{{white-space:nowrap;line-height:1.15}}
.t{{position:relative;display:inline-block;letter-spacing:-.02em}}
.t::before{{content:attr(data-t);position:absolute;left:0;top:0;z-index:-1;color:#0b1230;-webkit-text-stroke:.16em #0b1230;
  text-shadow:0 .05em .08em rgba(0,0,0,.6)}}
.white{{color:#fff}}
.gold{{background:{GOLD};-webkit-background-clip:text;background-clip:text;color:transparent}}
.frame{{position:absolute;left:0;top:{VIDEO_Y - 6}px;width:{SW}px;height:{round(SW * 9 / 16) + 12}px;background:#fff}}
.foot{{position:absolute;left:0;right:0;top:{VIDEO_Y + round(SW * 9 / 16) + 70}px;display:flex;flex-direction:column;align-items:center;gap:22px;
  font-family:{FONT};font-weight:800;color:#fff}}
.cta{{padding:14px 40px 18px;font-size:50px;background:#e2162e;border:5px solid #fff;border-radius:14px;box-shadow:0 0 0 5px #0b1230}}
.name{{font-size:38px;text-align:center;line-height:1.3}}.name b{{display:block;font-size:52px;color:#ffd23f}}
</style><div class="sky"></div><div class="head">{rows}</div><div class="frame"></div>
<div class="foot"><div class="cta">{html.escape(spec['shorts']['cta'])}</div><div class="name">{html.escape(small)}<b>{html.escape(big)}</b></div></div>'''


def chrome_png(markup, png):
    with tempfile.TemporaryDirectory() as tmp:
        src = os.path.join(tmp, 'p.html'); open(src, 'w').write(markup)
        subprocess.run([CHROME, '--headless=new', '--disable-gpu', '--hide-scrollbars', '--force-device-scale-factor=1',
                        '--window-size=%d,%d' % (SW, SH), '--screenshot=' + png, 'file://' + src], check=True, capture_output=True, cwd=tmp)


def probe(path):
    out = subprocess.run(['ffprobe', '-v', 'error', '-show_entries', 'stream=codec_type,width,height:format=duration', '-of', 'json', path],
                         check=True, capture_output=True, text=True).stdout
    return json.loads(out)


def last_sound(path, t0, t1, floor_db=-40.0, win=0.05):
    """Time of the last 50 ms window between t0 and t1 louder than floor_db (dBFS), or None."""
    import array, math
    raw = subprocess.run(['ffmpeg', '-v', 'error', '-ss', '%.3f' % t0, '-t', '%.3f' % (t1 - t0), '-i', path,
                          '-vn', '-ac', '1', '-ar', '16000', '-f', 's16le', '-'], check=True, capture_output=True).stdout
    a, n, last = array.array('h', raw), int(16000 * win), None
    for i in range(0, len(a) - n + 1, n):
        rms = math.sqrt(sum(x * x for x in a[i:i + n]) / n) / 32768
        if rms > 10 ** (floor_db / 20):
            last = t0 + (i + n) / 16000
    return last


def shorts(spec_path, only=None):
    spec, base = load(spec_path)
    render = os.path.join(base, spec['render'])
    if not os.path.exists(render):
        raise SystemExit('no rendered film at %s; render it first' % render)
    spans, film = line_spans(spec, base)
    fps = film['fps']['num'] / film['fps']['den']
    cue_times = [(c['startFrame'] / fps, c['endFrame'] / fps) for c in film['captions']['cues']]
    shots = [(a / fps, b / fps) for a, b in json.load(open(os.path.join(base, spec['buildLog'])))['shotFrames'].values()]
    total = float(probe(render)['format']['duration'])
    out = os.path.join(base, 'publish', 'out', 'shorts'); os.makedirs(out, exist_ok=True)
    S = spec['shorts']
    for sh in S['items']:
        if only and sh['id'] not in only:
            continue
        first, last = short_lines(base, sh)
        if first not in spans or last not in spans:
            raise SystemExit('%s: line %s is not in the film (cut?)' % (sh['id'], first if first not in spans else last))
        start, end = max(0, spans[first][0] - S['lead']), min(total, spans[last][1] + S['tail'])
        # Never show a neighbour: stop the lead at the previous caption's end and the tail at the next caption's start,
        # and keep both inside the shots that carry the lines (the next shot can be a chapter card).
        a, b = spans[first][0], spans[last][1]
        start = max([start] + [e for s_, e in cue_times if e <= a + 1e-6] + [s_ for s_, _ in shots if s_ <= a + 1e-6])
        next_start = min([total] + [s_ for s_, e in cue_times if s_ >= b - 1e-6])
        # A caption is held until the next one, so end on the voice: just after it is last heard, before the next
        # caption shows, and inside the shot that carries it (the next shot can be a chapter card, and its transition
        # can start about 0.4 s before the cut).
        voice = last_sound(render, max(a, b - 2.0), min(b + 0.3, next_start)) or b
        end = min(end, next_start - 0.1, voice + 0.3)
        shot_end = min([total] + [e for _, e in shots if e >= voice - 1e-6])
        end = min(end, max(voice + 0.15, shot_end - 0.4), shot_end - 1 / fps)
        if end <= start:
            raise SystemExit('%s: %s comes after %s in the film' % (sh['id'], first, last))
        if end - start > 180:
            raise SystemExit('%s is %.0f s; a Short can be at most 3 minutes' % (sh['id'], end - start))
        card = os.path.join(out, '_%s-card.png' % sh['id'])
        chrome_png(card_html(spec, sh), card)
        mp4 = os.path.join(out, sh['id'] + '.mp4')
        dur = end - start
        fade = 'afade=t=in:d=0.04,afade=t=out:st=%.3f:d=0.2' % max(0, dur - 0.2)
        subprocess.run(['ffmpeg', '-v', 'error', '-y', '-loop', '1', '-framerate', '30', '-i', card,
                        '-ss', '%.3f' % start, '-t', '%.3f' % dur, '-i', render,
                        '-filter_complex', '[1:v]setpts=PTS-STARTPTS,scale=%d:-2,setsar=1[f];[0:v][f]overlay=0:%d:shortest=1,format=yuv420p[v];[1:a]asetpts=PTS-STARTPTS,%s[a]'
                        % (SW, VIDEO_Y, fade),
                        '-map', '[v]', '-map', '[a]', '-r', '30', '-c:v', 'libx264', '-preset', 'medium', '-crf', '18',
                        '-c:a', 'aac', '-b:a', '192k', '-movflags', '+faststart', mp4], check=True)
        info = probe(mp4)
        v = next(s for s in info['streams'] if s['codec_type'] == 'video')
        got = float(info['format']['duration'])
        if (v['width'], v['height']) != (SW, SH) or abs(got - dur) > 0.2:
            raise SystemExit('%s came out %sx%s, %.2f s (wanted %dx%d, %.2f s)' % (mp4, v['width'], v['height'], got, SW, SH, dur))
        subprocess.run(['ffmpeg', '-v', 'error', '-y', '-ss', '%.3f' % min(2.0, dur / 2), '-i', mp4, '-frames:v', '1',
                        os.path.join(out, '_%s-frame.png' % sh['id'])], check=True)
        print('%s: %s-%s, %.1f s (%s .. %s)' % (sh['id'], stamp(start), stamp(end), dur, first, last))


if __name__ == '__main__':
    args = sys.argv[1:]
    if not args or args[0] not in ('metadata', 'shorts'):
        raise SystemExit(__doc__)
    cmd, rest = args[0], args[1:]
    flags = dict(a[2:].split('=', 1) for a in rest if a.startswith('--') and '=' in a)
    paths = [a for a in rest if not a.startswith('--')]
    if not paths:
        raise SystemExit('name the publish spec, e.g. reports/episodes/01-state-of-ai/publish/ep1.publish.json')
    spec_path = paths[0]
    if cmd == 'metadata':
        metadata(spec_path, flags.get('long-url'))
    else:
        shorts(spec_path, set(flags['only'].split(',')) if 'only' in flags else None)
