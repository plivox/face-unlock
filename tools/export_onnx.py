"""Exports EdgeFace and AdaFace (PyTorch weights) to ONNX for the service.

Run from the repository root, with the environment from tools/requirements-export.txt
(PyTorch, timm), not the calibration one:

    .venv-export/bin/python tools/export_onnx.py \
        --edgeface-weights DIR       # edgeface_*.pt (github.com/otroshi/edgeface, checkpoints/)
        --adaface-weights DIR        # adaface_ir50_webface4m.safetensors, adaface_ir101_webface4m.safetensors
                                     # (model.safetensors de huggingface.co/minchul/cvlface_adaface_*_webface4m)

The architectures are rewritten here from the published code: only the weights
are loaded from the downloaded files (safetensors, or torch.load with
weights_only=True), without running their code. Strict loading checks that
every weight finds its layer.

Each exported model takes an aligned 112x112 RGB image, normalised as
(x/255 - 0.5)/0.5, of shape (1, 3, 112, 112), and returns a template of 512
numbers (not normalised). The script checks that ONNX gives the same output
as PyTorch.
"""

from __future__ import annotations

import argparse
from pathlib import Path

import numpy as np
import onnxruntime as ort
import timm
import torch
from torch import nn

OUT = Path(__file__).resolve().parents[1] / "models"


# --- AdaFace: iResNet (from CVLFace, models/iresnet/model.py) -----------------

class BasicBlockIR(nn.Module):
    def __init__(self, in_channel: int, depth: int, stride: int):
        super().__init__()
        if in_channel == depth:
            self.shortcut_layer = nn.MaxPool2d(1, stride)
        else:
            self.shortcut_layer = nn.Sequential(nn.Conv2d(in_channel, depth, 1, stride, bias=False),
                                                nn.BatchNorm2d(depth))
        self.res_layer = nn.Sequential(
            nn.BatchNorm2d(in_channel),
            nn.Conv2d(in_channel, depth, 3, 1, 1, bias=False),
            nn.BatchNorm2d(depth),
            nn.PReLU(depth),
            nn.Conv2d(depth, depth, 3, stride, 1, bias=False),
            nn.BatchNorm2d(depth))

    def forward(self, x):
        return self.res_layer(x) + self.shortcut_layer(x)


IR_UNITS = {50: (3, 4, 14, 3), 100: (3, 13, 30, 3)}


class IResNet(nn.Module):
    def __init__(self, num_layers: int, output_dim: int = 512):
        super().__init__()
        self.input_layer = nn.Sequential(nn.Conv2d(3, 64, 3, 1, 1, bias=False), nn.BatchNorm2d(64), nn.PReLU(64))
        blocks = []
        in_c = 64
        for depth, units in zip((64, 128, 256, 512), IR_UNITS[num_layers]):
            blocks.append(BasicBlockIR(in_c, depth, 2))
            blocks += [BasicBlockIR(depth, depth, 1) for _ in range(units - 1)]
            in_c = depth
        self.body = nn.Sequential(*blocks)
        self.output_layer = nn.Sequential(nn.BatchNorm2d(512), nn.Dropout(0.4), nn.Flatten(),
                                          nn.Linear(512 * 7 * 7, output_dim),
                                          nn.BatchNorm1d(output_dim, affine=False))

    def forward(self, x):
        return self.output_layer(self.body(self.input_layer(x)))


class AdaFace(nn.Module):
    def __init__(self, num_layers: int):
        super().__init__()
        self.net = IResNet(num_layers)  # same key names as CVLFace ("net.")

    def forward(self, x):
        return self.net(x)


# --- EdgeFace: timm EdgeNeXt + low-rank linear layers ------------------------
# (from github.com/otroshi/edgeface, backbones/timmfr.py)

class LoRaLin(nn.Module):
    def __init__(self, in_features: int, out_features: int, rank: int, bias: bool = True):
        super().__init__()
        self.linear1 = nn.Linear(in_features, rank, bias=False)
        self.linear2 = nn.Linear(rank, out_features, bias=bias)

    def forward(self, x):
        return self.linear2(self.linear1(x))


def lowrank(module: nn.Module, ratio: float) -> None:
    for name, child in module.named_children():
        if isinstance(child, nn.Linear) and "head" not in name:
            rank = max(2, int(min(child.in_features, child.out_features) * ratio))
            setattr(module, name, LoRaLin(child.in_features, child.out_features, rank, child.bias is not None))
        else:
            lowrank(child, ratio)


