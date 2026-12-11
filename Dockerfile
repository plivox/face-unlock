FROM oven/bun:1.3.13 AS web

WORKDIR /src/web

COPY web/package.json web/bun.lock ./

RUN bun install --frozen-lockfile

COPY web/ ./

RUN bun run build

FROM rust:1-bookworm AS service

WORKDIR /src

COPY Cargo.toml Cargo.lock ./

COPY src src

COPY examples examples

COPY models/catalog.json models/catalog.json

COPY docs/openapi.yaml docs/asyncapi.yaml docs/

ENV CARGO_PROFILE_RELEASE_DEBUG=0 CARGO_PROFILE_RELEASE_STRIP=true

RUN cargo build --release --locked --bin face-rs

RUN mkdir -p /out/models /out/data

FROM gcr.io/distroless/cc-debian12:nonroot

LABEL org.opencontainers.image.source="https://github.com/plivox/face-unlock" \
      org.opencontainers.image.licenses="MIT" \
      org.opencontainers.image.description="Live face authentication in Rust, with liveness detection and a web demo"

COPY --from=service /src/target/release/face-rs /app/face-rs

COPY LICENSE /app/LICENSE

COPY --from=web /src/web/dist /app/web

COPY --from=service --chown=65532:65532 /out/models /models

COPY --from=service --chown=65532:65532 /out/data /data

ENV FACE_UNLOCK_ADDR=0.0.0.0:8092 \
    FACE_UNLOCK_MODELS_DIR=/models \
    FACE_UNLOCK_DB=/data/gallery.redb \
    FACE_UNLOCK_WEB_DIR=/app/web \
    FACE_UNLOCK_PULL_MODELS=1

VOLUME ["/models", "/data"]

EXPOSE 8092

USER nonroot

ENTRYPOINT ["/app/face-rs"]
