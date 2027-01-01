"""Local packaging regression: isolated fixtures, no real dist modifications."""
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
import package_local as p


class NormalPackageTest(unittest.TestCase):
    def test_normal_name_integrity_backup_and_abort(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            dist = root / 'dist'; dist.mkdir()
            (root / 'Cargo.toml').write_text('[workspace.package]\nversion="0.9.1"\n')
            base = dist / 'old-name'; base.mkdir()
            for name in ('index.html', 'picasso-suite.js', 'picasso-suite_bg.wasm', 'LICENSE.txt'):
                (base / name).write_text('prior ' + name)
            (base / 'SHA256SUMS').write_text(''.join(f'{p.digest(f)}  {f.name}\n' for f in sorted(base.iterdir())))
            new = root / 'build'; new.mkdir()
            for name in ('index.html', 'picasso-suite.js', 'picasso-suite_bg.wasm'):
                (new / name).write_text('new ' + name)
            report = root / 'report.md'; report.write_text('verification fixture')
            with patch.object(p,'ROOT',root), patch.object(p,'DIST',dist):
                normal = p.package('web',base,new,report)
                self.assertEqual(normal.name,'picasso-suite-web')
                p.verify_base(normal)
                self.assertIn('0.9.1',(normal/'README.txt').read_text())
                self.assertEqual((normal/'LICENSE.txt').read_text(),'prior LICENSE.txt')
                first = p.digest(normal/'picasso-suite_bg.wasm')
                (new/'picasso-suite_bg.wasm').write_text('updated')
                self.assertEqual(p.package('web',normal,new,report),normal)
                p.verify_base(normal)
                backups = list((dist/'history').iterdir())
                self.assertEqual(len(backups),1)
                p.verify_base(backups[0])
                self.assertEqual(p.digest(backups[0]/'picasso-suite_bg.wasm'),first)
                second = p.digest(normal/'picasso-suite_bg.wasm')
                (new/'picasso-suite_bg.wasm').unlink()
                with self.assertRaises(ValueError):
                    p.package('web',normal,new,report)
                self.assertEqual(p.digest(normal/'picasso-suite_bg.wasm'),second)
                self.assertEqual(len(list((dist/'history').iterdir())),1)
                (base/'model.bin').write_bytes(b'optional model fixture')
                (base/'SHA256SUMS').write_text(''.join(f'{p.digest(f)}  {f.name}\n' for f in sorted(base.iterdir()) if f.name!='SHA256SUMS'))
                (new/'picasso-suite_bg.wasm').write_text('restored')
                with self.assertRaisesRegex(ValueError,'Optional AI'):
                    p.package('web',base,new,report)
                self.assertEqual(p.digest(normal/'picasso-suite_bg.wasm'),second)
                (normal/'LICENSE.txt').write_text('corrupted')
                with self.assertRaises(ValueError):
                    p.verify_base(normal)


if __name__ == '__main__':
    unittest.main()
