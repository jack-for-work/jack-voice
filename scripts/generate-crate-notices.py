"""Regenerate the Rust crate portion of THIRD_PARTY_NOTICES."""

import argparse
from pathlib import Path
import subprocess


ROOT = Path(__file__).resolve().parents[1]
NOTICES = ROOT / "THIRD_PARTY_NOTICES"
SECTION = b"--- Rust crate licences ---\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="fail if the generated notices differ")
    args = parser.parse_args()
    output = subprocess.check_output(
        ["cargo", "about", "generate", "--locked", "--workspace", "--fail", "scripts/crate-notices.hbs"],
        cwd=ROOT,
    )
    if not output.startswith(SECTION):
        raise SystemExit("cargo-about output is missing the Rust crate licences heading")
    generated = b"\n".join(line.rstrip() for line in output.split(b"\n")).rstrip(b"\n") + b"\n"
    committed = NOTICES.read_bytes()
    prefix, _, _ = committed.partition(SECTION)
    notices = prefix.rstrip(b"\n") + b"\n\n" + generated
    if args.check:
        if notices != committed:
            raise SystemExit("Rust crate notices differ. Run python scripts/generate-crate-notices.py")
    else:
        NOTICES.write_bytes(notices)


if __name__ == "__main__":
    main()
