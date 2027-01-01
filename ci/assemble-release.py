#!/usr/bin/env python3
"""Assemble target-specific GitHub Release files from a successful Verify run."""
import argparse
import gzip
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tarfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
VERSION = "0.3.0"
TARGETS = (
    ("macos-15", "aarch64-apple-darwin", "darwin-arm64"),
    ("ubuntu-24.04", "x86_64-unknown-linux-gnu", "linux-x64"),
)
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("artifacts", type=Path)
parser.add_argument("output", type=Path)
parser.add_argument("--commit", required=True)
args = parser.parse_args()
commit = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
if commit != args.commit:
    raise SystemExit("Assembly checkout does not match the qualified commit")
out = args.output.resolve()
out.mkdir(parents=True, exist_ok=False)

def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()

def one(directory, pattern):
    matches = list(directory.rglob(pattern))
    if len(matches) != 1:
        raise SystemExit(f"Expected one {pattern}, found {len(matches)}")
    return matches[0]

def archive(name, files):
    """Write reproducible gzip and tar metadata when creating the artifact."""
    with (out / name).open("wb") as raw:
        with gzip.GzipFile(filename="", fileobj=raw, mtime=0) as compressed:
            with tarfile.open(fileobj=compressed, mode="w|", format=tarfile.PAX_FORMAT) as tar:
                for path, entry in sorted(files, key=lambda item: item[1]):
                    info = tar.gettarinfo(path, entry)
                    info.uid = info.gid = 0
                    info.uname = info.gname = ""
                    info.mtime = 1700000000
                    info.mode = 0o755 if path.stat().st_mode & 0o111 else 0o644
                    with path.open("rb") as source:
                        tar.addfile(info, source)

def entries(directory, prefix):
    return [(p, f"{prefix}/{p.relative_to(directory)}") for p in directory.rglob("*") if p.is_file()]

licenses = [(ROOT / "LICENSE", "LICENSE"), (ROOT / "docs/third-party-licenses.txt", "THIRD-PARTY.txt"),
            (ROOT / "web/THIRD-PARTY.txt", "SELF-CELL-LICENSE.txt")]
verified_web = None
crate = None
recipe = None
target_records = []
for os_label, target, platform in TARGETS:
    directory = args.artifacts / f"spoolstep-{os_label}"
    round_a = one(directory, "round-a")
    round_b = one(directory, "round-b")
    manifest = round_a / "manifest.sha256"
    if manifest.read_bytes() != (round_b / "manifest.sha256").read_bytes():
        raise SystemExit(f"{target}: clean rehearsal manifest mismatch")
    cli = one(directory, f"spoolstep-{VERSION}-{target}.tar.gz")
    with tarfile.open(cli, "r:gz") as package:
        evidence = package.extractfile(f"spoolstep-{VERSION}-{target}/COMMIT")
        if evidence is None or evidence.read().decode().strip() != commit:
            raise SystemExit(f"{target}: CLI source mismatch")
        toolchain = package.extractfile(f"spoolstep-{VERSION}-{target}/TOOLCHAIN")
        if toolchain is None:
            raise SystemExit(f"{target}: toolchain identity missing")
        toolchain = toolchain.read().decode().strip()
    sidecar = one(directory, f"{cli.name}.sha256")
    if sidecar.read_text().split()[0] != sha(cli):
        raise SystemExit(f"{target}: CLI archive checksum mismatch")
    shutil.copy2(cli, out / cli.name)
    shutil.copy2(sidecar, out / sidecar.name)
    dap = one(directory, "spoolstep-dap")
    suite = one(directory, "spoolstep-suite")
    checks = one(directory, "checksums.txt").read_text().splitlines()
    for binary in (dap, suite):
        hashes = [line.split()[0] for line in checks if line.endswith("/" + binary.name)]
        if hashes != [sha(binary), sha(binary)]:
            raise SystemExit(f"{target}: distributed adapter mismatch")
    vsix = one(directory, f"spoolstep-debugger-{VERSION}-{platform}.vsix")
    with zipfile.ZipFile(vsix) as ext:
        if ext.read("extension/bin/spoolstep-dap") != dap.read_bytes():
            raise SystemExit(f"{target}: VSIX does not contain the qualified DAP")
    shutil.copy2(vsix, out / vsix.name)
    archive(f"spoolstep-adapters-{VERSION}-{target}.tar.gz",
            [(dap, "spoolstep-dap"), (suite, "spoolstep-suite"), *licenses])
    candidate_crate = one(directory, f"spoolstep-{VERSION}.crate")
    candidate_recipe = one(directory, "consumer.json")
    if crate and sha(crate) != sha(candidate_crate):
        def crate_contents(path):
            with tarfile.open(path, "r:gz") as package:
                return {member.name: hashlib.sha256(package.extractfile(member).read()).hexdigest()
                        for member in package.getmembers() if member.isfile()}
        if crate_contents(crate) != crate_contents(candidate_crate):
            raise SystemExit("Packaged crate source differs across platform builds")
    if recipe and sha(recipe) != sha(candidate_recipe):
        raise SystemExit("Synthetic recipe differs between platform builds")
    crate, recipe = candidate_crate, candidate_recipe
    if os_label == "ubuntu-24.04":
        verified_web = round_a / "web"
        expected = dict((name.removeprefix("./web/"), digest)
                        for digest, name in (line.split("  ", 1) for line in manifest.read_text().splitlines())
                        if name.startswith("./web/"))
        actual = {str(p.relative_to(verified_web)): sha(p) for p in verified_web.rglob("*") if p.is_file()}
        if expected != actual:
            raise SystemExit("Static bundle checksum mismatch")
    target_records.append({"target": target, "dap_sha256": sha(dap), "suite_sha256": sha(suite),
                           "native_archive_sha256": sha(cli), "vsix_sha256": sha(vsix),
                           "crate_sha256": sha(candidate_crate), "toolchain": toolchain})
assert crate and recipe and verified_web
shutil.copy2(crate, out / crate.name)
shutil.copy2(recipe, out / "shipping-failure.json")
consumer_names = subprocess.check_output(["git", "ls-files", "-z", "--", "consumer"], cwd=ROOT).decode().strip("\0").split("\0")
archive(f"spoolstep-consumer-{VERSION}.tar.gz",
        [*((ROOT / name, name) for name in consumer_names), (crate, crate.name), *licenses])
archive(f"spoolstep-web-{VERSION}.tar.gz", entries(verified_web, "spoolstep-web"))
manifest = {"commit": commit, "version": VERSION, "replay_schema": "spoolstep-recipe-1",
            "editor_version": "1.151.1", "targets": target_records,
            "build": "ci/qualify-target.sh; ci/repro-adapters.py; ci/rehearse-phase3.sh",
            "files": [{"file": p.name, "size": p.stat().st_size, "sha256": sha(p)}
                      for p in sorted(out.iterdir()) if p.is_file()]}
(out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
(out / "SHA256SUMS").write_text("".join(f"{sha(p)}  {p.name}\n" for p in sorted(out.iterdir()) if p.is_file()))
print("PASS staged release assets", commit)
print("SHA256SUMS", sha(out / "SHA256SUMS"))
