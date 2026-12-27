import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from game_edits import Image, report


class EditTest(unittest.TestCase):
    def test_local_finish_and_stale_return(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            folder = root/'road_edit'
            folder.mkdir()
            (folder/'frames.json').write_text(json.dumps([dict(ms=15, read_ms=2, tri=42)]*2))
            frame = Image.new('RGB', (320, 200))
            frame.save(folder/'0000.jpg')
            frame.paste('white', (0, 0, 40, 40))
            frame.save(folder/'0001.jpg')
            frame.paste('white', (40, 0, 80, 40))
            frame.save(folder/'0002.jpg')
            frame.save(folder/'0003.jpg')
            row, = report(root)
            self.assertEqual(row['cells'][:3], [1, 2, 0])
            self.assertEqual(row['elapsed_ms'], 34)
            self.assertEqual(row['cell_ms'][:3], [17, 34, 0])
            self.assertEqual(row['centre_frame'], 0)
            frame.paste('red', (80, 0, 120, 40))
            frame.save(folder/'0003.jpg')
            self.assertIsNone(report(root, root)[0]['frame'])
            self.assertTrue((folder/'comparison.jpg').exists())