class EdgeFace(nn.Module):
    VARIANTS = {
        "edgeface_base": ("edgenext_base", None),
        "edgeface_s_gamma_05": ("edgenext_small", 0.5),
        "edgeface_xs_gamma_06": ("edgenext_x_small", 0.6),
        "edgeface_xxs": ("edgenext_xx_small", None),
    }

    def __init__(self, variant: str):
        super().__init__()
        timm_name, ratio = self.VARIANTS[variant]
        self.model = timm.create_model(timm_name, pretrained=False)
        self.model.reset_classifier(512)
        if ratio:
            lowrank(self, ratio)

    def forward(self, x):
        return self.model(x)


# --- MiniFASNet: passive liveness (from minivision-ai/Silent-Face-Anti-Spoofing,
# src/model_lib/MiniFASNet.py, Apache-2.0) -----------------------------------

class ConvBlock(nn.Module):
    def __init__(self, in_c, out_c, kernel=1, stride=1, padding=0, groups=1, act=True):
        super().__init__()
        self.conv = nn.Conv2d(in_c, out_c, kernel, stride, padding, groups=groups, bias=False)
        self.bn = nn.BatchNorm2d(out_c)
        if act:
            self.prelu = nn.PReLU(out_c)
        self.act = act

    def forward(self, x):
        x = self.bn(self.conv(x))
        return self.prelu(x) if self.act else x


