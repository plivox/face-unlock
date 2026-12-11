# Tools

Python scripts kept from the earlier prototype (removed on 11.12.2026), to **rebuild a model** or **recalibrate the thresholds**. The service does not use them; everything runs from the repository root.

| File | Role |
|---|---|
| `build_model.py` | Builds a model of `models/catalog.json` (pinned download, then copy or ONNX export) and prepares its OCI annotations. The CI that publishes the packages runs it; `python3 tools/build_model.py build PACKAGE FOLDER --version X` (for example `build yunet out`) does the same locally. |
| `export_onnx.py` | Exports EdgeFace, AdaFace and MiniFASNet (PyTorch weights) to ONNX in `models/`, and checks that the ONNX file gives the same output as PyTorch. Where the weights come from: [models/SOURCES.md](../models/SOURCES.md). |
| `calibrate.py` | False accepts and false rejects by threshold, on a folder of photos (one subfolder per person): 1:1, 1:N per site, unknown people. Protocol and results: [ADR 0001](../docs/adr/0001-face-recognition-model.md). |
| `compare_results.py` | Compares several calibrated models at the same rate of accepted unknowns. |
| `facecore.py` | The analysis engine of the earlier prototype (YuNet detection, alignment, quality, template), needed by `calibrate.py`. Same results as the Rust service (reference test). |

## Calibrating

```bash
python3 -m venv .venv-tools
.venv-tools/bin/pip install -r tools/requirements.txt
.venv-tools/bin/python tools/calibrate.py /path/to/photos --enroll 1 3 --out resultats/sface
.venv-tools/bin/python tools/calibrate.py /path/to/photos --recognizer edgeface_base --enroll 1 3 --out resultats/edgeface_base
.venv-tools/bin/python tools/compare_results.py resultats/
```

Use pseudonyms as folder names (`p01`, `p02`…). The script keeps no photo and no template: it only writes scores and a summary.

## Exporting a model

A separate, heavier environment (PyTorch, timm):

```bash
python3 -m venv .venv-export
.venv-export/bin/pip install -r tools/requirements-export.txt
.venv-export/bin/python tools/export_onnx.py --edgeface-weights FOLDER --adaface-weights FOLDER
.venv-export/bin/python tools/export_onnx.py --minifasnet-weights FOLDER
```

After an export, run the service's reference test (`cargo test --release --test reference`). To publish the new files, run the CI workflow and pin the new versions in `models/catalog.json` (see [docs/models.md](../docs/models.md)).
