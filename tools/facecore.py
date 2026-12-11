"""Detection (YuNet) and template (SFace) with onnxruntime, storing nothing.

YuNet decoding and alignment follow OpenCV's reference implementation
(FaceDetectorYN, FaceRecognizerSF.alignCrop); tests/test_reference.py
checks that both give the same result.
"""

from __future__ import annotations

import hashlib
import time
from dataclasses import dataclass, field
from pathlib import Path

import cv2
import numpy as np
import onnxruntime as ort

MODELS_DIR = Path(__file__).resolve().parents[1] / "models"
DETECTOR_FILE = "face_detection_yunet_2026may.onnx"

# Template models. All take the aligned 112x112 RGB face; they
# differ in pixel normalisation: (x - mean) / std.
#   SFace (opencv_zoo)                      : raw pixels 0-255, Apache-2.0
#   EdgeFace (Idiap) and AdaFace (CVLFace)  : (x - 127.5) / 127.5, exported by
#     tools/export_onnx.py; non-commercial licences, for evaluation only.
#   threshold: starting threshold measured on LFW (sites of 30, 3 enrolment photos,
#     at most 0.01% of strangers accepted); to be replaced by the volunteer calibration.
@dataclass(frozen=True)
class RecognizerSpec:
    file: str
    mean: float = 0.0
    std: float = 1.0
    license: str = ""
    threshold: float | None = None


_HALF = dict(mean=127.5, std=127.5)
RECOGNIZER_SPECS = {
    "sface_2021dec": RecognizerSpec("face_recognition_sface_2021dec.onnx", license="Apache-2.0", threshold=0.52),
    "sface_2021dec_int8": RecognizerSpec("face_recognition_sface_2021dec_int8.onnx", license="Apache-2.0"),
    "edgeface_xs_gamma_06": RecognizerSpec("edgeface_xs_gamma_06.onnx", **_HALF, license="CC BY-NC-SA 4.0",
                                           threshold=0.50),
    "edgeface_s_gamma_05": RecognizerSpec("edgeface_s_gamma_05.onnx", **_HALF, license="CC BY-NC-SA 4.0",
                                          threshold=0.53),
    "edgeface_base": RecognizerSpec("edgeface_base.onnx", **_HALF, license="CC BY-NC-SA 4.0", threshold=0.39),
    "adaface_ir50_webface4m": RecognizerSpec("adaface_ir50_webface4m.onnx", **_HALF,
                                             license="poids : licence de WebFace4M (recherche)", threshold=0.39),
    "adaface_ir101_webface4m": RecognizerSpec("adaface_ir101_webface4m.onnx", **_HALF,
                                              license="poids : licence de WebFace4M (recherche)", threshold=0.38),
}
RECOGNIZERS = {name: spec.file for name, spec in RECOGNIZER_SPECS.items()}

# Reference layout of the 5 points for an aligned 112x112 face (same as OpenCV/ArcFace).
ALIGN_TEMPLATE = np.array(
    [
        [38.2946, 51.6963],  # left eye in the image
        [73.5318, 51.5014],  # right eye in the image
        [56.0252, 71.7366],  # nose
        [41.5493, 92.3655],  # left corner of the mouth
        [70.7299, 92.2041],  # right corner of the mouth
    ],
    dtype=np.float32,
)

# Quality thresholds: starting values, to be tuned with calibration.
MIN_FACE_PX = 80          # minimum side of the box, in pixels of the original image
MIN_DET_SCORE = 0.80      # the detector keeps its candidates from 0.6 upwards
MIN_SHARPNESS = 60.0      # variance of the Laplacian on the aligned face
BRIGHTNESS_RANGE = (60.0, 200.0)
MAX_YAW = 0.35            # nose offset / distance between the eyes
MAX_ROLL_DEG = 20.0


def sha256_prefix(path: Path, n: int = 12) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()[:n]


def _session(path: Path, threads: int) -> ort.InferenceSession:
    opts = ort.SessionOptions()
    opts.intra_op_num_threads = threads
    opts.inter_op_num_threads = 1
    opts.log_severity_level = 3  # the SFace model exposes its weights as inputs: pointless warnings
    return ort.InferenceSession(str(path), opts, providers=["CPUExecutionProvider"])


@dataclass
class Face:
    box: np.ndarray        # x, y, w, h
    landmarks: np.ndarray  # 5x2
    score: float


