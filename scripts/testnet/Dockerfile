# The image of every machine of the test network: the kimquy program, the
# relay server of the same Iroh release, and the tools that shape and capture
# traffic. Built from the repository root.
FROM rust:1-slim-trixie AS build
ARG IROH_VERSION
# Few jobs, since each link takes gigabytes of memory.
ENV CARGO_BUILD_JOBS=3 CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
RUN --mount=type=cache,target=/usr/local/cargo/registry \
  cargo install iroh-relay --version "=${IROH_VERSION}" --features server --locked --root /out
WORKDIR /src
COPY . .
# The image's own toolchain stands in for the channel the repository names.
RUN rm -f rust-toolchain.toml
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/target \
  CARGO_TARGET_DIR=/target cargo build --release --locked -p kimquy-cli \
  && cp /target/release/kimquy /out/bin/

FROM debian:trixie-slim
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends iproute2 tcpdump ca-certificates \
  && rm -rf /var/lib/apt/lists/*
COPY --from=build /out/bin/kimquy /out/bin/iroh-relay /usr/local/bin/
COPY scripts/testnet/machine.sh /usr/local/bin/machine
ENV KIMQUY_STORE=/kimquy/store KIMQUY_CONFIG=/kimquy/kimquy.toml
WORKDIR /kimquy
