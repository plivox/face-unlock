# ADR 0003: Distributing the models as OCI artifacts

- **Status:** Proposed
- **Date:** 11.12.2026
- **Related:** [ADR 0001: Face recognition model](0001-face-recognition-model.md), [ADR 0002: Liveness](0002-liveness.md)

## Context

The service needs seven ONNX files (561 MB in total): the YuNet detector, four recognizers and two MiniFASNet liveness models. They are too large for git, and only YuNet and SFace exist as ONNX upstream (OpenCV Zoo). EdgeFace, AdaFace and MiniFASNet are published as PyTorch weights; we convert them with `tools/export_onnx.py`. Until now a new machine needed the Python export environment, or a copy of someone's `models/` folder, and nothing tied a file to the recipe that produced it.

## Decision

1. **One OCI artifact per model**, on `ghcr.io/plivox/face-unlock/<package>` with a short package name (`yunet`, `sface`, `edgeface-base`…), the file keeping its full name inside: one package per model, one tag per version (`YYYY.MM.DD-<run>`), plus `latest`. Artifact type `application/vnd.faceunlock.model.v1`, a single layer `application/vnd.faceunlock.model.onnx` named after the file, and annotations for the licence (SPDX), the weights' source URL and SHA-256, the file's SHA-256 and the PyTorch version used for the export. OCI artifacts rather than container images: there is nothing to run, and any OCI registry or `oras` can serve and fetch them.
2. **Built by CI** (`.github/workflows/models.yml`, `tools/build_model.py`). It downloads the upstream weights from URLs pinned to a fixed revision, checks their SHA-256, exports to ONNX (the script asserts the ONNX output matches PyTorch), pushes with `oras`, and adds a GitHub build-provenance attestation. The architectures are rewritten in our script; only the weights are loaded from upstream, never their code.
3. **Pinned by digest.** `models/catalog.json` lists each model's source and the published version, pinned by its manifest digest. The service embeds the catalog at compile time. Tags are never trusted: moving to a new version is a reviewed change to the catalog.
4. **Downloaded by the service, on an admin's request.** `POST /v1/admin/models/{file}/download` (admin token) fetches a pinned manifest, checks its digest, artifact type, single layer and file name, streams the layer to `.<file>.part`, checks its digest and size, then renames it. Only files from the catalog can be fetched; no URL or tag comes from the request. Credentials (`FACE_UNLOCK_REGISTRY_TOKEN`, for private packages) are only sent to the registry's own token endpoint. A downloaded model is used at the next start; switching recognizer still means re-enrolling everyone.
5. **Public packages.** The repository and its packages are public. This redistributes the weights: MIT (YuNet) and Apache-2.0 (SFace) allow it; EdgeFace is CC BY-NC-SA 4.0, so the converted files carry the same licence, the Idiap attribution and the non-commercial restriction; AdaFace defers to the WebFace4M licence (research use) and the MiniFASNet weights have no explicit licence. Each package states its licence in its annotations.

## Consequences

- A new machine needs the binary and network access to ghcr.io, not the Python export environment.
- Every file can be traced to the workflow run and the upstream weights that produced it, and the service refuses anything else.
- An ONNX export is not byte-for-byte reproducible across PyTorch versions; rebuilding produces a new digest, which must be pinned again. The equality check against PyTorch is what guarantees the behaviour.
- **Open:** production use of EdgeFace, AdaFace or MiniFASNet still needs legal review (ADR 0001 and 0002). If that review rules out public redistribution, the packages can be made private without changing the service: set `FACE_UNLOCK_REGISTRY_TOKEN` to a token with `read:packages`.