class SEModule(nn.Module):
    def __init__(self, channels, reduction):
        super().__init__()
        self.avg_pool = nn.AdaptiveAvgPool2d(1)
        self.fc1 = nn.Conv2d(channels, channels // reduction, 1, bias=False)
        self.bn1 = nn.BatchNorm2d(channels // reduction)
        self.relu = nn.ReLU()
        self.fc2 = nn.Conv2d(channels // reduction, channels, 1, bias=False)
        self.bn2 = nn.BatchNorm2d(channels)
        self.sigmoid = nn.Sigmoid()

    def forward(self, x):
        w = self.sigmoid(self.bn2(self.fc2(self.relu(self.bn1(self.fc1(self.avg_pool(x)))))))
        return x * w


class DepthWise(nn.Module):
    def __init__(self, c1, c2, c3, residual=False, stride=2, se=False, se_reduct=4):
        super().__init__()
        self.conv = ConvBlock(c1[0], c1[1])
        self.conv_dw = ConvBlock(c2[0], c2[1], kernel=3, stride=stride, padding=1, groups=c2[0])
        self.project = ConvBlock(c3[0], c3[1], act=False)
        self.residual = residual
        if se:
            self.se_module = SEModule(c3[1], se_reduct)
        self.se = se

    def forward(self, x):
        y = self.project(self.conv_dw(self.conv(x)))
        if not self.residual:
            return y
        if self.se:
            y = self.se_module(y)
        return x + y


class ResidualStack(nn.Module):
    def __init__(self, c1, c2, c3, se_last=False):
        super().__init__()
        n = len(c1)
        self.model = nn.Sequential(*[
            DepthWise(c1[i], c2[i], c3[i], residual=True, stride=1, se=se_last and i == n - 1) for i in range(n)
        ])

    def forward(self, x):
        return self.model(x)


MINIFAS_KEEP = {
    "1.8M": [32, 32, 103, 103, 64, 13, 13, 64, 26, 26, 64, 13, 13, 64, 52, 52, 64, 231, 231, 128,
             154, 154, 128, 52, 52, 128, 26, 26, 128, 52, 52, 128, 26, 26, 128, 26, 26, 128, 308, 308,
             128, 26, 26, 128, 26, 26, 128, 512, 512],
    "1.8M_": [32, 32, 103, 103, 64, 13, 13, 64, 13, 13, 64, 13, 13, 64, 13, 13, 64, 231, 231, 128,
              231, 231, 128, 52, 52, 128, 26, 26, 128, 77, 77, 128, 26, 26, 128, 26, 26, 128, 308, 308,
              128, 26, 26, 128, 26, 26, 128, 512, 512],
}


class MiniFASNet(nn.Module):
    """Input: cropped 80x80 face, BGR, values 0-255. Output: 3 logits (1 = real face)."""

    def __init__(self, keep, se=False, embedding_size=128, conv6_kernel=5, num_classes=3):
        super().__init__()
        k = keep
        self.conv1 = ConvBlock(3, k[0], kernel=3, stride=2, padding=1)
        self.conv2_dw = ConvBlock(k[0], k[1], kernel=3, stride=1, padding=1, groups=k[1])
        self.conv_23 = DepthWise((k[1], k[2]), (k[2], k[3]), (k[3], k[4]))

        def stack(starts):
            c1 = [(k[s], k[s + 1]) for s in starts]
            c2 = [(k[s + 1], k[s + 2]) for s in starts]
            c3 = [(k[s + 2], k[s + 3]) for s in starts]
            return ResidualStack(c1, c2, c3, se_last=se)

        self.conv_3 = stack([4, 7, 10, 13])
        self.conv_34 = DepthWise((k[16], k[17]), (k[17], k[18]), (k[18], k[19]))
        self.conv_4 = stack([19, 22, 25, 28, 31, 34])
        self.conv_45 = DepthWise((k[37], k[38]), (k[38], k[39]), (k[39], k[40]))
        self.conv_5 = stack([40, 43])
        self.conv_6_sep = ConvBlock(k[46], k[47])
        self.conv_6_dw = ConvBlock(k[47], k[48], kernel=conv6_kernel, groups=k[48], act=False)
        self.linear = nn.Linear(512, embedding_size, bias=False)
        self.bn = nn.BatchNorm1d(embedding_size)
        self.prob = nn.Linear(embedding_size, num_classes, bias=False)

    def forward(self, x):
        for m in (self.conv1, self.conv2_dw, self.conv_23, self.conv_3, self.conv_34, self.conv_4,
                  self.conv_45, self.conv_5, self.conv_6_sep, self.conv_6_dw):
            x = m(x)
        return self.prob(self.bn(self.linear(x.flatten(1))))


MINIFAS_MODELS = {
    # weights file → (ONNX name, architecture, SE)
    "2.7_80x80_MiniFASNetV2.pth": ("minifasnet_v2_2.7", "1.8M_", False),
    "4_0_0_80x80_MiniFASNetV1SE.pth": ("minifasnet_v1se_4.0", "1.8M", True),
}


def export_minifasnet(weights_dir: Path) -> None:
    for file, (name, keep, se) in MINIFAS_MODELS.items():
        model = MiniFASNet(MINIFAS_KEEP[keep], se=se)
        state = torch.load(weights_dir / file, map_location="cpu", weights_only=True)
        state = {k.removeprefix("module."): v for k, v in state.items()}
        model.load_state_dict(state, strict=True)
        export(model, name, shape=(1, 3, 80, 80), out_dim=3)


# --- Export ------------------------------------------------------------------

def export(model: nn.Module, name: str, shape=(1, 3, 112, 112), out_dim=512) -> Path:
    model.eval()
    path = OUT / f"{name}.onnx"
    output = "embedding" if out_dim == 512 else "logits"
    x = torch.randn(*shape) * (60 if out_dim != 512 else 1) + (128 if out_dim != 512 else 0)
    torch.onnx.export(model, (x,), str(path), input_names=["data"], output_names=[output],
                      opset_version=18, dynamo=True, external_data=False)
    ref = model(x).numpy()
    sess = ort.InferenceSession(str(path), providers=["CPUExecutionProvider"])
    got = sess.run(None, {"data": x.numpy()})[0]
    cos = float((ref * got).sum() / (np.linalg.norm(ref) * np.linalg.norm(got)))
    n_params = sum(p.numel() for p in model.parameters()) / 1e6
    print(f"{name}: {n_params:.2f} M paramètres, {path.stat().st_size / 1e6:.1f} Mo, "
          f"cosinus PyTorch/ONNX {cos:.6f}, écart max {np.abs(ref - got).max():.2e}", flush=True)
    assert got.shape == (1, out_dim) and cos > 0.9999, cos
    return path


def main() -> None:
    p = argparse.ArgumentParser()
    p.add_argument("--edgeface-weights", type=Path)
    p.add_argument("--edgeface", nargs="*", default=["edgeface_base", "edgeface_s_gamma_05", "edgeface_xs_gamma_06"])
    p.add_argument("--adaface-weights", type=Path)
    p.add_argument("--adaface", nargs="*", default=["ir50", "ir101"])
    p.add_argument("--minifasnet-weights", type=Path,
                   help="resources/anti_spoof_models/ de minivision-ai/Silent-Face-Anti-Spoofing")
    args = p.parse_args()
    torch.set_grad_enabled(False)

    if args.minifasnet_weights:
        export_minifasnet(args.minifasnet_weights)

    if args.edgeface_weights:
        for v in args.edgeface:
            model = EdgeFace(v)
            state = torch.load(args.edgeface_weights / f"{v}.pt", map_location="cpu", weights_only=True)
            model.load_state_dict(state, strict=True)
            export(model, v)

    if args.adaface_weights:
        from safetensors.torch import load_file
        for v in args.adaface:
            model = AdaFace({"ir50": 50, "ir101": 100}[v])
            state = load_file(str(args.adaface_weights / f"adaface_{v}_webface4m.safetensors"))
            state = {k.removeprefix("model."): t for k, t in state.items()}
            model.load_state_dict(state, strict=True)
            export(model, f"adaface_{v}_webface4m")


if __name__ == "__main__":
    main()
