# syntax=docker/dockerfile:1
FROM rust:1-slim-bookworm AS build
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY src/ src/
COPY static/ static/
COPY templates/ templates/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/build/target \
    cargo build --locked --release && cp target/release/fileupload /fileupload

FROM debian:bookworm-slim
WORKDIR /app
RUN mkdir -p /data /app/uploads && chown 10001:10001 /data /app/uploads
COPY --from=build /fileupload /usr/local/bin/fileupload
ENV BIND_ADDR=0.0.0.0 DATABASE_URL=sqlite:////data/fileupload.db UPLOAD_FOLDER=/app/uploads
USER 10001:10001
EXPOSE 3000
HEALTHCHECK --interval=20s --timeout=5s --start-period=10s --retries=3 CMD ["fileupload", "healthcheck"]
ENTRYPOINT ["fileupload"]
