# Multi-stage Dockerfile for the 1degree Axum API.
# Build from repository root: docker build -f api/Dockerfile -t onedegree-api .
# Builder toolchain pinned to match rust-toolchain.toml (1.100.1).

FROM rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85 AS builder

WORKDIR /build

# Copy dependency manifests, offline SQLx query cache, migrations (embedded by sqlx::migrate!), and API source.
COPY api/Cargo.toml api/Cargo.lock ./
COPY api/.sqlx ./.sqlx
COPY api/migrations ./migrations
COPY api/src ./src

ENV SQLX_OFFLINE=true
RUN cargo build --release --locked --bin api

# Minimal distroless runtime image (nonroot UID/GID 65532, read-only rootfs compatible, zero shell tools).
FROM gcr.io/distroless/cc-debian12:nonroot@sha256:9dac0a79194e45a7da0158a9c6da57b217585af0786db3845d1f0ec1a0dd182f

WORKDIR /app

COPY --from=builder /build/target/release/api /usr/local/bin/api
# Note: sqlx::migrate!("./migrations") already embeds migrations inside /usr/local/bin/api;
# the migrations directory is also copied read-only for operational visibility.
COPY --from=builder /build/migrations /app/migrations

ARG PORT=8080
ENV HOST=0.0.0.0
ENV PORT=${PORT}
ENV APP_ENV=production

EXPOSE ${PORT}

# Uses the binary's built-in `healthcheck` subcommand so no shell or curl is needed in the runtime image.
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
  CMD ["/usr/local/bin/api", "healthcheck"]

USER nonroot:nonroot
ENTRYPOINT ["/usr/local/bin/api"]
