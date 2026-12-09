# The Rust version is set only in rust-toolchain.toml

The project's Rust version used to be written in two places: the Dockerfile (`FROM rust:1.88.0`) and the dev container's `post-create.sh`. Developers' machines used whatever stable Rust they had installed. They drifted apart: local builds ran on 1.98 while the Docker image still built with 1.88, and code that compiled locally (an array mixing `&String` and `&str`) failed in Docker. We decided that `rust-toolchain.toml`, rustup's toolchain file, is the one place the version is written, and that everything else reads it. Changing Rust means editing `channel` in that file and nothing else.

## How each environment reads it

| Where | How it gets the version |
|---|---|
| Developer machine | rustup finds `rust-toolchain.toml` in the repo and uses (and if needed installs) that version for every `cargo` and `rustc` command |
| Dev container | `.devcontainer/post-create.sh` runs `rustup toolchain install` in `/workspace`, which installs the version from the file |
| Docker image | The Dockerfile starts from `rust:1-bookworm`, which only supplies rustup, copies `rust-toolchain.toml` in, and runs `rustup toolchain install` as its own layer |

## Considered Options

| Approach | Why not |
|---|---|
| **`rust-toolchain.toml` read everywhere (chosen)** | — |
| **Pin the version in both the file and the Dockerfile `FROM` line** | Two copies kept in sync by a comment. This is how the drift above happened |
| **A build argument (`ARG RUST_VERSION`) filled in from the file by a script** | Works, but every `docker build` and `docker compose build` must go through the script, and Railway builds the Dockerfile directly |
| **`rust-version` in `Cargo.toml`** | Declares a minimum version and makes older compilers error, but doesn't choose or install a version. Useful for libraries, not for pinning an application's compiler |

## Consequences

- The Docker base image tag (`rust:1-bookworm`) only needs to be recent enough to carry rustup; it doesn't decide the compiler. It must stay a `-bookworm` image to match the `debian:bookworm-slim` runtime stage's glibc.
- The first image build after a version change downloads the toolchain (about 30 seconds). Later builds reuse the cached layer.
- `rustup toolchain install` with no arguments needs rustup 1.28 or newer, which current `rust:` images and the dev container base image include.
- `cargo +<toolchain>` and `RUSTUP_TOOLCHAIN` still override the file for a one-off run, for example to try nightly.
