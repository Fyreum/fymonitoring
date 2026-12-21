# syntax=docker/dockerfile:1
#
# FyMonitoring – Release-Build und Basecamp-Image aus einer Datei.
#
#   Release-Archive und Binaries:  [FY_SIGNING_KEY=<schlüsseldatei>] scripts/build-release.sh <build> [--image]
#   Nur das Basecamp-Image:        docker build --build-arg FY_BUILD=57 -t fymonitoring/basecamp .
#   Multi-Arch-Image:              docker buildx build --platform linux/amd64,linux/arm64 …
#
# Alles wird auf der Build-Plattform gebaut; cargo-zigbuild cross-kompiliert die statischen
# musl-Binaries für alle Ziele ohne QEMU. Die Rust-Stufe läuft daher auch für ein
# Multi-Arch-Image nur einmal.
#
# Signieren (Remote-Updates): Build-Arg FY_UPDATE_PUBKEY (Public Key, wird in die Scouts
# einkompiliert) und das BuildKit-Secret fy_signing_key (Schlüsseldatei von `fysign keygen`).
# Ohne beides entstehen Scouts, die keine Remote-Updates annehmen.

ARG FY_BUILD=0

# ---------------------------------------------------------------------------------------------
# Web-UI (wird ins Basecamp eingebettet)
FROM --platform=$BUILDPLATFORM node:24-alpine AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN --mount=type=cache,target=/root/.npm npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

# ---------------------------------------------------------------------------------------------
# Rust: Scout für alle unterstützten Server, Basecamp für x86_64 und aarch64
FROM --platform=$BUILDPLATFORM ghcr.io/rust-cross/cargo-zigbuild:0.25.1 AS rust
ENV SCOUT_TARGETS="x86_64-unknown-linux-musl aarch64-unknown-linux-musl armv7-unknown-linux-musleabihf" \
    BASECAMP_TARGETS="x86_64-unknown-linux-musl aarch64-unknown-linux-musl"
RUN rustup target add $SCOUT_TARGETS
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates
COPY packaging packaging
COPY --from=web /web/dist web/dist
ARG FY_BUILD
ENV FY_BUILD=${FY_BUILD}
# Als Build-Arg (nicht nur im Secret), damit ein anderer Schlüssel den Cache dieser Stufe
# ungültig macht – der Inhalt eines Secrets zählt für den Cache nicht.
ARG FY_UPDATE_PUBKEY=""
ENV FY_UPDATE_PUBKEY=${FY_UPDATE_PUBKEY}
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    --mount=type=secret,id=fy_signing_key \
    set -eu; \
    key=/run/secrets/fy_signing_key; \
    if [ -n "$FY_UPDATE_PUBKEY" ]; then \
        [ -s "$key" ] || { echo "FY_UPDATE_PUBKEY gesetzt, aber Secret fy_signing_key fehlt" >&2; exit 1; }; \
        cargo build --release --locked -p fy-sign; \
        [ "$(target/release/fysign pubkey --key "$key")" = "$FY_UPDATE_PUBKEY" ] \
            || { echo "Schlüsseldatei passt nicht zu FY_UPDATE_PUBKEY" >&2; exit 1; }; \
    else \
        echo "WARNUNG: ohne Signaturschlüssel gebaut – diese Scouts nehmen keine Remote-Updates an" >&2; \
    fi; \
    for t in $SCOUT_TARGETS; do \
        cargo zigbuild --release --locked -p fyscout --target "$t"; \
        install -D -m 0755 "target/$t/release/fyscout" "/out/scout/$t/fyscout"; \
        if [ -n "$FY_UPDATE_PUBKEY" ]; then \
            target/release/fysign sign --key "$key" --target "$t" --build "$FY_BUILD" "/out/scout/$t/fyscout"; \
        fi; \
    done; \
    for t in $BASECAMP_TARGETS; do \
        cargo zigbuild --release --locked -p fybasecamp --target "$t"; \
        install -D -m 0755 "target/$t/release/fybasecamp" "/out/basecamp/$t/fybasecamp"; \
    done; \
    # Docker-Architekturnamen für die Image-Stufe
    install -D -m 0755 /out/basecamp/x86_64-unknown-linux-musl/fybasecamp /image/amd64/fybasecamp; \
    install -D -m 0755 /out/basecamp/aarch64-unknown-linux-musl/fybasecamp /image/arm64/fybasecamp

# ---------------------------------------------------------------------------------------------
# Release-Archive: je Architektur Basecamp + Installer + Unit + Config + alle Scout-Binaries
FROM --platform=$BUILDPLATFORM alpine:3 AS bundle
RUN apk add --no-cache tar
ARG FY_BUILD
COPY --from=rust /out /out
COPY packaging/install-basecamp.sh packaging/fybasecamp.service packaging/basecamp.toml /pkg/
RUN set -eu; \
    mkdir -p /dist; \
    for arch in x86_64 aarch64; do \
        target="$arch-unknown-linux-musl"; \
        name="fymonitoring-b$FY_BUILD-linux-$arch"; \
        dir="/tmp/$name"; \
        mkdir -p "$dir"; \
        install -m 0755 "/out/basecamp/$target/fybasecamp" "$dir/fybasecamp"; \
        install -m 0755 /pkg/install-basecamp.sh "$dir/install.sh"; \
        install -m 0644 /pkg/fybasecamp.service /pkg/basecamp.toml "$dir/"; \
        cp -R /out/scout "$dir/scout"; \
        echo "$target" > "$dir/TARGET"; \
        tar -C /tmp --owner=0 --group=0 -czf "/dist/$name.tar.gz" "$name"; \
    done; \
    cp -R /out/scout /out/basecamp /dist/; \
    cd /dist && find . -type f ! -name SHA256SUMS | sort | xargs sha256sum > SHA256SUMS; \
    # Leeres Datenverzeichnis für das Image, beschreibbar für den Benutzer nonroot
    mkdir -p /image-data && chown 65532:65532 /image-data

FROM scratch AS artifacts
COPY --from=bundle /dist/ /

# ---------------------------------------------------------------------------------------------
# Basecamp-Image (Default-Stufe): statisches Binary auf distroless, läuft als nonroot (65532)
FROM gcr.io/distroless/static-debian12:nonroot AS basecamp
ARG FY_BUILD
ARG TARGETARCH
LABEL org.opencontainers.image.title="FyMonitoring Basecamp" \
      org.opencontainers.image.version="b${FY_BUILD}"
COPY --from=rust /image/${TARGETARCH}/fybasecamp /usr/local/bin/fybasecamp
COPY --from=rust /out/scout /usr/share/fybasecamp/scout
COPY packaging/basecamp.docker.toml /etc/fybasecamp/basecamp.toml
COPY --from=bundle --chown=65532:65532 /image-data /data
ENV FYBASECAMP_CONFIG=/etc/fybasecamp/basecamp.toml
VOLUME /data
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=6s --start-period=10s \
    CMD ["/usr/local/bin/fybasecamp", "healthcheck"]
ENTRYPOINT ["/usr/local/bin/fybasecamp"]
CMD ["serve"]
