#!/usr/bin/env python3
"""Build the release adapters from independent, relocatable Cargo workspaces."""
import argparse
import hashlib
import os
from pathlib import Path
import shutil
import subprocess

ROOT = Path(__file__).resolve().parent.parent
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("output", type=Path)
parser.add_argument("--single", action="store_true", help="one build for an independent packaging rehearsal")
args = parser.parse_args()
output = args.output.resolve()
output.mkdir(parents=True, exist_ok=False)
names = ("spoolstep-dap", "spoolstep-suite")
hashes = {}
for label in (("round a",) if args.single else ("round a", "round b")):
    work = output / label
    source = work / "source"
    adapter = source / "adapters/native"
    adapter.mkdir(parents=True)
    # Cargo derives external path-package identity from its absolute path. Build
    # the same two crates within a temporary common workspace instead.
    shutil.copytree(ROOT / "src", source / "src")
    shutil.copytree(ROOT / "adapters/native/src", adapter / "src")
    shutil.copy2(ROOT / "adapters/native/Cargo.toml", adapter / "Cargo.toml")
    shutil.copy2(ROOT / "adapters/native/Cargo.lock", source / "Cargo.lock")
    (source / "Cargo.toml").write_text(
        (ROOT / "Cargo.toml").read_text()
        + '\n[workspace]\nmembers = ["adapters/native"]\nresolver = "3"\n'
    )
    env = os.environ.copy()
    cargo_home = Path(env.get("CARGO_HOME", Path.home() / ".cargo")).resolve()
    env.pop("RUSTFLAGS", None)
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(
        [f"--remap-path-prefix={work}=/spoolstep-build",
         f"--remap-path-prefix={cargo_home}=/cargo"]
    )
    env["SOURCE_DATE_EPOCH"] = "1700000000"
    env["TZ"] = "UTC"
    env["LC_ALL"] = "C"
    env["CARGO_TARGET_DIR"] = str(work / "target")
    with (work / "build.log").open("w") as log:
        subprocess.run(["cargo", "-V"], cwd=source, env=env, stdout=log, check=True)
        subprocess.run(["rustc", "-Vv"], cwd=source, env=env, stdout=log, check=True)
        subprocess.run(
            ["cargo", "build", "--release", "--locked", "-p", "spoolstep-native-adapters"],
            cwd=source, env=env, stdout=log, stderr=subprocess.STDOUT, check=True
        )
    hashes[label] = {}
    for name in names:
        artifact = work / "target/release" / name
        hashes[label][name] = hashlib.sha256(artifact.read_bytes()).hexdigest()
        print(label, name, hashes[label][name], flush=True)
manifest = output / "checksums.txt"
manifest.write_text("".join(
    f"{digest}  {label}/{name}\n"
    for label, files in hashes.items() for name, digest in files.items()
))
if not args.single and hashes["round a"] != hashes["round b"]:
    raise SystemExit("Adapter bytes differ between independent builds")
for name in names:
    shutil.copy2(output / "round a" / "target/release" / name, output / name)
print("PASS built release adapters" if args.single else "PASS identical adapter bytes")
