# Compiles the server
FROM rust:1.100-trixie AS build

WORKDIR /source
COPY . .

# The caches keep later builds quick. They aren't part of the image, so the server is copied out
# of them before this step ends
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/source/target \
    cargo build --release --locked -p server && \
    cp target/release/server /server

# The image itself: a small Linux with only the server on it
FROM debian:trixie-slim

# GitHub shows the image on this repo's page because of the first one
LABEL org.opencontainers.image.source="https://github.com/Reyder95/eve-rs" \
      org.opencontainers.image.licenses="AGPL-3.0-only"

RUN useradd --uid 1000 eve && \
    mkdir /config /data && \
    chown eve /config /data

COPY --from=build /server /usr/local/bin/server
COPY LICENSE licenses /usr/share/doc/eve-rs/

USER eve

# 0.0.0.0 because 127.0.0.1 in here can't be reached from outside the container. compose.yaml
# decides who can reach it
ENTRYPOINT ["server", "--config", "/config", "--data", "/data", \
    "--certificates", "/certificates", "--address", "0.0.0.0"]