class YuNet:
    STRIDES = (8, 16, 32)

    def __init__(self, path: Path, threads: int = 1, score_threshold: float = 0.6,
                 nms_threshold: float = 0.3, top_k: int = 5000):
        self.session = _session(path, threads)
        self.input_name = self.session.get_inputs()[0].name
        self.output_names = [o.name for o in self.session.get_outputs()]
        self.score_threshold = score_threshold
        self.nms_threshold = nms_threshold
        self.top_k = top_k

    def detect(self, bgr: np.ndarray) -> list[Face]:
        h, w = bgr.shape[:2]
        pad_h = (h - 1) // 32 * 32 + 32
        pad_w = (w - 1) // 32 * 32 + 32
        padded = cv2.copyMakeBorder(bgr, 0, pad_h - h, 0, pad_w - w, cv2.BORDER_CONSTANT, value=0)
        # BGR input, values 0-255 without normalisation, like blobFromImage(img) in OpenCV.
        blob = padded.astype(np.float32).transpose(2, 0, 1)[None]
        out = dict(zip(self.output_names, self.session.run(self.output_names, {self.input_name: blob})))

        boxes, scores, kps_all = [], [], []
        for s in self.STRIDES:
            rows, cols = pad_h // s, pad_w // s
            cls = out[f"cls_{s}"][0, :, 0]
            obj = out[f"obj_{s}"][0, :, 0]
            bbox = out[f"bbox_{s}"][0]
            kps = out[f"kps_{s}"][0]
            score = np.sqrt(np.clip(cls, 0, 1) * np.clip(obj, 0, 1))
            keep = np.nonzero(score >= self.score_threshold)[0]
            if keep.size == 0:
                continue
            r, c = np.divmod(keep, cols)
            b = bbox[keep]
            cx = (c + b[:, 0]) * s
            cy = (r + b[:, 1]) * s
            bw = np.exp(b[:, 2]) * s
            bh = np.exp(b[:, 3]) * s
            boxes.append(np.stack([cx - bw / 2, cy - bh / 2, bw, bh], axis=1))
            k = kps[keep].reshape(-1, 5, 2)
            k = np.stack([(k[:, :, 0] + c[:, None]) * s, (k[:, :, 1] + r[:, None]) * s], axis=2)
            kps_all.append(k)
            scores.append(score[keep])
        if not boxes:
            return []
        boxes_a = np.concatenate(boxes)
        scores_a = np.concatenate(scores)
        kps_a = np.concatenate(kps_all)
        idx = cv2.dnn.NMSBoxes(boxes_a.tolist(), scores_a.tolist(), self.score_threshold,
                               self.nms_threshold, top_k=self.top_k)
        idx = np.array(idx).reshape(-1)
        return [Face(boxes_a[i], kps_a[i], float(scores_a[i])) for i in idx]


def similarity_transform(src: np.ndarray, dst: np.ndarray) -> np.ndarray:
    """Similarity transform (Umeyama) mapping src onto dst, as a 2x3 matrix."""
    src_mean, dst_mean = src.mean(0), dst.mean(0)
    src_c, dst_c = src - src_mean, dst - dst_mean
    cov = dst_c.T @ src_c / len(src)
    u, d, vt = np.linalg.svd(cov)
    sign = np.eye(2)
    if np.linalg.det(cov) < 0:
        sign[1, 1] = -1
    rot = u @ sign @ vt
    scale = (d * np.diag(sign)).sum() / src_c.var(0).sum()
    m = np.zeros((2, 3), dtype=np.float32)
    m[:, :2] = scale * rot
    m[:, 2] = dst_mean - scale * rot @ src_mean
    return m


def align_crop(bgr: np.ndarray, landmarks: np.ndarray) -> np.ndarray:
    m = similarity_transform(landmarks.astype(np.float64), ALIGN_TEMPLATE.astype(np.float64))
    return cv2.warpAffine(bgr, m, (112, 112))


class Recognizer:
    def __init__(self, path: Path, threads: int = 1, mean: float = 0.0, std: float = 1.0):
        self.session = _session(path, threads)
        self.input_name = "data"
        self.output_name = self.session.get_outputs()[0].name
        self.mean, self.std = mean, std

    @classmethod
    def from_name(cls, name: str, threads: int = 1) -> "Recognizer":
        spec = RECOGNIZER_SPECS[name]
        return cls(MODELS_DIR / spec.file, threads, spec.mean, spec.std)

    def embed(self, aligned_bgr: np.ndarray) -> np.ndarray:
        # RGB input; for SFace, values 0-255 like blobFromImage(img, 1, (112,112), 0, swapRB=True).
        rgb = aligned_bgr[:, :, ::-1].astype(np.float32)
        if self.mean or self.std != 1.0:
            rgb = (rgb - self.mean) / self.std
        blob = np.ascontiguousarray(rgb.transpose(2, 0, 1)[None])
        feat = self.session.run([self.output_name], {self.input_name: blob})[0][0]
        return feat / np.linalg.norm(feat)


