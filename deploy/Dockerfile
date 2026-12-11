# syntax=docker/dockerfile:1
# Multi-stage build: compile the helix binary, then ship only the static-ish
# binary on a distroless runtime so remote hosts get a minimal image.
FROM rust:slim-bookworm AS builder

WORKDIR /src
RUN apt-get update \
    && apt-get install -y --no-install-recommends pkg-config \
    && rm -rf /var/lib/apt/lists/*

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo build --release -p helix-cli --locked \
    && strip target/release/helix-agent

FROM gcr.io/distroless/cc-debian12:nonroot

COPY --from=builder /src/target/release/helix-agent /usr/local/bin/helix-agent
WORKDIR /workspace
USER nonroot:nonroot
ENTRYPOINT ["/usr/local/bin/helix-agent"]
