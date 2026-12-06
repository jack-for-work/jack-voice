import gzip
import hashlib
import io
import json
import os
import shutil
import subprocess
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from zipfile import ZipFile

from prepare_language_data import PINS, ROOT, packed_entries


class PrepareLanguageDataTest(unittest.TestCase):
    def test_sorts_folded_spelling_and_keeps_unfolded_alternates(self):
        member = "written.csv"
        csv = (
            "wordform,pos,nofabet_transcription,ipa_transcription\n"
            "Ål,NN,OA L,'oːl\n"
            "åL,NN,OAH L,'ɔl\n"
            "åL,NN,OAH LX,'ɔl̩\n"
            "Aas,NN,AA S,'ɑːs\n"
            "åL,NN,OAH L,'ɔl\n"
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
                "wordform,pos,nofabet_transcription,ipa_transcription\nÅl,NN,OA L,'uːl\n",
            )
        with self.assertRaisesRegex(ValueError, "NoFAbet/IPA mismatch"):
            list(packed_entries(archive, "written.csv"))

    def test_checked_in_language_data_matches_manifest_pins(self):
        nb = PINS["nb_uttale"]
        pinned = {nb["catalogue_snapshot"]: nb["catalogue_snapshot_sha256"]}
        for source in PINS["frequency_lists"].values():
            data = ROOT / source["list_path"]
            content = gzip.decompress(data.read_bytes()) if data.suffix == ".gz" else data.read_bytes()
            self.assertEqual(hashlib.sha256(content).hexdigest(), source["list_sha256"], str(data))
            if "license_snapshot" in source:
                pinned[source["license_snapshot"]] = source["license_snapshot_sha256"]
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
                "er,NN,EE1 AX0 R,'eː.ər\n"
                "er,VB,AE1 R,'æːr\n"
                "kan,NN,K AA1 N,'kɑːn\n"
                "kan,NN,K AA1 N,'kɑːn\n"
                "kan,VB,K AH1 N,'kɑn\n"
                "ser,NN,EH1 S AX0 R,'ɛ.sər\n"
                "ser,VB,S EE1 R,'seːr\n"
                "log,NN,L OAH0 G AH0 R IH2 T M AX0,lɔ.gɑ.\"rɪt.mə\n"
                "log,VB,L OA1 G,'loːg\n"
                "logaritme,NN,L OAH0 G AH0 R IH2 T M AX0,lɔ.gɑ.\"rɪt.mə\n",
            )
        self.assertEqual(
            b"".join(packed_entries(archive, "written.csv")).decode().splitlines(),
            [
                "bord\tˈbuːr|ˈboːr", "er\tˈæːr|ˈeːər", "for\tˈfɔr|ˈfuːr",
                "kan\tˈkɑn|ˈkɑːn", "log\tˈloːɡ", "logaritme\tlɔɡɑˈrɪtmə",
                "ser\tˈseːr|ˈɛsər",
            ],
        )

    def test_english_list_includes_common_word_forms(self):
        path = ROOT / PINS["frequency_lists"]["en"]["list_path"]
        words = set(path.read_text(encoding="utf-8").splitlines())
        expected = {"is", "called", "running", "opened", "later", "november",
                    "microsoft", "ai", "pr", "html", "claude", "windows", "done"}
        self.assertEqual(expected - words, set())

    def test_frequency_licences_and_release_asset_are_pinned(self):
        allowed = {"CC0-1.0", "CC-BY-4.0", "CC-BY-SA-4.0"}
        for pin in PINS["frequency_lists"].values():
            self.assertIn(pin["license"], allowed)
        packed = PINS["nb_uttale"]["release"]
        self.assertRegex(packed["url"], r"/releases/download/[^/]+/east-written(?:-r\d+)?\.tsv\.gz$")
        self.assertRegex(packed["sha256"], r"^[a-f0-9]{64}$")
        self.assertGreater(packed["bytes"], 0)
        self.assertIn("public", packed["anonymous_access"])
        self.assertTrue((ROOT / "NOTICE").is_file())

    def test_installer_verifies_and_replaces_a_corrupt_map_without_the_source_zip(self):
        root = Path(self.enterContext(TemporaryDirectory()))
        (root / "scripts").mkdir()
        script = root / "scripts/install-nb-lexicon.sh"
        shutil.copy(ROOT / "scripts/install-nb-lexicon.sh", script)
        release = root / "asset.gz"
        release.write_bytes(b"packed asset fixture")
        cache = root / "cache"
        packed = cache / "nb-uttale/east-written.tsv.gz"
        packed.parent.mkdir(parents=True)
        packed.write_bytes(b"bad contents")
        config = {"nb_uttale": {"path": str(packed.relative_to(cache)), "release": {
            "url": release.as_uri(), "bytes": release.stat().st_size,
            "sha256": hashlib.sha256(release.read_bytes()).hexdigest(),
        }}}
        (root / "models.json").write_text(json.dumps(config))
        env = dict(os.environ, JACK_VOICE_MODEL_CACHE=str(cache))
        env.pop("JACK_VOICE_GITHUB_TOKEN", None)
        installed = subprocess.check_output(["bash", str(script)], env=env, text=True).strip()
        self.assertEqual(Path(installed), packed)
        self.assertEqual(packed.read_bytes(), release.read_bytes())
        self.assertEqual(packed.stat().st_mode & 0o777, 0o644)

    def test_english_lemmas_exclude_capitalized_names_and_rank_30001(self):
        from prepare_language_data import english_lemmas

        source = io.StringIO(
            "rank\tlemma\tper_million\n"
            "1\tthe\t100\n2\tIngrid\t30\n29999\tquick\t1\n"
            "30000\tdeck\t1\n30001\tkommune\t1\n"
        )
        self.assertEqual(list(english_lemmas(source, 30_000)), ["the", "quick", "deck"])

    def test_private_download_failure_explains_anonymous_access(self):
        root = Path(self.enterContext(TemporaryDirectory()))
        (root / "scripts").mkdir()
        script = root / "scripts/install-nb-lexicon.sh"
        shutil.copy(ROOT / "scripts/install-nb-lexicon.sh", script)
        config = {"nb_uttale": {"path": "east-written.tsv.gz", "release": {
            "url": (root / "missing.gz").as_uri(), "bytes": 5, "sha256": "0" * 64,
        }}}
        (root / "models.json").write_text(json.dumps(config))
        env = dict(os.environ, JACK_VOICE_MODEL_CACHE=str(root / "cache"))
        env.pop("JACK_VOICE_GITHUB_TOKEN", None)
        failed = subprocess.run(["bash", str(script)], env=env, text=True, capture_output=True)
        self.assertNotEqual(failed.returncode, 0)
        self.assertIn("Anonymous downloads work once the repository is public", failed.stderr)
        self.assertIn("JACK_VOICE_GITHUB_TOKEN", failed.stderr)
