# MisterCommissions · modo servidor (bot de Discord + agente + API para los escritorios). Sin Tauri ni interfaz.
# Uso: ver deploy/docker-compose.yml y docs/DISCORD.md.
FROM rust:1-bookworm AS build
WORKDIR /src
COPY src-tauri/ ./src-tauri/
RUN cargo build --release --locked --manifest-path src-tauri/Cargo.toml --no-default-features --features server --bin mc-server

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates tzdata && rm -rf /var/lib/apt/lists/* \
    && useradd -r -u 10001 mc && mkdir /data && chown mc /data
COPY --from=build /src/src-tauri/target/release/mc-server /usr/local/bin/mc-server
USER mc
ENV MC_DATA_DIR=/data MC_BIND=0.0.0.0:8787
VOLUME /data
EXPOSE 8787
HEALTHCHECK --interval=60s --timeout=5s CMD ["sh", "-c", "exec 3<>/dev/tcp/127.0.0.1/8787"]
CMD ["mc-server"]
