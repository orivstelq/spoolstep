#!/usr/bin/env python3
"""Copy only the static distribution whose bytes match the verified manifest."""
import argparse
import hashlib
from pathlib import Path
import shutil

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("download", type=Path)
parser.add_argument("output", type=Path)
args = parser.parse_args()
download = args.download.resolve()
candidates = [file.parent for file in download.rglob("engine.wasm")
              if file.parent.name == "web" and (file.parent.parent / "manifest.sha256").is_file()]
if len(candidates) != 1:
    raise SystemExit("Expected exactly one qualified static bundle and manifest")
source = candidates[0]
expected = {}
for line in (source.parent / "manifest.sha256").read_text().splitlines():
    digest, name = line.split("  ", 1)
    if name.startswith("./web/"):
        expected[name.removeprefix("./web/")] = digest
actual = {str(file.relative_to(source)): hashlib.sha256(file.read_bytes()).hexdigest()
          for file in source.rglob("*") if file.is_file()}
if not actual or actual != expected:
    raise SystemExit("Static content differs from the verified manifest")
for required in ("index.html", "landing.html", "documentation.html", "engine.wasm", "docs/editor.md"):
    if required not in actual:
        raise SystemExit(f"Missing required Pages file {required}")
shutil.copytree(source, args.output)
print(f"PASS verified all {len(actual)} static files")
