"""Five adjacent audited/candidate pairs for each workload and checkpoint mode."""
import argparse
import json
import platform
import re
import statistics
import subprocess
from pathlib import Path

parser = argparse.ArgumentParser()
parser.add_argument("--baseline", type=Path, required=True)
parser.add_argument("--output", type=Path, required=True)
args = parser.parse_args()
root = Path(__file__).resolve().parent.parent
output = args.output.resolve()
output.mkdir(parents=True, exist_ok=False)
subprocess.run(["rustc", "--version", "--verbose"], check=True, stdout=(output / "toolchain.txt").open("w"))
workloads = ["loop", "heap", "call"]
metrics = ["compile_ns", "forward_Mips", "reverse_Mips", "seek_ns", "replay_Mips", "exact_restore_ns", "checkpoint_bytes", "undo_bytes"]
for name, directory in [("audited", args.baseline.resolve()), ("candidate", root)]:
    lib = output / f"lib{name}.rlib"
    subprocess.run(["rustc", "--edition", "2024", "--crate-name", "spoolstep", "--crate-type", "rlib", "-O", str(directory / "src/lib.rs"), "-o", str(lib)], check=True)
    for mode in ["immediate", "checkpoint"]:
        command = ["rustc", "--edition", "2024", "-O", str(root / "benchmarks/measure.rs"), "--extern", f"spoolstep={lib}", "-o", str(output / f"{name}-{mode}")]
        if mode == "checkpoint":
            command.extend(["--cfg", "checkpoints"])
        subprocess.run(command, check=True)

def read_metrics(text: str) -> dict[str, float]:
    values = {}
    for metric in metrics:
        match = re.search(rf"{metric}=([\d.]+)", text)
        if match:
            values[metric] = float(match.group(1))
    rss = re.search(r"(\d+)\s+maximum resident set size", text)
    if rss:
        values["rss_bytes"] = int(rss.group(1))
    linux_rss = re.search(r"Maximum resident set size \(kbytes\): (\d+)", text)
    if linux_rss:
        values["rss_bytes"] = int(linux_rss.group(1)) * 1024
    return values

summary = []
for workload in workloads:
    for mode in ["immediate", "checkpoint"]:
        pairs = []
        for pair in range(5):
            one = {}
            order = ["audited", "candidate"] if pair % 2 == 0 else ["candidate", "audited"]
            for side in order:
                binary = output / f"{side}-{mode}"
                time = ["/usr/bin/time", "-l" if platform.system() == "Darwin" else "-v"]
                result = subprocess.run([*time, str(binary), workload], text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, check=True)
                (output / f"{workload}-{mode}-{pair+1}-{side}.txt").write_text(result.stdout)
                one[side] = read_metrics(result.stdout)
            pairs.append(one)
        table = {}
        for key in pairs[0]["audited"].keys():
            base = [pair["audited"][key] for pair in pairs]
            candidate = [pair["candidate"][key] for pair in pairs]
            ratios = [100 * (c / a - 1) for a, c in zip(base, candidate) if a > 0]
            change = statistics.median(ratios) if ratios else 0
            slower = sum(c < a for a, c in zip(base, candidate)) if key.endswith("Mips") else sum(c > a for a, c in zip(base, candidate))
            flag = (key in ("forward_Mips", "reverse_Mips") and change <= -10 and slower >= 4) or (key == "seek_ns" and change >= 20 and slower >= 4) or (key == "rss_bytes" and change >= 25 and slower >= 4)
            table[key] = {"audited_median": statistics.median(base), "candidate_median": statistics.median(candidate), "paired_change_percent": change, "regressed_pairs": slower, "triage": flag}
        summary.append({"workload": workload, "mode": mode, "metrics": table, "pairs": pairs})
        print(workload, mode, json.dumps(table))
(output / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
