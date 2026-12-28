# Task runner for sooth. Thin wrappers around `cargo`, `npm`, and
# scripts/run-dev.sh -- see README.md#development for the full story.
#
# Install: https://github.com/casey/just
# List recipes: `just` or `just --list`

default:
    @just --list

# Build the debug binary (rebuilds frontend assets first if node_modules is present).
build:
    cargo build

# Build the release binary.
release:
    cargo build --release

# Build (if needed) and serve sooth directly, using real config/env discovery.
run:
    cargo run

# Run the unit tests.
test:
    cargo test --workspace

# Compare crates/quadlet with this machine's podman (5.4 or newer).
test-podman:
    cargo test -p quadlet --test podman -- --ignored

# Test crates/host and crates/sync on this machine, or on another one: `just test-machine me@nas`.
# With more tests at once an SSH server turns some of their connections away.
test-machine HOST="":
    SOOTH_TEST_HOST={{quote(HOST)}} cargo test -p host --test machine --test connection -- --ignored --test-threads=4
    SOOTH_TEST_HOST={{quote(HOST)}} cargo test -p sync --test machine -- --ignored

# Build the container that syncs a folder from git (crates/sync).
sync-image:
    podman build -t sooth-sync -f crates/sync/Containerfile .

# Regenerate web/src/api/types.ts after a change to crates/server/src/types.rs.
types:
    UPDATE_TYPES=1 cargo test -p server --lib typescript

# Regenerate web/src/editor/keys.json, what the editor knows about keys, after a new podman release.
keys:
    cd web && node scripts/keys.mjs

# Build and run v2, interface included. Asks for a password the first time; settings are in dev.toml.
dev2:
    #!/bin/sh
    set -eu
    installed=web/node_modules/.package-lock.json
    if [ ! -e $installed ] || [ web/package-lock.json -nt $installed ]; then
        (cd web && npm ci)
    fi
    (cd web && npm run build)
    cargo build -p server
    if [ ! -e dev.toml ]; then
        echo "Choose a password for this sooth. Only its hash is saved, in dev.toml."
        hash=$(cargo run -q -p server -- --hash-password)
        umask 077
        cat > dev.toml <<EOF
    # For \`just dev2\`. Not in git. docs/upgrading-to-v2.md has all settings.
    auth_password_hash = '$hash'

    # Another folder than ~/.config/containers/systemd:
    # quadlet_dir = "/some/folder"

    # More machines, over SSH:
    # [[machines]]
    # name = "nas"
    # ssh = "me@nas"
    EOF
    fi
    SOOTH_CONFIG=dev.toml exec cargo run -q -p server

# Show v2's interface with made-up machines, no podman or password needed. SCENARIO: full, trouble, empty, connecting or many. More arguments go to vite, such as `--host` to look at it on a phone.
mock SCENARIO="full" *ARGS:
    #!/bin/sh
    set -eu
    cd web
    installed=node_modules/.package-lock.json
    if [ ! -e $installed ] || [ package-lock.json -nt $installed ]; then
        npm ci
    fi
    SCENARIO={{quote(SCENARIO)}} exec npm run mock -- {{ARGS}}

# Build v2's interface into web/dist, which v2's server serves.
web:
    cd web && npm ci && npm run build

# Check v2's interface: types, tests, size (what CI runs).
web-check:
    cd web && npm run check && npm test && npm run build

# Format the Rust source in place.
fmt:
    cargo fmt --all

# Fail if the Rust source isn't formatted (what CI runs).
fmt-check:
    cargo fmt --all --check

# Lint with clippy, denying warnings (what CI runs).
lint:
    cargo clippy --workspace --all-targets -- -D warnings

# fmt-check + lint + test, no frontend rebuild.
check: fmt-check lint test

# Install frontend deps and rebuild static/style.css + static/app.js.
frontend:
    npm ci
    npm run build

# Rebuild static/ on every frontend/** save (run in a second pane).
watch-frontend:
    npm run watch

# Build and run sooth against a scratch quadlet dir; forwards args, e.g. `just dev --port 8123 --fake-no-podman`.
dev *ARGS:
    scripts/run-dev.sh {{ARGS}}

# Mirrors .github/workflows/ci.yml locally: rebuild frontend (fail if static/ is stale), then fmt/clippy/test.
ci: frontend
    git diff --exit-code -- static/style.css static/app.js
    SOOTH_SKIP_FRONTEND_BUILD=1 cargo fmt --all --check
    SOOTH_SKIP_FRONTEND_BUILD=1 cargo clippy --workspace --all-targets -- -D warnings
    SOOTH_SKIP_FRONTEND_BUILD=1 cargo test --workspace
