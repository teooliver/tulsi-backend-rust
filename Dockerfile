# Stage 1: Build
#
# The Rust version is NOT set here. It comes from rust-toolchain.toml, the one
# place the project's Rust version is written (see
# docs/adr/0003-rust-version-in-rust-toolchain-file.md).
#
# How: the base image only supplies rustup. Once rust-toolchain.toml is in the
# working directory, rustup uses the version it names, the same way it does on
# a developer's machine. The install gets its own layer, so Docker reuses it
# until rust-toolchain.toml changes.
#
# Use a -bookworm base so the binary is built against the same glibc as the
# runtime stage (debian:bookworm-slim) and can't fail with "GLIBC not found".
FROM rust:1-bookworm AS builder

WORKDIR /app

COPY rust-toolchain.toml ./
RUN rustup toolchain install && rustc --version

# Copy workspace + per-crate manifests first for dependency caching
COPY Cargo.toml Cargo.lock ./
COPY crates/models/Cargo.toml crates/models/Cargo.toml
COPY crates/auth/Cargo.toml crates/auth/Cargo.toml
COPY crates/cache/Cargo.toml crates/cache/Cargo.toml
COPY crates/observability/Cargo.toml crates/observability/Cargo.toml
COPY crates/repositories/Cargo.toml crates/repositories/Cargo.toml
COPY crates/api/Cargo.toml crates/api/Cargo.toml
COPY crates/server/Cargo.toml crates/server/Cargo.toml
COPY crates/seed/Cargo.toml crates/seed/Cargo.toml

# Create dummy source files so cargo can resolve the workspace and cache deps
RUN for c in models auth cache observability repositories api; do \
        mkdir -p crates/$c/src && echo "" > crates/$c/src/lib.rs; \
    done \
    && mkdir -p crates/server/src crates/seed/src \
    && echo "fn main() {}" > crates/server/src/main.rs \
    && echo "fn main() {}" > crates/seed/src/main.rs

RUN cargo build --release && rm -rf crates/*/src

# Copy real source code
COPY crates crates
COPY migrations migrations
# The commit and release being deployed, for GET /version. The deploy workflows
# write these files, because `railway up` uploads files without their Git
# history. The [T] and [E] make them optional: a pattern may match nothing, as in
# a local build, or on staging, which has no release.
COPY Cargo.toml BUILD_COMMI[T] BUILD_RELEAS[E] ./

# COPY keeps the files' original timestamps, which can be older than the dummy
# build above; cargo would then reuse the dummy `fn main() {}` binary. Touch the
# sources so every crate is rebuilt from the real code.
RUN find crates -name '*.rs' -exec touch {} + \
    && BUILD_COMMIT="$(cat BUILD_COMMIT 2>/dev/null || true)" \
       BUILD_RELEASE="$(cat BUILD_RELEASE 2>/dev/null || true)" \
       cargo build --release --bin server

# Stage 2: Runtime
FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/server /usr/local/bin/server

# Removing this for now, the value will be injected at runtime by K3s.
# ENV DATABASE_URL=postgres://db_user_test:12345@db:5432/tulsi_test_db

EXPOSE 8080

CMD ["server"]
