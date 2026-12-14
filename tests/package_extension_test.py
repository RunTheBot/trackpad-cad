import importlib.util
import json
from pathlib import Path
import shutil
import tempfile
import unittest
import zipfile

spec = importlib.util.spec_from_file_location('package_extension', Path(__file__).resolve().parents[1] / 'scripts/package-extension.py')
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class ExtensionPackageTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name) / 'extension'
        shutil.copytree(Path(__file__).resolve().parents[1] / 'extension', self.root)
        self.output = Path(self.temp.name) / 'dist'
        self.manifest = json.loads((self.root / 'manifest.json').read_text(encoding='utf-8'))
        self.tag = f"extension-v{self.manifest['version']}"

    def test_archive_has_manifest_at_root_and_excludes_unreferenced_files(self):
        (self.root / 'do-not-package.env').write_text('private')
        module.package(self.tag, self.output, self.root)
        with zipfile.ZipFile(next(self.output.glob('*.zip'))) as archive:
            self.assertIn('manifest.json', archive.namelist())
            self.assertIn('icons/icon-128.png', archive.namelist())
            self.assertNotIn('do-not-package.env', archive.namelist())
            self.assertIsNone(archive.testzip())

    def test_mismatched_tag_is_rejected(self):
        with self.assertRaises(ValueError):
            module.package('extension-v0.0.0', self.output, self.root)

    def test_missing_resource_is_rejected(self):
        (self.root / self.manifest['content_scripts'][0]['js'][0]).unlink()
        with self.assertRaises(ValueError):
            module.package(self.tag, self.output, self.root)

    def test_wrong_icon_size_is_rejected(self):
        shutil.copyfile(self.root / 'icons/icon-16.png', self.root / 'icons/icon-128.png')
        with self.assertRaises(ValueError):
            module.package(self.tag, self.output, self.root)


if __name__ == '__main__':
    unittest.main()
