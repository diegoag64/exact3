import importlib.util
from pathlib import Path
import tempfile
import unittest

spec=importlib.util.spec_from_file_location('measure',Path(__file__).resolve().parents[1]/'measure.py')
measure=importlib.util.module_from_spec(spec)
spec.loader.exec_module(measure)

class LinkMap(unittest.TestCase):
    def setUp(self):
        self.directory=tempfile.TemporaryDirectory()
        self.old=measure.ROOT
        measure.ROOT=Path(self.directory.name)
        self.map=measure.ROOT/'build/scene/link.map'
        self.map.parent.mkdir(parents=True)
        binary=measure.ROOT/'build/xcode/Build/Products/Release-iphonesimulator/scene.app/scene'
        binary.parent.mkdir(parents=True)
        binary.write_bytes(bytes(128))
    def tearDown(self):
        measure.ROOT=self.old
        self.directory.cleanup()
    def test_live_only_and_same_sizes_in_each_group(self):
        self.map.write_text('''# Object files:
[ 1] /Objects-normal/arm64/Store.o
[ 2] archive.a(scene_comparison-unit.o)
[ 3] /Objects-normal/arm64/Smoke.o
# Symbols:
# Address Size File Name
0x1000 0x10 [ 1] swift
0x1010 0x20 [ 2] rust
0x1030 0x30 [ 3] test
# Dead Stripped Symbols:
0x0 0x80 [ 1] unused
''')
        result=measure.linked('scene')
        self.assertEqual(result['swiftTrial'],16)
        self.assertEqual(result['rustTrial'],32)
        self.assertEqual(result['swiftTestSupport'],48)
        self.assertEqual(result['trialSymbolsBytes'],48)
        self.assertEqual(result['executableBytes'],128)
    def test_empty_or_changed_format_is_refused(self):
        self.map.write_text('# Symbols changed\n')
        with self.assertRaisesRegex(ValueError,'no live symbols'):
            measure.linked('scene')


class Qualification(unittest.TestCase):
    def test_unqualified_or_failed_reading_is_refused(self):
        for source in ({'qualifiedOutsideProcess':False},
                       {'qualifiedOutsideProcess':True,'failures':['cancelled Back changed the URL']}):
            with self.assertRaisesRegex(ValueError,'qualification missing'):
                measure.summary(source)
    def test_missing_pairs_are_refused(self):
        with self.assertRaisesRegex(ValueError,'scene:.*fifteen.*projection:.*fifteen'):
            measure.summary({'qualifiedOutsideProcess':True,'failures':[],'readings':{'scene':[]}})
