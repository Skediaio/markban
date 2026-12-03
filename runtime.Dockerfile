# The read-only markban viewer (markban-app) from a prebuilt web build: nothing is compiled here.
# `web/` is the output of `dx build -p markban-app --release --web` (target/dx/markban-app/release/web:
# `server` and `public/`), built on Debian bookworm so `server` runs on this image's glibc.
# CI (viewer-image.yml): docker build -f runtime.Dockerfile web/
# From a source checkout without a prebuilt web build, use the root `Dockerfile` instead.

FROM debian:bookworm-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends git ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home-dir /data --create-home markban
COPY . /app
USER markban
WORKDIR /data
ENV IP=0.0.0.0 \
    PORT=8080 \
    MARKBAN_GIT_DIR=/data/repo
EXPOSE 8080
VOLUME /data
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
  CMD ["/app/server", "--healthcheck"]
ENTRYPOINT ["/app/server"]
