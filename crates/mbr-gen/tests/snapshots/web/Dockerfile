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

# mbr-probe: a static healthcheck binary for the shell-less runtime.
FROM chef AS probe
RUN rustup target add "$(uname -m)-unknown-linux-musl"
RUN cargo install --locked --target "$(uname -m)-unknown-linux-musl" --root /probe \
        --git https://github.com/mbround18/mbround18-shared --tag v0.5.0 mbr-probe

# Front end, built with pnpm apart from the binary; served from STATIC_DIR at runtime.
FROM node:26-slim AS web
WORKDIR /web
RUN corepack enable
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml ./
COPY apps/web/package.json apps/web/package.json
RUN pnpm install --frozen-lockfile
COPY apps/web apps/web
RUN pnpm -r build

FROM gcr.io/distroless/cc-debian13:nonroot AS runtime
COPY --from=builder /app/roanoke /usr/local/bin/roanoke
COPY --from=probe /probe/bin/mbr-probe /mbr-probe
COPY --from=web /web/apps/web/dist /srv/static
ENV STATIC_DIR=/srv/static
USER 65532:65532
ENV HOST=0.0.0.0 PORT=8080
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=3s --start-period=10s CMD ["/mbr-probe", "live"]
ENTRYPOINT ["/usr/local/bin/roanoke"]
