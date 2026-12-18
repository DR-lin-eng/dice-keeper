FROM node:22-bookworm-slim AS web-build
WORKDIR /web
COPY frontend/package.json frontend/package-lock.json ./
RUN --mount=type=cache,target=/root/.npm npm ci
COPY frontend/ ./
RUN npm run build

FROM rust:1.88-bookworm AS rust-build
RUN rustup component add rustfmt clippy
WORKDIR /src
COPY Cargo.toml Cargo.lock rustfmt.toml ./
COPY crates ./crates
COPY docs ./docs
COPY migrations ./migrations
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/src/target cargo build --locked --release -p dice-server && cp /src/target/release/dice-server /tmp/dice-server

FROM debian:bookworm-slim AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY LICENSE /usr/share/doc/dice-keeper/LICENSE
COPY --from=rust-build /tmp/dice-server /usr/local/bin/dice-server
COPY --from=web-build /web/dist /app/frontend/dist
COPY migrations /app/migrations
ENV DICE_STATIC_DIR=/app/frontend/dist
EXPOSE 8080
HEALTHCHECK --interval=15s --timeout=3s --retries=5 CMD curl -fsS http://127.0.0.1:8080/api/v1/health/live || exit 1
USER 65532:65532
ENTRYPOINT ["dice-server"]

FROM rust:1.88-bookworm AS test
COPY --from=node:22-bookworm-slim /usr/local/ /usr/local/
RUN rustup component add rustfmt clippy
RUN apt-get update && apt-get install -y --no-install-recommends curl git jq && rm -rf /var/lib/apt/lists/*
WORKDIR /workspace
COPY frontend/package.json frontend/package-lock.json frontend/
RUN --mount=type=cache,target=/root/.npm cd frontend && npm ci && npx playwright install --with-deps chromium
COPY . .
CMD ["bash", "scripts/docker-test.sh"]

FROM rust:1.88-bookworm AS windows-build
RUN apt-get update && apt-get install -y --no-install-recommends gcc-mingw-w64-x86-64 && rm -rf /var/lib/apt/lists/*
RUN rustup target add x86_64-pc-windows-gnu
WORKDIR /src
COPY Cargo.toml Cargo.lock rustfmt.toml ./
COPY .cargo ./.cargo
COPY crates ./crates
COPY docs ./docs
COPY migrations ./migrations
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/src/target cargo build --locked --release --target x86_64-pc-windows-gnu -p dice-server -p dice-windows-launcher && cp /src/target/x86_64-pc-windows-gnu/release/dice-server.exe /tmp/dice-server.exe && cp /src/target/x86_64-pc-windows-gnu/release/DiceKeeper.exe /tmp/DiceKeeper.exe

FROM scratch AS windows-artifact
COPY --from=windows-build /tmp/dice-server.exe /dice-server.exe
COPY --from=windows-build /tmp/DiceKeeper.exe /DiceKeeper.exe

FROM scratch AS web-artifact
COPY --from=web-build /web/dist /web
