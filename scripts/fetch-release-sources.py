"""Download and verify the corresponding native-library source archives."""

import argparse
import hashlib
from pathlib import Path
import subprocess
import tempfile


SOURCES = {
    "espeak-ng-1.52.0-source.tar.gz": (
        "https://codeload.github.com/espeak-ng/espeak-ng/tar.gz/4870adfa25b1a32b4361592f1be8a40337c58d6c",
        "cd83f84c4e495f281ac14e919aecf2834306ec1ea1b498de8ef6000f3a0f90de",
    ),
    "eldc-0.4.0-source.tar.gz": (
        "https://codeload.github.com/nitotm/eldc/tar.gz/4dbce73777891a96886b4648ffe2bfd5c763688d",
        "8cc9104755077f549e0ab477c41770086a88f1a45964d2f874ff65263337928a",
    ),
    "onnxruntime-1.24.2-source.tar.gz": (
        "https://codeload.github.com/pykeio/onnxruntime/tar.gz/058787ceead760166e3c50a0a4cba8a833a6f53f",
        "effd7da5ab292b18618e2d0675daba14dceef62d04ab3d7adf1c0ffb8a4eeb01",
    ),
}


def download_sources(directory):
    with tempfile.TemporaryDirectory(dir=directory) as temp:
        for name, (url, expected) in SOURCES.items():
            path = Path(temp) / name
            subprocess.run(
                ["curl", "--fail", "--silent", "--show-error", "--location", "--retry", "2",
                 "--output", path, url],
                check=True,
            )
            with path.open("rb") as data:
                if hashlib.file_digest(data, "sha256").hexdigest() != expected:
                    raise ValueError(f"{name} SHA-256 mismatch")
        for name in SOURCES:
            (Path(temp) / name).replace(directory / name)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    try:
        download_sources(parser.parse_args().directory)
    except ValueError as error:
        raise SystemExit(str(error)) from None
