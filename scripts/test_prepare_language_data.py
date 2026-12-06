import io
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile

from prepare_language_data import packed_entries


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
