"""Builds a model from models/catalog.json, ready to publish as an OCI artefact.

Used by CI (.github/workflows/models.yml), but can also be run by hand
from the repository root:

    python3 tools/build_model.py matrix [NAME ...]       # JSON list for CI
    python3 tools/build_model.py build NAME DIR --version 2026.12.11-1

`build` downloads the pinned source from the catalogue and checks its SHA-256 sum,
then copies the file (models already in ONNX) or exports it with export_onnx.py
(PyTorch weights; this then needs the environment from tools/requirements-export.txt).
It writes to DIR the ONNX file, `annotations.json` for `oras push` and
`build.json` (package reference, SHA-256 of the file).

NAME is the package name from the catalog (`yunet`, `edgeface-base`…); the
ONNX file keeps its full name inside the package.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import sys
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CATALOG = ROOT / "models" / "catalog.json"
ARTIFACT_TYPE = "application/vnd.faceunlock.model.v1"
LAYER_TYPE = "application/vnd.faceunlock.model.onnx"
PREFIX = "io.github.plivox.face-unlock"


def load() -> dict:
    return json.loads(CATALOG.read_text())


def stem(entry: dict) -> str:
    """File name without `.onnx` (the exported model's name)."""
    return entry["file"].removesuffix(".onnx")


def find(catalog: dict, name: str) -> dict:
    for e in catalog["models"]:
        if e["package"] == name:
            return e
    sys.exit(f"modèle inconnu : {name} (voir models/catalog.json)")


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        while chunk := f.read(1 << 20):
            h.update(chunk)
    return h.hexdigest()


def fetch(url: str, expected: str, dest: Path) -> Path:
    """Downloads `url` to `dest`, and rejects a file whose checksum differs."""
    if not dest.exists() or sha256(dest) != expected:
        print(f"téléchargement de {url}", flush=True)
        tmp = dest.with_suffix(dest.suffix + ".part")
        with urllib.request.urlopen(url, timeout=60) as r, tmp.open("wb") as f:
            shutil.copyfileobj(r, f, 1 << 20)
        tmp.replace(dest)
    got = sha256(dest)
    if got != expected:
        dest.unlink()
        sys.exit(f"somme SHA-256 inattendue pour {url} : {got} (attendu {expected})")
    return dest


def build(entry: dict, out: Path, cache: Path) -> dict:
    """Produces out/<file>; returns the annotations specific to this build."""
    src = entry["build"]
    kind = src["kind"]
    target = out / entry["file"]
    weights = cache / stem(entry)
    weights.mkdir(parents=True, exist_ok=True)
    extra: dict[str, str] = {}

    if kind == "download":
        shutil.copyfile(fetch(src["url"], src["sha256"], weights / entry["file"]), target)
    else:
        # The architectures are rewritten in export_onnx.py: only the weights are loaded.
        sys.path.insert(0, str(ROOT / "tools"))
        import export_onnx as ex
        import torch

        torch.set_grad_enabled(False)
        ex.OUT = out
        if kind == "edgeface":
            variant = stem(entry)
            fetch(src["url"], src["sha256"], weights / f"{variant}.pt")
            model = ex.EdgeFace(variant)
            model.load_state_dict(torch.load(weights / f"{variant}.pt", map_location="cpu", weights_only=True),
                                  strict=True)
            ex.export(model, variant)
        elif kind == "adaface":
            from safetensors.torch import load_file

            layers = {"adaface_ir50_webface4m": 50, "adaface_ir101_webface4m": 100}[stem(entry)]
            path = fetch(src["url"], src["sha256"], weights / "model.safetensors")
            state = {k.removeprefix("model."): t for k, t in load_file(str(path)).items()}
            model = ex.AdaFace(layers)
            model.load_state_dict(state, strict=True)
            ex.export(model, stem(entry))
        elif kind == "minifasnet":
            file = src["url"].rsplit("/", 1)[-1]
            onnx_name, keep, se = ex.MINIFAS_MODELS[file]
            assert onnx_name == stem(entry), (onnx_name, entry["file"])
            path = fetch(src["url"], src["sha256"], weights / file)
            state = torch.load(path, map_location="cpu", weights_only=True)
            model = ex.MiniFASNet(ex.MINIFAS_KEEP[keep], se=se)
            model.load_state_dict({k.removeprefix("module."): v for k, v in state.items()}, strict=True)
            ex.export(model, onnx_name, shape=(1, 3, 80, 80), out_dim=3)
        else:
            sys.exit(f"type de construction inconnu : {kind}")
        extra[f"{PREFIX}.export.torch"] = torch.__version__
        extra[f"{PREFIX}.export.check"] = "sortie ONNX = PyTorch (cosinus > 0,9999)"

    if not target.is_file():
        sys.exit(f"{target} n'a pas été produit")
    extra[f"{PREFIX}.source.url"] = src["url"]
    extra[f"{PREFIX}.source.sha256"] = src["sha256"]
    return extra


def main() -> None:
    p = argparse.ArgumentParser()
    sub = p.add_subparsers(dest="cmd", required=True)
    m = sub.add_parser("matrix")
    m.add_argument("names", nargs="*")
    b = sub.add_parser("build")
    b.add_argument("name")
    b.add_argument("out", type=Path)
    b.add_argument("--version", required=True)
    b.add_argument("--cache", type=Path, default=ROOT / "out" / "cache")
    args = p.parse_args()
    catalog = load()

    if args.cmd == "matrix":
        names = [n for arg in args.names for n in arg.split()] or [e["package"] for e in catalog["models"]]
        rows = []
        for n in names:
            e = find(catalog, n)
            rows.append({"name": n, "file": e["file"], "torch": e["build"]["kind"] != "download"})
        print(json.dumps(rows))
        return

    entry = find(catalog, args.name)
    args.out.mkdir(parents=True, exist_ok=True)
    extra = build(entry, args.out, args.cache)
    manifest = {
        "org.opencontainers.image.title": entry["package"],
        "org.opencontainers.image.description": entry["description"],
        "org.opencontainers.image.version": args.version,
        "org.opencontainers.image.licenses": entry["license"],
        "org.opencontainers.image.source": catalog["source"],
        "org.opencontainers.image.revision": os.environ.get("GITHUB_SHA", "local"),
        f"{PREFIX}.role": entry["role"],
        f"{PREFIX}.file": entry["file"],
        f"{PREFIX}.sha256": sha256(args.out / entry["file"]),
        **extra,
    }
    (args.out / "annotations.json").write_text(json.dumps({"$manifest": manifest}, indent=2, ensure_ascii=False))
    ref = f"{catalog['registry']}/{catalog['namespace']}/{entry['package']}"
    result = json.dumps({"reference": ref, "file": entry["file"], "sha256": manifest[f"{PREFIX}.sha256"],
                         "artifact_type": ARTIFACT_TYPE, "layer_type": LAYER_TYPE})
    # The PyTorch export also writes to standard output: the result has its own file.
    (args.out / "build.json").write_text(result)
    print(result)


if __name__ == "__main__":
    main()