SFace = Recognizer  # old name, kept for the scripts


def quality(face: Face, aligned_bgr: np.ndarray) -> dict:
    x, y, w, h = face.box
    lm = face.landmarks
    eye_l, eye_r, nose = lm[0], lm[1], lm[2]
    eye_dist = float(np.linalg.norm(eye_r - eye_l))
    eye_mid = (eye_l + eye_r) / 2
    yaw = float((nose[0] - eye_mid[0]) / eye_dist) if eye_dist > 0 else 1.0
    roll = float(np.degrees(np.arctan2(eye_r[1] - eye_l[1], eye_r[0] - eye_l[0])))
    gray = cv2.cvtColor(aligned_bgr, cv2.COLOR_BGR2GRAY)
    sharpness = float(cv2.Laplacian(gray, cv2.CV_64F).var())
    brightness = float(gray.mean())
    face_px = float(min(w, h))

    issues = []
    if face_px < MIN_FACE_PX:
        issues.append("too_small")
    if face.score < MIN_DET_SCORE:
        issues.append("low_confidence")
    if sharpness < MIN_SHARPNESS:
        issues.append("blurry")
    if brightness < BRIGHTNESS_RANGE[0]:
        issues.append("too_dark")
    if brightness > BRIGHTNESS_RANGE[1]:
        issues.append("too_bright")
    if abs(yaw) > MAX_YAW:
        issues.append("not_frontal")
    if abs(roll) > MAX_ROLL_DEG:
        issues.append("tilted")
    return {
        "ok": not issues,
        "issues": issues,
        "face_px": round(face_px, 1),
        "det_score": round(face.score, 4),
        "sharpness": round(sharpness, 1),
        "brightness": round(brightness, 1),
        "yaw": round(yaw, 3),
        "roll_deg": round(roll, 1),
    }


@dataclass
class Analysis:
    faces_count: int
    face: Face | None = None
    quality: dict | None = None
    embedding: np.ndarray | None = None
    timings_ms: dict = field(default_factory=dict)


class Analyzer:
    """Loads the models only once; analyze() is stateless."""

    def __init__(self, recognizer: str = "sface_2021dec", threads: int = 1,
                 detect_max_side: int = 640):
        self.detector_path = MODELS_DIR / DETECTOR_FILE
        self.recognizer_name = recognizer
        self.recognizer_path = MODELS_DIR / RECOGNIZERS[recognizer]
        self.detector = YuNet(self.detector_path, threads=threads)
        self.recognizer = Recognizer.from_name(recognizer, threads=threads)
        self.detect_max_side = detect_max_side
        self.model_info = {
            "detector": {"name": "yunet_2026may", "sha256": sha256_prefix(self.detector_path)},
            "recognizer": {"name": recognizer, "sha256": sha256_prefix(self.recognizer_path)},
        }
        # Identifier to store with each template: changing model requires re-enrolling.
        self.model_id = f"{recognizer}:{self.model_info['recognizer']['sha256']}"

    def analyze(self, bgr: np.ndarray, pick: str = "largest") -> Analysis:
        """pick: "largest" (the tablet: the closest person) or
        "center" (public datasets such as LFW, where the named person is in the centre)."""
        t0 = time.perf_counter()
        h, w = bgr.shape[:2]
        scale = min(1.0, self.detect_max_side / max(h, w))
        small = cv2.resize(bgr, (round(w * scale), round(h * scale)), interpolation=cv2.INTER_AREA) if scale < 1 else bgr
        faces = self.detector.detect(small)
        t1 = time.perf_counter()
        timings = {"detect": (t1 - t0) * 1000}
        if not faces:
            return Analysis(0, timings_ms=timings)

        if pick == "center":
            cx, cy = small.shape[1] / 2, small.shape[0] / 2
            best = min(faces, key=lambda f: (f.box[0] + f.box[2] / 2 - cx) ** 2 + (f.box[1] + f.box[3] / 2 - cy) ** 2)
        else:
            # The largest face belongs to the person in front of the tablet.
            best = max(faces, key=lambda f: f.box[2] * f.box[3])
        face = Face(best.box / scale, best.landmarks / scale, best.score)
        aligned = align_crop(bgr, face.landmarks)
        t2 = time.perf_counter()
        emb = self.recognizer.embed(aligned)
        t3 = time.perf_counter()
        timings.update({"align": (t2 - t1) * 1000, "embed": (t3 - t2) * 1000, "total": (t3 - t0) * 1000})
        return Analysis(len(faces), face, quality(face, aligned), emb, timings)


def cosine(a: np.ndarray, b: np.ndarray) -> float:
    return float(np.dot(a, b) / (np.linalg.norm(a) * np.linalg.norm(b)))
