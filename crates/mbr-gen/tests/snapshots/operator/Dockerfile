# syntax=docker/dockerfile:1
# Multi-stage build for roanoke: dependencies are cooked apart from application code.
#   make docker   (or: docker build -t roanoke .)

ARG RUST_VERSION=1.99.1

FROM lukemathwalker/cargo-chef:latest-rust-${RUST_VERSION} AS chef
WORKDIR /app

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --locked --recipe-path recipe.json -p roanoke
COPY . .
RUN cargo build --release --locked -p roanoke \
    && cp target/release/roanoke /app/roanoke

FROM gcr.io/distroless/cc-debian13:nonroot AS runtime
COPY --from=builder /app/roanoke /usr/local/bin/roanoke
USER 65532:65532
ENTRYPOINT ["/usr/local/bin/roanoke"]
