# Models

| Package | File | Role | Licence |
|---|---|---|---|
| `yunet` | `face_detection_yunet_2026may.onnx` | face detection and 5 landmarks (YuNet) | MIT |
| `sface` | `face_recognition_sface_2021dec.onnx` | recognition, default (SFace) | Apache-2.0 |
| `edgeface-base` | `edgeface_base.onnx` | recognition (EdgeFace Base) | CC BY-NC-SA 4.0 |
| `edgeface-xs` | `edgeface_xs_gamma_06.onnx` | recognition (EdgeFace XS) | CC BY-NC-SA 4.0 |
| `adaface-ir101` | `adaface_ir101_webface4m.onnx` | recognition (AdaFace) | WebFace4M licence (research) |
| `minifasnet-v2` | `minifasnet_v2_2.7.onnx` | passive liveness (MiniFASNet, crop ×2.7) | weights' licence not explicit |
| `minifasnet-v1se` | `minifasnet_v1se_4.0.onnx` | passive liveness (MiniFASNet, crop ×4) | weights' licence not explicit |

The choice of recognizer and its thresholds is in [ADR 0001](adr/0001-face-recognition-model.md), passive liveness in [ADR 0002](adr/0002-liveness.md), sources and checksums in [models/SOURCES.md](../models/SOURCES.md).

## Published packages

The ONNX files are not in git. The CI ([.github/workflows/models.yml](../.github/workflows/models.yml), run by hand or when `tools/` changes) builds them and publishes them on `ghcr.io/plivox/face-unlock/<package>` (for example `ghcr.io/plivox/face-unlock/yunet`): one public package per model, one tag per version, plus `latest`. For the converted models (EdgeFace, AdaFace, MiniFASNet), it downloads the original weights pinned by their SHA-256 and redoes the ONNX export, checked against PyTorch. Each publication carries a GitHub build-provenance attestation. Why and how: [ADR 0003](adr/0003-model-distribution.md).

[models/catalog.json](../models/catalog.json) lists the models, their source and the published version, pinned by its manifest digest. The service embeds it and only ever downloads those pinned manifests.

## Getting the models

On a new machine, before the first start:

```bash
target/release/face-rs pull-models          # detector, FACE_UNLOCK_RECOGNIZER's model, MiniFASNet
target/release/face-rs pull-models --all    # every model of the catalog (about 560 MB)
target/release/face-rs pull-models edgeface-xs          # by package or file name
```

In a container, `FACE_UNLOCK_PULL_MODELS=1` (set by the image) does the same at startup, into the `/models` volume.

Once the service runs, the **Administration** tab downloads a missing model with one click; it is used at the next start. Without the interface:

```bash
curl -s -X POST http://127.0.0.1:8092/v1/admin/models/edgeface_base.onnx/download
```

Either way, the service checks the manifest digest, the artifact type and the file's digest and size before writing it (see [the API reference](api.md#post-v1adminmodelsfiledownload)). With `oras`, the same file can be fetched by hand:

```bash
oras pull ghcr.io/plivox/face-unlock/edgeface-base@sha256:… -o models/
```

## Publishing a new version

1. Run the « Modèles » workflow (optionally with a list of models).
2. Copy the version and digest shown in its summary into `pin` in `models/catalog.json`, and commit.

An ONNX export is not byte-for-byte reproducible across PyTorch versions: a rebuilt model has a new digest, and its `model_id` changes too. A gallery built with the old file is then refused at startup, and people must be enrolled again.

## Licences

Publishing these packages redistributes the weights: YuNet (MIT) and SFace (Apache-2.0) without restriction; EdgeFace under CC BY-NC-SA 4.0 (non-commercial use, attribution to Idiap, same licence for the conversion); AdaFace defers to the WebFace4M licence (research), and the MiniFASNet weights have no explicit licence. Each package states its licence in its annotations.
