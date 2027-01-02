# The image of the `mockaw` command: one static binary, for linux/amd64 and linux/arm64.
#
#   docker buildx build --platform linux/amd64,linux/arm64 -t mockaw .
#   docker run -p 3000:3000 -v "$PWD/data.json:/data/data.json:ro" mockaw --data /data/data.json

# Compiles on the machine's own architecture, with Zig as the C compiler and linker for the target.
FROM --platform=$BUILDPLATFORM rust:1.101.0-alpine@sha256:8d4d01b8a90fa378730b35ca7a07c6dae02c95a3b4ca5e4905807206f26ae997 AS build
ARG TARGETARCH
RUN apk add --no-cache cargo-zigbuild
# This image has no `git` program; Cargo's own fetches the Rune dependency of the desktop crate.
ENV CARGO_NET_GIT_FETCH_WITH_CLI=false
WORKDIR /src
COPY . .
RUN case "$TARGETARCH" in \
      amd64) target=x86_64-unknown-linux-musl ;; \
      arm64) target=aarch64-unknown-linux-musl ;; \
      *) echo "unsupported architecture: $TARGETARCH" >&2; exit 1 ;; \
    esac \
    && rustup target add "$target" \
    && cargo zigbuild --release --locked -p mockaw-cli --target "$target" \
    && cp "target/$target/release/mockaw" /mockaw

# No shell and no package manager: CA certificates, time zones and an unprivileged user.
FROM gcr.io/distroless/static-debian13:nonroot@sha256:8ce6dd87e9823c5b48dcfb2c8604714ccb351ce59607327bcc4957448da279b5
COPY --from=build /mockaw /usr/local/bin/mockaw
# The licences of the crates are written by `scripts/notices.sh`, which the release runs first; the
# `[t]` lets a build go on without them.
COPY LICENSE THIRD_PARTY_NOTICES.md THIRD_PARTY_LICENSES.tx[t] /usr/share/doc/mockaw/
LABEL org.opencontainers.image.source="https://github.com/itsmeyaw/mockaw" \
      org.opencontainers.image.licenses="Apache-2.0"
# A number, so that Kubernetes can tell it is not root.
USER 65532:65532
# As in Mockoon's image, relative paths start at the root.
WORKDIR /
EXPOSE 3000
# Mockoon's entrypoint with our name, so `docker run <image> --data <file>` works as it did.
# No log file: it would be lost with the container, and the root filesystem may be read-only.
ENTRYPOINT ["mockaw", "start", "--disable-log-to-file"]
