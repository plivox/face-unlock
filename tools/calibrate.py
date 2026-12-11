"""Calibration: false accepts and false rejects by threshold.

    python tools/calibrate.py DIR [--enroll 1] [--site-size 30 --trials 200] [--out results/]

DIR contains one subfolder per person, with several photos each:

    DIR/
      p01/ 1.jpg 2.jpg 3.jpg ...
      p02/ ...

Use pseudonyms (p01, p02…) as folder names. The script keeps no
photo or template: it only writes scores and a summary.

Three measures:
  1:1      every pair of photos: same person (must be accepted) or not (must be rejected).
  1:N      what the tablet does: each photo is compared with all the people
           enrolled on the site (--enroll photos each); the best one is kept.
             - correct accept: the right person, above the threshold;
             - FALSE ACCEPT:   another person above the threshold (clocking in under someone else's name);
             - false reject:   below the threshold; the person tries again or uses their PIN code.
  unknown  photos of people who are not on the site: any acceptance is
           a false accept (a stranger recognised as someone from the site).

By default, the site includes everyone who has enough photos. With
--site-size K --trials R, R sites of K people are drawn at random (useful with a
large public dataset, to imitate a real site).
"""

from __future__ import annotations

import argparse
import csv
import json
import sys
from collections import Counter
from pathlib import Path

import cv2
import numpy as np

# facecore.py sits next to this script.
sys.path.insert(0, str(Path(__file__).resolve().parent))

from facecore import RECOGNIZERS, Analyzer  # noqa: E402

EXTS = {".jpg", ".jpeg", ".png", ".bmp", ".webp"}
THRESHOLDS = np.round(np.arange(0.20, 0.801, 0.01), 2)
EDGES = np.linspace(-1.0, 1.0, 2001)  # bins of 0.001: thresholds fall on edges


def load(dataset: Path, analyzer: Analyzer, only_ok: bool, max_per_person: int | None, pick: str):
    pids, rels, embs = [], [], []
    reasons: Counter = Counter()
    examples: list[tuple[str, str]] = []
    issues: Counter = Counter()
    person_dirs = sorted(p for p in dataset.iterdir() if p.is_dir())
    for n, person_dir in enumerate(person_dirs):
        if n and n % 500 == 0:
            print(f"  … {n}/{len(person_dirs)} personnes", flush=True)
        imgs = sorted(p for p in person_dir.iterdir() if p.suffix.lower() in EXTS)
        for img_path in imgs[:max_per_person]:
            rel = f"{person_dir.name}/{img_path.name}"
            img = cv2.imread(str(img_path))
            if img is None:
                reasons["illisible"] += 1
                examples.append((rel, "illisible"))
                continue
            res = analyzer.analyze(img, pick=pick)
            if res.face is None:
                reasons["aucun visage"] += 1
                examples.append((rel, "aucun visage"))
                continue
            if res.faces_count > 1:
                reasons[f"plusieurs visages ({'le plus grand' if pick == 'largest' else 'le plus central'} est gardé)"] += 1
            if not res.quality["ok"]:
                issues.update(res.quality["issues"])
                if only_ok:
                    reasons["qualité insuffisante (écartée)"] += 1
                    continue
            pids.append(person_dir.name)
            rels.append(rel)
            embs.append(res.embedding.astype(np.float32))
    return np.array(pids), np.array(rels), np.stack(embs), reasons, examples, issues


