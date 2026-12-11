# Models

> **OCI packages.** The files the service uses are published on `ghcr.io/plivox/face-unlock/<package>` (package names in [`catalog.json`](catalog.json)) by the CI (`.github/workflows/models.yml`, script `tools/build_model.py`), and are downloaded with `face-rs pull-models` or from the service's admin tab (see [docs/models.md](../docs/models.md)). For each one, [`catalog.json`](catalog.json) gives the pinned source (URL at a fixed revision and SHA-256 of the weights) and the published version (`pin`, manifest digest). The checksums below are those of the reference files; an export redone by the CI can differ byte for byte, see the note further down.

> The exported models below were produced with `export_onnx.py`, now in [tools/](../tools/README.md) (environment: `tools/requirements-export.txt`). The ONNX files and their checksums are authoritative.

Downloaded on 09.12.2026 from [opencv/opencv_zoo](https://github.com/opencv/opencv_zoo) (`main` branch).

| File | Role | Licence | SHA-256 |
|---|---|---|---|
| `face_detection_yunet_2026may.onnx` | YuNet, detection + 5 landmarks, any input size | MIT | `ebafce4e3c118d6554634be5c27ab333b4c047a9a8c3faf1d7cf93101c22f0f0` |
| `face_detection_yunet_2023mar.onnx` | YuNet, fixed 640×640 input; was the reference of the earlier Python prototype (OpenCV DNN), not used by the service | MIT | `8f2383e4dd3cfbb4553ea8718107fc0423210dc964f9f4280604804ed2552fa4` |
| `face_recognition_sface_2021dec.onnx` | SFace, 128-number template | Apache-2.0 | `0ba9fbfa01b5270c96627c4ef784da859931e02f04419c829e83484087c34e79` |
| `face_recognition_sface_2021dec_int8.onnx` | SFace quantised to int8; Python tools only | Apache-2.0 | `2b0e941e6f16cc048c20aee0c8e31f569118f65d702914540f7bfdc14048d78a` |

## Models under evaluation (non-commercial licences)

Exported to ONNX on 10.12.2026 with `tools/export_onnx.py`, from the published weights. The architectures are rewritten in that script: only the weights are loaded, without running any downloaded code. **For evaluation only**: using them in production needs legal review, and possibly a licence.

| File | Source of the weights | Licence | SHA-256 |
|---|---|---|---|
| `edgeface_xs_gamma_06.onnx` | [otroshi/edgeface](https://github.com/otroshi/edgeface) `checkpoints/` (= [Idiap/EdgeFace-XS-GAMMA](https://huggingface.co/Idiap/EdgeFace-XS-GAMMA)) | CC BY-NC-SA 4.0 (Idiap model card; the GitHub code is BSD-3) | `5a0780473cbc661fca4d3941beed27ed48291114b5dc666f1628d9e2df56b79b` |
| `edgeface_s_gamma_05.onnx` | same | same | `2936b388b9154e7277e84edafa53dfb816a29df9bc1d4302d7925593f9c1f40c` |
| `edgeface_base.onnx` | same ([Idiap/EdgeFace-Base](https://huggingface.co/Idiap/EdgeFace-Base)) | same | `2fe24dc0775e66a0b54d90a55c7f38419ef3aaf6ac0113b3be5d07f50812d957` |
| `adaface_ir50_webface4m.onnx` | [minchul/cvlface_adaface_ir50_webface4m](https://huggingface.co/minchul/cvlface_adaface_ir50_webface4m) `model.safetensors` | "follow the licence of the training set" (WebFace4M) | `b4890c3a93a593e9f1604fcad0b9537faf1b83cda4070dee94f7fed6dc40fcac` |
| `adaface_ir101_webface4m.onnx` | [minchul/cvlface_adaface_ir101_webface4m](https://huggingface.co/minchul/cvlface_adaface_ir101_webface4m) `model.safetensors` | same | `205ed77a7a8e0cb5e61f8f6058f18de746cf8f7914911c780489b1943c2181bc` |

`edgeface_s_gamma_05` and `adaface_ir50_webface4m` are only used by the Python tools (calibration); they are not published as packages.

Re-exported on 10.12.2026 directly to opset 18: the first export asked for opset 17 and PyTorch converted the graph. For EdgeFace Base, the output is identical before and after (checked on a constant input), and each export is compared with PyTorch; the measurements on LFW still hold.

Exported ONNX files can differ byte for byte depending on the PyTorch version; what matters is that `tools/export_onnx.py` checks that the outputs match PyTorch. A different file has a different `model_id`, so a gallery built with the reference file is refused with a rebuilt one, and people must be enrolled again.

## Passive liveness (MiniFASNet, evaluation only)

Exported on 10.12.2026 with `tools/export_onnx.py --minifasnet-weights`, from [minivision-ai/Silent-Face-Anti-Spoofing](https://github.com/minivision-ai/Silent-Face-Anti-Spoofing) (commit `b6d5f04`, 05.08.2020, `resources/anti_spoof_models/`). The architecture is rewritten in the script, and only the weights are loaded. The repository is under Apache-2.0, but **the weights' licence is not explicit**: legal review has to decide before any production use.

| File | Original weights (SHA-256) | SHA-256 of the ONNX file |
|---|---|---|
| `minifasnet_v2_2.7.onnx` (crop ×2.7) | `2.7_80x80_MiniFASNetV2.pth` (`a5eb02e1843f19b5386b953cc4c9f011c3f985d0ee2bb9819eea9a142099bec0`) | `b434277ce0cf5f08314a27b60a0111d5d8c3e9995eb0fc93aa15a170e9d216a1` |
| `minifasnet_v1se_4.0.onnx` (crop ×4) | `4_0_0_80x80_MiniFASNetV1SE.pth` (`84ee1d37d96894d5e82de5a57df044ef80a58be2b218b5ed7cdfd875ec2f5990`) | `fae96dce1dd97be32e2e665626dbf22e0950fed3e5c1cea037a969aa719936dc` |

Input: the face, cropped and enlarged, resized to 80×80, in BGR, values 0 to 255. Output: 3 logits, class 1 meaning "real face". The cropping and the fusion of the two models are in `src/liveness.rs`. On the repository's sample images, we get its results: photo of a photo F1 real at 0.23 (the repository gives fake at 0.73), F2 at 0.002, real person T1 at 1.00.

## Test images

The `spoof_f1`, `spoof_f2` and `real_t1` images in `tests/data` come from `images/sample/` of the same repository (Apache-2.0).

`lena.png` and `messi.png` (and their variants `lena_*`, and `frame_1280.png`, which puts `lena.png` on a grey background) are OpenCV's sample images (`samples/data`), used by its own tests; `golden.json` freezes the results of the Python prototype on these images.

## Fetching the opencv_zoo models directly

The service gets its models from the OCI packages. To fetch the opencv_zoo files directly, including the two only used by the Python tools:

```bash
cd models
for f in face_detection_yunet/face_detection_yunet_2026may.onnx \
         face_detection_yunet/face_detection_yunet_2023mar.onnx \
         face_recognition_sface/face_recognition_sface_2021dec.onnx \
         face_recognition_sface/face_recognition_sface_2021dec_int8.onnx; do
  curl -fL -o "$(basename $f)" "https://media.githubusercontent.com/media/opencv/opencv_zoo/main/models/$f"
done
shasum -a 256 -c <<'EOF'
ebafce4e3c118d6554634be5c27ab333b4c047a9a8c3faf1d7cf93101c22f0f0  face_detection_yunet_2026may.onnx
8f2383e4dd3cfbb4553ea8718107fc0423210dc964f9f4280604804ed2552fa4  face_detection_yunet_2023mar.onnx
0ba9fbfa01b5270c96627c4ef784da859931e02f04419c829e83484087c34e79  face_recognition_sface_2021dec.onnx
2b0e941e6f16cc048c20aee0c8e31f569118f65d702914540f7bfdc14048d78a  face_recognition_sface_2021dec_int8.onnx
EOF
```
