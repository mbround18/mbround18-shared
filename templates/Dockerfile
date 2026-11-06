# syntax=docker/dockerfile:1
# Multi-stage build for one binary from this workspace. Only `BIN` changes between services.
#   docker build -f templates/Dockerfile --build-arg BIN=example-service -t example-service .

ARG RUST_VERSION=1.99.1

# --- deps cooked apart from application code (cargo-chef) -----------------------------
FROM lukemathwalker/cargo-chef:latest-rust-${RUST_VERSION} AS chef
WORKDIR /app

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
ARG BIN
COPY --from=planner /app/recipe.json recipe.json
# A `crates/*` workspace glob must match at least one entry; the chef skeleton drops the
# repo's `.gitkeep`, so put one back before cooking. Harmless once real crates exist.
RUN mkdir -p crates apps && touch crates/.gitkeep apps/.gitkeep
RUN cargo chef cook --release --locked --recipe-path recipe.json -p ${BIN}
COPY . .
RUN cargo build --release --locked -p ${BIN} \
    && cp target/release/${BIN} /app/service

# --- mbr-probe: static musl healthcheck for the shell-less runtime ----------------------
# Built for the stage's own architecture (`uname -m` matches the musl target triple).
FROM chef AS probe
RUN rustup target add "$(uname -m)-unknown-linux-musl"
COPY --from=planner /app/recipe.json recipe.json
RUN mkdir -p crates apps && touch crates/.gitkeep apps/.gitkeep
RUN cargo chef cook --profile probe --locked --target "$(uname -m)-unknown-linux-musl" \
        --recipe-path recipe.json -p mbr-probe
COPY . .
RUN T="$(uname -m)-unknown-linux-musl" \
    && cargo build --profile probe --locked --target "$T" -p mbr-probe \
    && cp "target/$T/probe/mbr-probe" /app/mbr-probe

# --- runtime: no shell, no package manager, non-root ------------------------------------
FROM gcr.io/distroless/cc-debian13:nonroot AS runtime
COPY --from=builder /app/service /usr/local/bin/app
COPY --from=probe /app/mbr-probe /mbr-probe
USER 65532:65532
ENV PORT=8080
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=3s --start-period=10s CMD ["/mbr-probe", "live"]
ENTRYPOINT ["/usr/local/bin/app"]
