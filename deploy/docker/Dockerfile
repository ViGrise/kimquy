# Runtime base images. Each runtime stage builds from these values and records them as OCI labels.
ARG DEBIAN_RUNTIME_IMAGE=docker.io/library/debian:trixie-slim
ARG DEBIAN_RUNTIME_DIGEST=sha256:62bd423aeee912639ca8ee681c2b762cb3e25137e0a92b20be455898a9f034ad
ARG ALPINE_RUNTIME_IMAGE=docker.io/library/alpine:3.22
ARG ALPINE_RUNTIME_DIGEST=sha256:2e0b81d60597f449baa56dc25d355367869d2dca4cd57e866f1e2b52af3eb55f

FROM rust:1-bookworm@sha256:e12566d5abc17a0da741628782cdb504b68b8961f5bfcf677936bf3e8b32de29 AS chef

ARG CARGO_BUILD_JOBS=2
ENV CARGO_BUILD_JOBS=$CARGO_BUILD_JOBS

WORKDIR /app
COPY rust-toolchain.toml ./
RUN cargo install cargo-chef --version 0.1.78 --locked

# The web interface is the same on every architecture.
FROM --platform=$BUILDPLATFORM node:24-alpine@sha256:deb5d6677935319519001805859a80efb24b45a7e9e291f574809f3b938eba6f AS web
WORKDIR /app
COPY app/package.json app/package-lock.json ./
RUN npm ci
COPY app ./
RUN npm run build

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

# Dependency layers depend only on the recipe, so they stay cached until manifests or Cargo.lock change.
FROM chef AS builder
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --locked --package kimquy-cli --recipe-path recipe.json
COPY Cargo.toml Cargo.lock ./
COPY crates crates
RUN cargo build --release --locked -p kimquy-cli \
  && cp target/release/kimquy /app/kimquy-release

# A musl target links statically, so this binary runs on any Linux distribution of its architecture.
FROM rust:1-alpine@sha256:b1d5dd5a22a09404d3e798c0cf051b689077360374eb505fa5bb93c479693d87 AS musl-chef

ARG CARGO_BUILD_JOBS=2
ENV CARGO_BUILD_JOBS=$CARGO_BUILD_JOBS

RUN apk add --no-cache gcc musl-dev linux-headers make

WORKDIR /app
COPY rust-toolchain.toml ./
RUN cargo install cargo-chef --version 0.1.78 --locked

FROM musl-chef AS musl-builder
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --locked --package kimquy-cli --recipe-path recipe.json
COPY Cargo.toml Cargo.lock ./
COPY crates crates
RUN cargo build --release --locked -p kimquy-cli \
  && cp target/release/kimquy /app/kimquy-release

# Release binaries alone, for packaging with
# `docker buildx build --target binary --output type=local,dest=<dir>`
# (dynamic, glibc) or `--target binary-musl` (static).
FROM scratch AS binary
COPY --from=builder /app/kimquy-release /kimquy

FROM scratch AS binary-musl
COPY --from=musl-builder /app/kimquy-release /kimquy

# Debian image with the dynamic glibc binary, published with the -debian tag suffix.
# The builder uses bookworm, so this binary needs glibc 2.36 or newer.
FROM ${DEBIAN_RUNTIME_IMAGE}@${DEBIAN_RUNTIME_DIGEST} AS runtime-debian
ARG DEBIAN_RUNTIME_IMAGE
ARG DEBIAN_RUNTIME_DIGEST
LABEL org.opencontainers.image.base.name="${DEBIAN_RUNTIME_IMAGE}" \
  org.opencontainers.image.base.digest="${DEBIAN_RUNTIME_DIGEST}"
RUN apt-get update \
  && apt-get upgrade -y \
  && apt-get install -y --no-install-recommends ca-certificates \
  && rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/kimquy-release /usr/local/bin/kimquy
COPY deploy/docker/entrypoint.sh /usr/local/bin/kimquy-entrypoint
COPY config/kimquy.toml /usr/share/kimquy/kimquy.toml
COPY --from=web /app/dist /usr/local/share/kimquy/web
COPY LICENSE /usr/share/doc/kimquy/LICENSE
# The store, the node's key and the configuration. Docker gives a new named
# volume the owner of this folder.
RUN mkdir /data && chown 10001:10001 /data
VOLUME /data
WORKDIR /data
ENV HOME=/data KIMQUY_STORE=/data/store KIMQUY_CONFIG=/data/kimquy.toml
USER 10001:10001
EXPOSE 4433/udp
ENTRYPOINT ["kimquy-entrypoint"]
CMD ["run"]

# Default image with the static musl binary, published with the unsuffixed and latest tags.
# It is the last stage, so a build without --target produces it.
FROM ${ALPINE_RUNTIME_IMAGE}@${ALPINE_RUNTIME_DIGEST} AS runtime-alpine
ARG ALPINE_RUNTIME_IMAGE
ARG ALPINE_RUNTIME_DIGEST
LABEL org.opencontainers.image.base.name="${ALPINE_RUNTIME_IMAGE}" \
  org.opencontainers.image.base.digest="${ALPINE_RUNTIME_DIGEST}"
RUN apk upgrade --no-cache \
  && apk add --no-cache ca-certificates

COPY --from=musl-builder /app/kimquy-release /usr/local/bin/kimquy
COPY deploy/docker/entrypoint.sh /usr/local/bin/kimquy-entrypoint
COPY config/kimquy.toml /usr/share/kimquy/kimquy.toml
COPY --from=web /app/dist /usr/local/share/kimquy/web
COPY LICENSE /usr/share/doc/kimquy/LICENSE
# The store, the node's key and the configuration. Docker gives a new named
# volume the owner of this folder.
RUN mkdir /data && chown 10001:10001 /data
VOLUME /data
WORKDIR /data
ENV HOME=/data KIMQUY_STORE=/data/store KIMQUY_CONFIG=/data/kimquy.toml
USER 10001:10001
EXPOSE 4433/udp
ENTRYPOINT ["kimquy-entrypoint"]
CMD ["run"]
