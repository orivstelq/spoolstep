"""Summarize the five macOS process samples per workload."""
import re
from pathlib import Path
from statistics import median

raw = Path(__file__).parent / "raw"
labels = ("tag", "base", "candidate", "checkpoints")
for label in (*labels, "capture", *("interleaved/" + label for label in labels)):
    text = (raw / f"{label}.txt").read_text()
    samples = text.split("peak memory footprint")[:-1]
    assert len(samples) == 15
    for i, name in enumerate(("loop", "heap", "call")):
        group = samples[i * 5 : i * 5 + 5]
        assert all(f"{name} compile_ns=" in s for s in group)
        fields = ["compile_ns", "forward_Mips", "reverse_Mips"]
        if label.endswith("checkpoints"):
            fields += ["checkpoint_bytes", "undo_bytes", "seek_ns", "replay_Mips", "exact_restore_ns"]
        if label == "capture":
            fields = ["checkpoints=false boundary_ns", "checkpoints=true boundary_ns"]
        metrics = {}
        for key in fields:
            values = [float(re.search(rf"{key}=([0-9.]+)", s)[1]) for s in group]
            metrics[key] = median(values)
        rss = [int(re.search(r"(\d+)\s+maximum resident set size", s)[1]) for s in group]
        metrics.update(rss_median=median(rss), rss_max=max(rss))
        print(label, name, *(f"{k}={v}" for k, v in metrics.items()))
