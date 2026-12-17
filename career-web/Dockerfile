# Build from the REPO ROOT (path deps into rust/crates/*):
#   docker build -f career-web/Dockerfile -t hragents-career-web .
# Frontend build output is mounted/copied at runtime via FRONTEND_DIST;
# the Rust image only needs binary + seed data.
# NOTE: hragents-core/agents manifests use workspace inheritance, so the
# build stage copies the workspace root manifest plus every member manifest
# (resolution), but only the two dependency crates' sources (build).
FROM rust:1.99-slim-bookworm AS build
WORKDIR /src
COPY rust/Cargo.toml rust/Cargo.toml
COPY rust/crates/hragents-core/Cargo.toml rust/crates/hragents-core/Cargo.toml
COPY rust/crates/hragents-agents/Cargo.toml rust/crates/hragents-agents/Cargo.toml
COPY rust/crates/hragents-store/Cargo.toml rust/crates/hragents-store/Cargo.toml
COPY rust/crates/hragents-ipc/Cargo.toml rust/crates/hragents-ipc/Cargo.toml
COPY rust/crates/hragents-cli/Cargo.toml rust/crates/hragents-cli/Cargo.toml
COPY rust/apps/desktop/Cargo.toml rust/apps/desktop/Cargo.toml
COPY rust/crates/hragents-core rust/crates/hragents-core
COPY rust/crates/hragents-agents rust/crates/hragents-agents
COPY career-web/Cargo.toml career-web/Cargo.toml
COPY career-web/Cargo.lock career-web/Cargo.lock
COPY career-web/src career-web/src
COPY career-web/seed career-web/seed
RUN cargo build --release --locked --manifest-path career-web/Cargo.toml

FROM debian:bookworm-slim AS runtime
RUN groupadd -r career && useradd -r -g career career
WORKDIR /app
COPY --from=build /src/career-web/target/release/hragents-career-web /app/hragents-career-web
COPY --from=build /src/career-web/seed /app/seed
RUN mkdir -p /app/data /app/frontend/dist && chown -R career:career /app
USER career
ENV BIND=0.0.0.0:18741 \
    DATA_DIR=/app/data \
    FRONTEND_DIST=/app/frontend/dist \
    CAREER_WEB_STORE=json
EXPOSE 18741
ENTRYPOINT ["/app/hragents-career-web"]
