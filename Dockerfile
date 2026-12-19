# syntax=docker/dockerfile:1
# One image: builds the SvelteKit frontend and the Rust server, and the server
# serves both the page and the socket.io endpoint. Used by Railway and compose.

ARG RUST_VERSION=1.81.0
ARG APP_NAME=battleship

################################################################################
# Frontend: static SvelteKit build -> /app/build

FROM node:20-alpine AS frontend
WORKDIR /app
COPY app/package.json app/package-lock.json ./
RUN npm ci
COPY app/ ./
RUN npm run build

################################################################################
# Server: Rust release binary -> /bin/server
# (No --mount=type=cache: Railway requires service-specific cache ids.)

FROM rust:${RUST_VERSION}-alpine AS build
ARG APP_NAME
WORKDIR /app
RUN apk add --no-cache clang lld musl-dev git
ENV SQLX_OFFLINE=true
COPY Cargo.toml Cargo.lock build.rs ./
COPY src ./src
COPY migrations ./migrations
COPY .sqlx ./.sqlx
RUN cargo build --locked --release && cp ./target/release/$APP_NAME /bin/server

################################################################################
# Runtime

FROM alpine AS final
ARG UID=10001
RUN adduser --disabled-password --gecos "" --home "/nonexistent" \
    --shell "/sbin/nologin" --no-create-home --uid "${UID}" appuser
USER appuser
COPY --from=build /bin/server /bin/
COPY --from=frontend /app/build /srv/static
ENV STATIC_DIR=/srv/static
EXPOSE 3000
CMD ["/bin/server"]
