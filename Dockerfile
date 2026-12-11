# syntax=docker/dockerfile:1
#
# Distroless image of the face-rs service and its demo app.
#
#   docker build -t face-unlock .
#   docker run -p 8092:8092 -e FACE_DEMO=1 -v face-models:/models -v face-data:/data face-unlock
#
# The ONNX models are not in the image: on first start the service downloads the
# ones it needs (FACE_PULL_MODELS=1) into the /models volume, checked against the
# digests pinned in models/catalog.json. The gallery lives in the /data volume.

# --- Demo web app ----------------------------------------------------------------
FROM oven/bun:1.3.13 AS web
WORKDIR /src/web
COPY web/package.json web/bun.lock ./
RUN bun install --frozen-lockfile
COPY web/ ./
RUN bun run build

# --- Rust service ----------------------------------------------------------------
FROM rust:1-bookworm AS service
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src src
COPY examples examples
COPY models/catalog.json models/catalog.json
# No debug info and a stripped binary: smaller image.
ENV CARGO_PROFILE_RELEASE_DEBUG=0 CARGO_PROFILE_RELEASE_STRIP=true
RUN cargo build --release --locked --bin face-rs
# Empty volume folders, owned by the distroless "nonroot" user (65532).
RUN mkdir -p /out/models /out/data

# --- Runtime: glibc, libgcc and CA certificates, no shell -------------------------
FROM gcr.io/distroless/cc-debian12:nonroot
LABEL org.opencontainers.image.source="https://github.com/plivox/face-unlock" \
      org.opencontainers.image.licenses="MIT" \
      org.opencontainers.image.description="Live face authentication in Rust, with liveness detection and a web demo"
COPY --from=service /src/target/release/face-rs /app/face-rs
COPY LICENSE /app/LICENSE
COPY --from=web /src/web/dist /app/web
COPY --from=service --chown=65532:65532 /out/models /models
COPY --from=service --chown=65532:65532 /out/data /data
ENV FACE_ADDR=0.0.0.0:8092 \
    FACE_MODELS_DIR=/models \
    FACE_DB=/data/gallery.redb \
    FACE_WEB_DIR=/app/web \
    FACE_PULL_MODELS=1
VOLUME ["/models", "/data"]
EXPOSE 8092
USER nonroot
ENTRYPOINT ["/app/face-rs"]
