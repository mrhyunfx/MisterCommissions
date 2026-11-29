# MisterCommissions · servidor remoto (API + bot de Discord + agente GLM en un solo servicio). Sin Tauri ni interfaz.
# Northflank: Dockerfile /Dockerfile, contexto /. Ver DEPLOY_NORTHFLANK.md.
FROM rust:1-bookworm AS build
WORKDIR /src
# Primero solo el manifiesto: la caché de dependencias sobrevive a los cambios de código.
COPY src-tauri/Cargo.toml src-tauri/Cargo.lock ./src-tauri/
RUN mkdir -p src-tauri/src/bin && echo "fn main(){}" > src-tauri/src/bin/mc_server.rs && echo "" > src-tauri/src/lib.rs \
    && echo "fn main(){}" > src-tauri/build.rs && echo "fn main(){}" > src-tauri/src/main.rs \
    && cargo build --release --locked --manifest-path src-tauri/Cargo.toml --no-default-features --features server --bin mc-server || true
COPY src-tauri/ ./src-tauri/
RUN touch src-tauri/src/lib.rs src-tauri/src/bin/mc_server.rs src-tauri/build.rs \
    && cargo build --release --locked --manifest-path src-tauri/Cargo.toml --no-default-features --features server --bin mc-server

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates libssl3 tzdata && rm -rf /var/lib/apt/lists/* \
    && useradd -r -u 10001 mc && mkdir /data && chown mc /data
COPY --from=build /src/src-tauri/target/release/mc-server /usr/local/bin/mc-server
USER mc
# /data es solo la copia de trabajo: los datos duraderos viven en PostgreSQL (DATABASE_URL).
ENV MC_DATA_DIR=/data PORT=8080
EXPOSE 8080
CMD ["mc-server"]
