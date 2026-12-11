"""Compares several models calibrated with calibrate.py, at an equal stranger acceptance rate.

    python tools/compare_results.py RESULTS_DIR [--targets 0.001 0.0001]

RESULTS_DIR contains one folder per model, each with enroll1/, enroll3/…
(output of calibrate.py --enroll 1 3 --out RESULTS_DIR/<model>).

Thresholds do not have the same scale from one model to another, so we compare
false rejects at the threshold where each model accepts at most a given proportion
of strangers (people outside the site recognised as someone from the site).
"""

from __future__ import annotations

import argparse
import csv
import json
from pathlib import Path


def load_rows(path: Path) -> list[dict]:
    with open(path) as f:
        return [{k: float(v) for k, v in r.items()} for r in csv.DictReader(f)]


def main() -> None:
    p = argparse.ArgumentParser()
    p.add_argument("results", type=Path)
    p.add_argument("--targets", type=float, nargs="+", default=[0.001, 0.0001])
    args = p.parse_args()

    for target in args.targets:
        print(f"\nAu seuil le plus bas où au plus {target:.2%} des inconnus sont acceptés :")
        print(f"{'modèle':<26} {'enrôl.':>6} {'seuil':>6} {'faux rejet':>11} {'faux accepté':>13} {'inconnus':>9}")
        for model_dir in sorted(d for d in args.results.iterdir() if d.is_dir()):
            for enroll_dir in sorted(d for d in model_dir.iterdir() if d.is_dir()):
                rows = load_rows(enroll_dir / "thresholds.csv")
                ok = [r for r in rows if r["unknown_accepted"] <= target]
                if not ok:
                    print(f"{model_dir.name:<26} {enroll_dir.name[6:]:>6}  aucun seuil ≤ 0.80")
                    continue
                r = ok[0]
                print(f"{model_dir.name:<26} {enroll_dir.name[6:]:>6} {r['threshold']:6.2f} "
                      f"{r['false_reject_1toN']:11.2%} {r['false_accept_1toN']:13.4%} {r['unknown_accepted']:9.4%}")

    print(f"\n{'modèle':<26} {'EER 1:1':>8} {'seuil EER':>10} {'même pers. 1er centile':>23} {'différentes max':>16}")
    for model_dir in sorted(d for d in args.results.iterdir() if d.is_dir()):
        s = json.loads((next(d for d in sorted(model_dir.iterdir()) if d.is_dir()) / "summary.json").read_text())
        print(f"{model_dir.name:<26} {s['eer']:8.2%} {s['eer_threshold']:10.2f} {s['genuine_p1']:23.3f} {s['impostor_max']:16.3f}")


if __name__ == "__main__":
    main()
