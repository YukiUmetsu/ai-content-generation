#!/usr/bin/env python3
"""Speed up an episode's voiced takes without changing pitch, and point audio/lines.json at the faster copies.

  python3 tools/deepdive/speed_takes.py <episode dir> [--tempo 1.2]

Run after voice.mjs (which writes lines.json with the original takes). Each take audio/takes/<id>-<hash>.wav gets a copy
audio/takes-x<tempo>/<id>-<hash>.wav made with ffmpeg's atempo (a pitch-keeping time stretch); a copy that exists is reused,
so only re-voiced lines are stretched again. The original takes stay untouched, so the tempo can be changed or undone by
running voice.mjs again. Every line's `take` becomes the faster copy and `tempo`/`source_take` record where it came from.
Ep 2 review 1 (2026-12-17): the creator asked for faster speech, "up to 1.3x".
"""
import json
import subprocess
import sys
from pathlib import Path


def main(argv):
    if not argv or argv[0].startswith('-'):
        sys.exit(__doc__)
    ep = Path(argv[0]).resolve()
    tempo = float(argv[argv.index('--tempo') + 1]) if '--tempo' in argv else 1.2
    if not 1.0 <= tempo <= 1.3:
        sys.exit('tempo must be between 1.0 and 1.3 (creator limit)')
    lines_path = ep / 'audio' / 'lines.json'
    doc = json.loads(lines_path.read_text(encoding='utf-8'))
    out_dir = ep / 'audio' / ('takes-x%g' % tempo)
    out_dir.mkdir(exist_ok=True)
    made = reused = 0
    for line in doc['lines']:
        src_rel = line.get('source_take') or line['take']
        src = ep / src_rel
        if not src.exists():
            sys.exit(f"{line['id']}: take {src_rel} is missing")
        dst = out_dir / src.name
        if dst.exists() and dst.stat().st_size > 0:
            reused += 1
        else:
            tmp = dst.with_suffix('.part.wav')
            r = subprocess.run(['ffmpeg', '-v', 'error', '-y', '-i', str(src), '-filter:a', 'atempo=%g' % tempo, '-c:a', 'pcm_s16le', str(tmp)],
                               capture_output=True, text=True)
            if r.returncode != 0:
                tmp.unlink(missing_ok=True)
                sys.exit(f"{line['id']}: ffmpeg failed: {r.stderr.strip()[:300]}")
            tmp.replace(dst)
            made += 1
        line['source_take'] = src_rel
        line['tempo'] = tempo
        line['take'] = str(dst.relative_to(ep))
    doc['tempo'] = tempo
    tmp = lines_path.with_suffix('.json.part')
    tmp.write_text(json.dumps(doc, ensure_ascii=False, indent=2) + '\n', encoding='utf-8')
    tmp.replace(lines_path)
    print(f'tempo {tempo}: {made} stretched, {reused} reused -> {out_dir.relative_to(ep)}')


if __name__ == '__main__':
    main(sys.argv[1:])