def pair_scores(pids: np.ndarray, rels: np.ndarray, E: np.ndarray, block: int = 2048, worst: int = 20):
    """Scores of all pairs, in blocks. Returns the scores of the "same person"
    pairs, the histogram of "different people" pairs and the worst of the latter."""
    codes = np.unique(pids, return_inverse=True)[1]
    genuine = []
    for c in np.unique(codes):
        idx = np.nonzero(codes == c)[0]
        if len(idx) > 1:
            s = E[idx] @ E[idx].T
            genuine.append(s[np.triu_indices(len(idx), 1)])
    genuine = np.concatenate(genuine) if genuine else np.array([])

    hist = np.zeros(len(EDGES) - 1, dtype=np.int64)
    top: list[tuple[float, int, int]] = []
    n = len(E)
    for a in range(0, n, block):
        s = E[a:a + block] @ E.T
        rows = np.arange(a, min(a + block, n))[:, None]
        mask = (np.arange(n)[None, :] > rows) & (codes[a:a + block, None] != codes[None, :])
        vals = s[mask]
        hist += np.histogram(vals, EDGES)[0]
        if vals.size:
            k = min(worst, vals.size)
            part = np.argpartition(vals, -k)[-k:]
            r, c = np.nonzero(mask)
            top += [(float(vals[j]), int(r[j] + a), int(c[j])) for j in part]
            top = sorted(top, reverse=True)[:worst]
    worst_pairs = [(rels[i], rels[j], s) for s, i, j in top]
    return genuine, hist, worst_pairs


def count_at_or_above(hist: np.ndarray, t: float) -> int:
    return int(hist[int(round((t + 1.0) * 1000)):].sum())


def identification(pids, rels, E, n_enroll: int, site_size: int | None, trials: int, seed: int):
    """1:N scores. For each trial: (best score, right person?) for the photos
    of people on the site, and the best score for the photos of strangers."""
    rng = np.random.default_rng(seed)
    people, codes = np.unique(pids, return_inverse=True)
    by_person = [np.nonzero(codes == c)[0] for c in range(len(people))]
    eligible = np.array([c for c, idx in enumerate(by_person) if len(idx) > n_enroll])
    if len(eligible) < 2:
        return None
    k = len(eligible) if site_size is None else min(site_size, len(eligible))
    known_best, known_correct, unknown_best, errors = [], [], [], []
    for _ in range(trials if site_size else 1):
        site = rng.choice(eligible, k, replace=False) if site_size else eligible
        gal_idx = np.concatenate([by_person[c][:n_enroll] for c in site])
        G = E[gal_idx]                                       # (k*n, 128)
        probe_idx = np.concatenate([by_person[c][n_enroll:] for c in site])
        probe_true = np.concatenate([np.full(len(by_person[c]) - n_enroll, j) for j, c in enumerate(site)])
        per_person = (E[probe_idx] @ G.T).reshape(len(probe_idx), k, n_enroll).max(-1)
        best = per_person.argmax(1)
        known_best.append(per_person[np.arange(len(best)), best])
        known_correct.append(best == probe_true)
        for i in np.nonzero(best != probe_true)[0][:5]:
            errors.append((rels[probe_idx[i]], people[site[best[i]]], float(per_person[i, best[i]])))

        outside = np.setdiff1d(np.arange(len(E)), np.concatenate([by_person[c] for c in site]))
        if site_size is None:
            # Full site: each person is removed from the list in turn.
            all_idx = np.concatenate([by_person[c] for c in site])
            owner = np.concatenate([np.full(len(by_person[c]), j) for j, c in enumerate(site)])
            s = (E[all_idx] @ G.T).reshape(len(all_idx), k, n_enroll).max(-1)
            s[np.arange(len(all_idx)), owner] = -np.inf
            unknown_best.append(s.max(1))
        if outside.size:
            unknown_best.append((E[outside] @ G.T).max(1))
    return {
        "site_size": int(k), "trials": trials if site_size else 1,
        "known_best": np.concatenate(known_best), "known_correct": np.concatenate(known_correct),
        "unknown_best": np.concatenate(unknown_best) if unknown_best else np.array([]),
        "errors": errors,
    }


