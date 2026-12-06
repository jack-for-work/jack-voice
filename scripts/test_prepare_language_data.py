import hashlib
import io
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile

from prepare_language_data import PINS, ROOT, packed_entries


class PrepareLanguageDataTest(unittest.TestCase):
    def test_sorts_folded_spelling_and_keeps_unfolded_alternates(self):
        member = "written.csv"
        csv = (
            "wordform,nofabet_transcription,ipa_transcription\n"
            "Ål,OA L,'oːl\n"
            "åL,OAH L,'ɔl\n"
            "åL,OAH LX,'ɔl̩\n"
            "Aas,AA S,'ɑːs\n"
            "åL,OAH L,'ɔl\n"
        )
        with TemporaryDirectory() as directory:
            archive = Path(directory) / "test.zip"
            with ZipFile(archive, "w") as zipped:
                zipped.writestr(member, csv)
            self.assertEqual(
                b"".join(packed_entries(archive, member)).decode(),
                "Aas\tˈɑːs\nÅl\tˈoːl\nåL\tˈɔl|ˈɔl̩\n",
            )

    def test_rejects_a_transcription_that_disagrees_with_nofabet(self):
        archive = io.BytesIO()
        with ZipFile(archive, "w") as zipped:
            zipped.writestr(
                "written.csv",
                "wordform,nofabet_transcription,ipa_transcription\nÅl,OA L,'uːl\n",
            )
        with self.assertRaisesRegex(ValueError, "NoFAbet/IPA mismatch"):
            list(packed_entries(archive, "written.csv"))

    def test_checked_in_language_data_matches_manifest_pins(self):
        nb = PINS["nb_uttale"]
        pinned = {nb["catalogue_snapshot"]: nb["catalogue_snapshot_sha256"]}
        pinned.update({
            f"crates/engine/data/common-{locale}.txt": pin["list_sha256"]
            for locale, pin in PINS["frequency_lists"].items()
        })
        for path, sha256 in pinned.items():
            self.assertEqual(hashlib.sha256((ROOT / path).read_bytes()).hexdigest(), sha256, path)

    def test_prefers_function_readings_then_frequency_and_drops_expansions(self):
        archive = io.BytesIO()
        with ZipFile(archive, "w") as zipped:
            zipped.writestr(
                "written.csv",
                "wordform,pos,nofabet_transcription,ipa_transcription\n"
                "for,NN,F OO1 R,'fuːr\n"
                "for,VB,F OO1 R,'fuːr\n"
                "for,KN,F OAH1 R,'fɔr\n"
                "bord,NN,B OO1 R,'buːr\n"
                "bord,NN,B OA1 R,'boːr\n"
                "bord,VB,B OO1 R,'buːr\n"
                "log,NN,L OAH0 G AH0 R IH2 T M AX0,lɔ.gɑ.\"rɪt.mə\n"
                "log,VB,L OA1 G,'loːg\n"
                "logaritme,NN,L OAH0 G AH0 R IH2 T M AX0,lɔ.gɑ.\"rɪt.mə\n",
            )
        self.assertEqual(
            b"".join(packed_entries(archive, "written.csv")).decode().splitlines(),
            ["bord\tˈbuːr|ˈboːr", "for\tˈfɔr|ˈfuːr", "log\tˈloːɡ", "logaritme\tlɔɡɑˈrɪtmə"],
        )

    def test_frequency_licences_and_release_asset_are_pinned(self):
        allowed = {"CC0-1.0", "CC-BY-4.0", "CC-BY-SA-4.0"}
        for pin in PINS["frequency_lists"].values():
            self.assertIn(pin["license"], allowed)
        packed = PINS["nb_uttale"]["release"]
        self.assertRegex(packed["url"], r"/releases/download/[^/]+/east-written\.tsv\.gz$")
        self.assertRegex(packed["sha256"], r"^[a-f0-9]{64}$")
        self.assertGreater(packed["bytes"], 0)
        self.assertTrue((ROOT / "NOTICE").is_file())
