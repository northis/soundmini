# Soundmini web server image: a static binary and the PWA shell, no Python.
FROM rust:1-bookworm AS builder

WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY static ./static
ARG SOUNDSAVE_COMMIT=""
ARG SOUNDSAVE_REPO=""
ENV SOUNDSAVE_COMMIT=${SOUNDSAVE_COMMIT} \
    SOUNDSAVE_REPO=${SOUNDSAVE_REPO}
RUN cargo build --release -p soundmini-server

FROM debian:bookworm-slim

# Sync from Yandex Music is pure Rust (HTTP + lofty for tags): no yt-dlp, no
# ffmpeg, no Python in here. The lower-bitrate fallback that needs yt-dlp and
# ffmpeg stays on the host (`soundmini sync`); the server falls back to the
# Yandex stream by itself when those tools are absent.
# ca-certificates is required: rustls reads the system trust store.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*

ARG SOUNDSAVE_COMMIT=""
ARG SOUNDSAVE_VERSION=""
ARG SOUNDSAVE_COMMIT_DATE=""
ARG SOUNDSAVE_CREATED=""
ENV SOUNDSAVE_COMMIT=${SOUNDSAVE_COMMIT} \
    SOUNDSAVE_VERSION=${SOUNDSAVE_VERSION} \
    SOUNDSAVE_COMMIT_DATE=${SOUNDSAVE_COMMIT_DATE} \
    SOUNDSAVE_CREATED=${SOUNDSAVE_CREATED}

WORKDIR /app
COPY --from=builder /src/target/release/soundmini-server /app/soundmini-server
COPY static /app/static

RUN mkdir -p /music /app/data \
    && printf 'VERSION=%s\nCOMMIT=%s\nDATE=%s\nDESCRIPTION=Soundmini web player and API\n' \
       "${SOUNDSAVE_VERSION:-dev}" "${SOUNDSAVE_COMMIT:-dev}" "${SOUNDSAVE_COMMIT_DATE:-}" \
       > /etc/soundmini-release
EXPOSE 8765

HEALTHCHECK --interval=30s --timeout=5s --start-period=60s --retries=3 \
    CMD /app/soundmini-server --healthcheck >/dev/null 2>&1 || exit 1

STOPSIGNAL SIGTERM
CMD ["/app/soundmini-server"]

LABEL org.opencontainers.image.title="Soundmini Server" \
      org.opencontainers.image.description="Soundmini web player and API for a local music library" \
      org.opencontainers.image.source="https://github.com/northis/soundmini" \
      org.opencontainers.image.revision="${SOUNDSAVE_COMMIT}" \
      org.opencontainers.image.version="${SOUNDSAVE_VERSION}" \
      org.opencontainers.image.created="${SOUNDSAVE_CREATED}"
