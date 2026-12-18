#!/usr/bin/env bash
# Runs once after the dev container is created.
set -euo pipefail

# Named volumes mount as root; hand them to the non-root `vscode` user so cargo
# can write build artifacts and cache crates without sudo.
sudo chown -R vscode:vscode /workspace/target /usr/local/cargo/registry

# Install the toolchain pinned in rust-toolchain.toml (docs/adr/0003; the Dockerfile
# reads the same file). This is container-scoped via rustup and does not touch the host's
# toolchain.
cd /workspace
rustup toolchain install

# Turn on the repo's git hooks (pre-commit runs cargo fmt --all --check); same as `make hooks`.
git config core.hooksPath .githooks

# psql + jq back the debugging / curl flows documented in the README.
sudo apt-get update
sudo apt-get install -y --no-install-recommends postgresql-client jq
sudo rm -rf /var/lib/apt/lists/*

# Pre-download dependencies so the first build is just compilation.
cargo fetch

echo "Dev container ready. Run 'cargo run -p server' and open http://localhost:8080/swagger-ui/"
