import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from game_zoom import Image, compare, patch_rgb, score


class ZoomTest(unittest.TestCase):
    def test_patch_and_peak(self):
        image = Image.new('RGB', (200, 200))
        image.paste('red', (85, 85, 115, 115))
        self.assertEqual(patch_rgb(image, 16), [255, 0, 0])
        self.assertEqual(patch_rgb(image, 8), [63.75, 0, 0])
        image.paste('blue', (0, 0, 30, 30))
        self.assertEqual(patch_rgb(image, 16, (.05, .05)), [0, 0, 255])
        with TemporaryDirectory() as tmp:
            folder = Path(tmp)
            rows = [dict(ms=t, tri=42, range=16) for t in (1, 10, 11)]
            (folder / 'frames.json').write_text(json.dumps(rows))
            for i in range(3):
                Image.new('RGB', (200, 200), (10*i,)*3).save(folder / f'{i:04}.png')
            self.assertEqual(score(folder)[1:6], [1, 10, 10, 42, 10])
            compare(folder, folder)
            with Image.open(folder / "comparison.jpg") as pair:
                self.assertEqual(pair.size, (2696, 164))
