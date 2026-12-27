"""Score fixed-camera stills. Frame zero precedes submission, the last follows a revisit."""
import json
from itertools import accumulate
from statistics import median

from PIL import Image, ImageChops, ImageDraw, ImageStat


def differences(image, reference):
    diff = ImageChops.difference(image, reference)
    return [sum(ImageStat.Stat(diff.crop((x, y, x+40, y+40))).mean)/3
            for y in range(0, 200, 40) for x in range(0, 320, 40)]


def score(folder, base=None):
    rows = json.loads((folder/'frames.json').read_text())
    times = list(accumulate(r['ms'] + r['read_ms'] for r in rows))
    count = len(rows)

    def load(i):
        with Image.open(folder/f'{i:04}.jpg') as frame:
            return frame.convert('RGB').resize((320, 200))

    ref = load(count+1)
    errors = [differences(load(i), ref) for i in range(count+1)]
    # Ignore small lighting and animation changes. None flags a held tail
    # still different from the post-visit reference.
    last = [max((i for i, value in enumerate(cell) if value > 4), default=-1)
            for cell in zip(*errors)]
    finish = [i+1 if i < count else None for i in last]
    # Report the centre separately so a change at the horizon cannot hide
    # completion at the edit. Keep the full grid for off-centre strokes.
    centre = max(last[y*8+x] for y in range(1, 4) for x in range(2, 6))
    worst = max(last)

    def elapsed(index):
        return None if index == count else times[index] if index >= 0 else 0

    result = dict(name=folder.name, cells=finish, frame=None if worst == count else worst+1,
                  elapsed_ms=elapsed(worst), cell_ms=[elapsed(i) for i in last],
                  centre_frame=None if centre == count else centre+1, centre_ms=elapsed(centre),
                  first_ms=rows[0]['ms'], tail_ms=median(r['ms'] for r in rows[-20:]),
                  tail_tri=median(r['tri'] for r in rows[-20:]),
                  median_ms=median(r['ms'] for r in rows), peak_ms=max(r['ms'] for r in rows),
                  median_tri=median(r['tri'] for r in rows), peak_tri=max(r['tri'] for r in rows))
    (folder/'score.json').write_text(json.dumps(result, indent=2))
    sheet = Image.new('RGB', (960, 4*222))
    draw = ImageDraw.Draw(sheet)
    for k, i in enumerate([0, 1, 2, 4, 8, 12, 20, 32, 48, 72, count, count+1]):
        i = min(i, count if k < 11 else count+1)
        x, y = k % 3 * 320, k // 3 * 222
        sheet.paste(load(i), (x, y))
        label = 'return' if i > count else f'{i}   {times[i-1] if i else 0:.0f} ms'
        draw.text((x+4, y+202), label, fill='white')
    sheet.save(folder/'sheet.jpg', quality=92)
    if base:
        with Image.open(base/'sheet.jpg') as before:
            pair = Image.new('RGB', (1920, sheet.height+24))
            for x, label, panel, stats in (
                    (0, 'Control', before, json.loads((base/'score.json').read_text())),
                    (960, 'Candidate', sheet, result)):
                pair.paste(panel, (x, 24))
                ms = stats['elapsed_ms']
                finish = 'different after visit' if ms is None else f"{stats['frame']} frames / {ms:.0f} ms"
                ImageDraw.Draw(pair).text((x+4, 4), f"{label}   {folder.name}   {finish}", fill='white')
            pair.save(folder/'comparison.jpg', quality=92)
    return result


def report(root, base=None):
    return [score(p.parent, base/p.parent.relative_to(root) if base else None)
            for p in sorted(root.rglob('frames.json')) if p.parent.name.endswith('_edit')]
