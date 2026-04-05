FROM rust:1.85-bookworm AS builder
WORKDIR /app

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates

RUN cargo build --release -p remote-pi-web

FROM debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /var/lib/remote-pi

ENV REMOTE_PI_BIND=0.0.0.0:3000
ENV REMOTE_PI_DB_PATH=/var/lib/remote-pi/remote-pi.sqlite
ENV RUST_LOG=remote_pi_web=info,tower_http=info

COPY --from=builder /app/target/release/remote-pi-web /usr/local/bin/remote-pi-web

EXPOSE 3000

ENTRYPOINT ["/usr/local/bin/remote-pi-web"]
