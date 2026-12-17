# Karat ACS — image Docker multi-stage.
# Binary Rust satu file: SQLite bundled, TLS rustls (tanpa OpenSSL sistem),
# dashboard ter-embed. Runtime cukup Debian slim + curl untuk healthcheck.

# ---------- Build ----------
FROM rust:1-bookworm AS build
WORKDIR /app

# Cache dependensi: manifest dulu, baru source, supaya ubah kode tidak
# mengunduh ulang semua crate.
COPY Cargo.toml Cargo.lock ./
RUN mkdir -p src \
 && echo 'fn main() {}' > src/main.rs \
 && echo '' > src/lib.rs \
 && cargo build --release \
 && rm -rf src target/release/deps/satset_acs* target/release/satset-acs*

COPY src ./src
COPY web ./web
RUN cargo build --release \
 && cp target/release/satset-acs /usr/local/bin/satset-acs

# ---------- Runtime ----------
FROM debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends curl ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home-dir /app --shell /usr/sbin/nologin karat \
 && mkdir -p /app/data /app/firmware \
 && chown -R karat:karat /app

WORKDIR /app
COPY --from=build /usr/local/bin/satset-acs /usr/local/bin/satset-acs
COPY profiles ./profiles
COPY config.example.toml ./config.example.toml

# Path persisten diarahkan ke volume; config.toml boleh di-mount read-only
# ke /app/config.toml, atau semua lewat env ACS_* (lihat compose.yaml).
ENV ACS_BIND=0.0.0.0 \
    ACS_DB_PATH=/app/data/satset-acs.db \
    ACS_PROFILES_DIR=/app/profiles \
    ACS_FIRMWARE_DIR=/app/firmware

USER karat
EXPOSE 7547 7557 5000
VOLUME ["/app/data", "/app/firmware"]

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
  CMD curl -fsS http://127.0.0.1:5000/healthz || exit 1

ENTRYPOINT ["satset-acs"]
CMD ["--config", "/app/config.toml"]
