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

# --- runtime: no shell, no package manager, non-root ------------------------------------
FROM gcr.io/distroless/cc-debian13:nonroot AS runtime
COPY --from=builder /app/service /usr/local/bin/app
USER 65532:65532
ENV PORT=8080
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/app"]