def rule_of_three(n: int) -> float:
    """95% upper bound of a rate when 0 errors are observed over n trials."""
    return 3.0 / n if n else float("nan")


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("dataset", type=Path)
    p.add_argument("--enroll", type=int, nargs="+", default=[1],
                   help="photos d'enrôlement par personne ; plusieurs valeurs possibles, ex. 1 3")
    p.add_argument("--site-size", type=int, help="nombre de personnes par site simulé (défaut : toutes)")
    p.add_argument("--trials", type=int, default=100, help="sites simulés avec --site-size (défaut 100)")
    p.add_argument("--max-per-person", type=int, help="photos analysées au plus par personne")
    p.add_argument("--recognizer", default="sface_2021dec", choices=sorted(RECOGNIZERS))
    p.add_argument("--only-ok", action="store_true", help="écarter les photos de qualité insuffisante")
    p.add_argument("--pick", default="largest", choices=["largest", "center"],
                   help="visage gardé s'il y en a plusieurs : le plus grand (tablette) ou le plus central (LFW)")
    p.add_argument("--threads", type=int, default=1)
    p.add_argument("--seed", type=int, default=0)
    p.add_argument("--out", type=Path, help="dossier pour les CSV et le résumé JSON")
    args = p.parse_args()

    analyzer = Analyzer(recognizer=args.recognizer, threads=args.threads)
    pids, rels, E, reasons, examples, issues = load(args.dataset, analyzer, args.only_ok,
                                                    args.max_per_person, args.pick)
    n_people = len(np.unique(pids))
    print(f"Modèle {analyzer.model_id} · {n_people} personnes · {len(E)} photos retenues")
    for why, n in reasons.most_common():
        print(f"  {n:6d} × {why}")
    for rel, why in examples[:10]:
        print(f"         ex. {rel} : {why}")
    if issues:
        print("  défauts de qualité relevés : " + ", ".join(f"{k} {v}" for k, v in issues.most_common()))
    if n_people < 2:
        sys.exit("Il faut au moins deux personnes.")

    g, imp_hist, worst = pair_scores(pids, rels, E)
    n_imp = int(imp_hist.sum())
    for n_enroll in args.enroll:
        out = (args.out / f"enroll{n_enroll}" if len(args.enroll) > 1 else args.out) if args.out else None
        print(f"\n{'=' * 24} enrôlement : {n_enroll} photo(s) par personne {'=' * 24}")
        ident = identification(pids, rels, E, n_enroll, args.site_size, args.trials, args.seed)

        print(f"\n1:1  {len(g):,} paires même personne · {n_imp:,} paires personnes différentes".replace(",", "'"))
        if len(g):
            print(f"     même personne : min {g.min():.3f}  1er centile {np.percentile(g, 1):.3f}  médiane {np.median(g):.3f}")
        if worst:
            print(f"     différentes   : max {worst[0][2]:.3f}")
        if ident:
            print(f"1:N  sites de {ident['site_size']} personnes ({n_enroll} photo(s) d'enrôlement chacune), "
                  f"{ident['trials']} tirage(s) · {len(ident['known_best']):,} essais de gens du site · "
                  f"{len(ident['unknown_best']):,} essais d'inconnus".replace(",", "'"))

        rows = []
        for t in THRESHOLDS:
            r = {"threshold": float(t),
                 "far_1to1": count_at_or_above(imp_hist, t) / n_imp if n_imp else float("nan"),
                 "frr_1to1": float((g < t).mean()) if len(g) else float("nan")}
            if ident:
                kb, kc, ub = ident["known_best"], ident["known_correct"], ident["unknown_best"]
                r["accept_ok_1toN"] = float(((kb >= t) & kc).mean())
                r["false_accept_1toN"] = float(((kb >= t) & ~kc).mean())
                r["false_reject_1toN"] = float((kb < t).mean())
                r["unknown_accepted"] = float((ub >= t).mean()) if len(ub) else float("nan")
            rows.append(r)

        head = f"{'seuil':>6} {'FAR 1:1':>9} {'FRR 1:1':>9}"
        if ident:
            head += f" │ {'1:N ok':>8} {'1:N faux+':>9} {'1:N rejet':>9} │ {'inconnu+':>9}"
        print("\n" + head)
        for r in rows:
            if round(r["threshold"] * 100) % 5 == 0:
                line = f"{r['threshold']:6.2f} {r['far_1to1']:9.4%} {r['frr_1to1']:9.2%}"
                if ident:
                    line += (f" │ {r['accept_ok_1toN']:8.2%} {r['false_accept_1toN']:9.4%} "
                             f"{r['false_reject_1toN']:9.2%} │ {r['unknown_accepted']:9.4%}")
                print(line)

        def no_false_accept(r):
            return r["far_1to1"] == 0 and (not ident or (r["false_accept_1toN"] == 0 and r["unknown_accepted"] == 0))

        safe = [r for r in rows if no_false_accept(r)]
        eer = min(rows, key=lambda r: abs(r["far_1to1"] - r["frr_1to1"]))
        summary = {
            "model_id": analyzer.model_id,
            "people": n_people, "images": len(E), "enroll_per_person": n_enroll,
            "genuine_pairs": len(g), "impostor_pairs": n_imp,
            "genuine_min": float(g.min()) if len(g) else None,
            "genuine_p1": float(np.percentile(g, 1)) if len(g) else None,
            "impostor_max": worst[0][2] if worst else None,
            "eer_threshold": eer["threshold"], "eer": (eer["far_1to1"] + eer["frr_1to1"]) / 2,
            "lowest_threshold_without_false_accept": safe[0]["threshold"] if safe else None,
            "far_upper_bound_95_1to1": rule_of_three(n_imp),
            "opencv_default_threshold": 0.363,
        }
        if ident:
            summary.update({
                "site_size": ident["site_size"], "trials": ident["trials"],
                "known_probes": len(ident["known_best"]), "unknown_probes": len(ident["unknown_best"]),
                "frr_1toN_at_that_threshold": safe[0]["false_reject_1toN"] if safe else None,
                "far_upper_bound_95_unknown": rule_of_three(len(ident["unknown_best"])),
            })
        print(f"\nEER 1:1 ≈ {summary['eer']:.2%} au seuil {summary['eer_threshold']:.2f}")
        if safe:
            msg = f"Seuil le plus bas sans aucun faux accepté : {safe[0]['threshold']:.2f}"
            if ident:
                msg += f" → {safe[0]['false_reject_1toN']:.1%} de faux rejets en 1:N"
            print(msg)
            print(f"0 faux accepté sur {n_imp:,} paires : le taux réel reste ≤ {rule_of_three(n_imp):.4%} (95 %).".replace(",", "'"))
        else:
            print("Aucun seuil testé jusqu'à 0.80 n'évite tous les faux acceptés.")
        if worst:
            print("\nPaires de personnes différentes les plus proches (erreurs d'étiquette possibles) :")
            for a, b, s in worst[:8]:
                print(f"  {s:.3f}  {a}  ↔  {b}")

        if out:
            out.mkdir(parents=True, exist_ok=True)
            with open(out / "thresholds.csv", "w", newline="") as f:
                w = csv.DictWriter(f, fieldnames=list(rows[0]))
                w.writeheader()
                w.writerows(rows)
            with open(out / "score_histograms.csv", "w", newline="") as f:
                w = csv.writer(f)
                w.writerow(["bin_start", "same_person", "different_people"])
                gh = np.histogram(g, EDGES)[0] if len(g) else np.zeros_like(imp_hist)
                w.writerows((f"{EDGES[i]:.3f}", int(gh[i]), int(imp_hist[i]))
                            for i in range(len(imp_hist)) if gh[i] or imp_hist[i])
            with open(out / "worst_impostor_pairs.csv", "w", newline="") as f:
                w = csv.writer(f)
                w.writerow(["image_a", "image_b", "score"])
                w.writerows((a, b, f"{s:.4f}") for a, b, s in worst)
            if ident:
                with open(out / "identification_errors.csv", "w", newline="") as f:
                    w = csv.writer(f)
                    w.writerow(["probe", "taken_for", "score"])
                    w.writerows((r, b, f"{s:.4f}") for r, b, s in ident["errors"])
            (out / "summary.json").write_text(json.dumps(summary, indent=2))
            print(f"\nRésultats écrits dans {out}/ (scores seulement, aucune empreinte).")


if __name__ == "__main__":
    main()
