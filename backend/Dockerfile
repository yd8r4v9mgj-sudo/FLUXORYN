# syntax=docker/dockerfile:1.7
# ---- build -------------------------------------------------------------------
FROM rust:1-bookworm AS builder
WORKDIR /app

# Cache dependencies: build once with stub sources, then with the real ones.
COPY Cargo.toml Cargo.lock* ./
RUN mkdir src \
 && echo 'fn main() {}' > src/main.rs \
 && echo '' > src/lib.rs \
 && cargo build --release --locked 2>/dev/null || cargo build --release \
 && rm -rf src

COPY migrations ./migrations
COPY src ./src
RUN touch src/main.rs src/lib.rs && cargo build --release --bin fluxoryn

# ---- runtime -----------------------------------------------------------------
FROM debian:bookworm-slim AS runtime
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --no-create-home fluxoryn
WORKDIR /app
COPY --from=builder /app/target/release/fluxoryn /app/fluxoryn
USER fluxoryn
ENV PORT=8080 \
    LOG_FORMAT=json \
    RUST_LOG=info,fluxoryn=info,tower_http=info,sqlx=warn
EXPOSE 8080
HEALTHCHECK --interval=15s --timeout=3s --start-period=20s --retries=3 \
  CMD curl -fsS "http://127.0.0.1:${PORT}/health/live" || exit 1
CMD ["/app/fluxoryn"]
