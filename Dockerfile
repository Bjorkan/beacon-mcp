# syntax=docker/dockerfile:1.29@sha256:572cebbc2b15e6f84c077742952674889cb63cd5e9b80abdffcbe587b6f19183
FROM rust:1.100.0-bookworm@sha256:75d26c23c24cc6ea1cdabf0714a6bff8fd7bf3248716043fd7ae86dac7f41b94 AS build
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    cargo build --release --locked --package beacon-mcp

FROM debian:bookworm-slim@sha256:734a72b3d6142a71993b4bc580ca01d8ca687f77a2c422d96a961d3376b179bc AS runtime
LABEL org.opencontainers.image.title="Beacon MCP Server" \
      org.opencontainers.image.description="Read-only MCP gateway for MeshCore Beacon" \
      org.opencontainers.image.source="https://github.com/Bjorkan/beacon-mcp" \
      org.opencontainers.image.version="3.1.0"
RUN apt-get update && apt-get install --no-install-recommends -y ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --uid 1000 --user-group --no-create-home --shell /usr/sbin/nologin beacon
COPY --from=build /app/target/release/beacon-mcp /usr/local/bin/beacon-mcp
USER beacon:beacon
ENV HOST=0.0.0.0 PORT=3000
EXPOSE 3000
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 CMD ["/usr/local/bin/beacon-mcp", "--healthcheck"]
STOPSIGNAL SIGTERM
CMD ["/usr/local/bin/beacon-mcp"]
