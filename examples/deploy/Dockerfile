# One image per service, from the repository's root: docker build -f examples/deploy/Dockerfile --build-arg SERVICE=iam .
FROM rust:1-bookworm AS build

ARG SERVICE

WORKDIR /src
COPY . .

# The registry and the target folder stay between builds, shared by the three services.
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/src/examples/target,sharing=locked \
    cargo build --release --locked --manifest-path examples/Cargo.toml -p "$SERVICE" \
    && cp "examples/target/release/$SERVICE" /service \
    && mkdir -p /resources \
    && if [ -d "examples/services/$SERVICE/resources" ]; then cp -r "examples/services/$SERVICE/resources/." /resources/; fi

FROM debian:bookworm-slim

# curl is for the healthcheck only.
RUN apt-get update && apt-get install -y --no-install-recommends supervisor curl ca-certificates \
    && rm -rf /var/lib/apt/lists/*

ENV SERVER_HOST=0.0.0.0 \
    RPC_HTTP_HOST=0.0.0.0 \
    WITH_HTTP=true \
    WITH_RPC=false \
    WITH_PUBLISHER=false \
    WITH_CONSUMER=false \
    WITH_WORKER=false \
    WITH_SCHEDULER=false

WORKDIR /app

COPY --from=build /service /app/service
COPY --from=build /resources /app/resources
COPY examples/deploy/supervisord.conf /app/supervisord.conf
COPY examples/deploy/entrypoint.sh /usr/local/bin/entrypoint.sh
RUN chmod +x /usr/local/bin/entrypoint.sh

ENTRYPOINT ["entrypoint.sh"]
