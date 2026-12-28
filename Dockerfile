# syntax=docker/dockerfile:1@sha256:572cebbc2b15e6f84c077742952674889cb63cd5e9b80abdffcbe587b6f19183
# One image: the service and the commands it runs (see docs/design/architecture.md).

FROM node:26-trixie-slim@sha256:a74d637856659a6f5bb7e8e815a0c9c0be1901711ae0d0279c1e8a53e8d0c27e AS web
WORKDIR /src/web
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web ./
RUN npm run build

FROM rust:1.100-slim-trixie@sha256:ad7ede69a91f2774ba938f9beeb7971568f056854f269b7be7b27cfb4d72062e AS build
RUN apt-get update \
    && apt-get install --yes --no-install-recommends cmake g++ make
WORKDIR /src
# The dependencies build on stub crates, in a layer that stays cached until a manifest changes.
# The stubs and what they built go, so that nothing of them can pass for the real crates.
COPY Cargo.toml Cargo.lock ./
COPY --parents crates/*/Cargo.toml ./
RUN for crate in crates/*; do \
        mkdir "$crate/src" \
        && touch "$crate/src/lib.rs" \
        && echo 'fn main() {}' > "$crate/src/main.rs" \
        || exit 1; \
    done \
    && cargo build --release --locked --package dalsegno \
    && cargo clean --release --workspace \
    && rm -r crates
COPY crates crates
# The binary embeds the UI; a build without it would still compile, so check it is there.
COPY --from=web /src/web/dist web/dist
RUN test -f web/dist/index.html
RUN cargo build --release --locked --package dalsegno

FROM debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979 AS tools
ARG YTDLP_VERSION=2026.12.12
ARG DENO_VERSION=2.9.10
RUN apt-get update \
    && apt-get install --yes --no-install-recommends ca-certificates curl unzip
# Each download must match the checksum published with its release, or the build stops.
ARG TARGETARCH
RUN case "$TARGETARCH" in \
        amd64) file=yt-dlp_linux ;; \
        arm64) file=yt-dlp_linux_aarch64 ;; \
        *) echo "no yt-dlp build for '$TARGETARCH'" >&2; exit 1 ;; \
    esac \
    && cd "$(mktemp --directory)" \
    && release="https://github.com/yt-dlp/yt-dlp/releases/download/${YTDLP_VERSION}" \
    && curl --fail --location --silent --show-error --remote-name-all \
        "$release/$file" "$release/SHA2-256SUMS" \
    && awk -v file="$file" '$2 == file' SHA2-256SUMS > expected \
    && sha256sum --check --strict expected \
    && install --mode=755 "$file" /usr/local/bin/yt-dlp
RUN case "$TARGETARCH" in \
        amd64) file=deno-x86_64-unknown-linux-gnu.zip ;; \
        arm64) file=deno-aarch64-unknown-linux-gnu.zip ;; \
        *) echo "no Deno build for '$TARGETARCH'" >&2; exit 1 ;; \
    esac \
    && cd "$(mktemp --directory)" \
    && release="https://github.com/denoland/deno/releases/download/v${DENO_VERSION}" \
    && curl --fail --location --silent --show-error --remote-name-all \
        "$release/$file" "$release/$file.sha256sum" \
    && awk -v file="$file" '$2 == file' "$file.sha256sum" > expected \
    && sha256sum --check --strict expected \
    && unzip -d /usr/local/bin "$file"

FROM debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979
RUN apt-get update \
    && apt-get install --yes --no-install-recommends ca-certificates ffmpeg \
    && rm -rf /var/lib/apt/lists
COPY --from=tools /usr/local/bin/yt-dlp /usr/local/bin/deno /usr/local/bin/
COPY --from=build /src/target/release/dalsegno /usr/local/bin/
# Not root. A new volume on /data starts with the owner it has here, and `--user` picks another.
RUN install --directory --owner=1000 --group=1000 /data
USER 1000:1000
# Whoever the service runs as may have no home here, and yt-dlp wants a cache.
ENV HOME=/data DALSEGNO_DATA=/data DALSEGNO_BIND=0.0.0.0:8737
EXPOSE 8737
# The service stops cleanly on an interrupt.
STOPSIGNAL SIGINT
CMD ["dalsegno", "serve"]
