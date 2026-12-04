# The codex-unofficial-agent image: the harness, and Codex itself pre-installed —
# everything as root.
#
# The container proxy is NOT in this image. The host injects it at
# runtime, and it may not be up at all until a request comes — which
# is why the harness touches nothing of the proxy's until `POST /run`
# arrives: no database, no MCP, before then.
#
# Codex IS in the image, unlike Claude Code: `@openai/codex` is
# Apache-2.0, so nothing forbids shipping it, and a starting container
# needs no registry. The pin lives HERE and nowhere else.
#
# Build from THIS directory. The crate takes the Diverge SDK from
# crates.io, so the build needs the network and nothing beside this
# directory:
#
#     podman build -f Containerfile .
#
# Debian, deliberately: skills carry scripts, and scripts want a real
# distro underneath — apt, glibc, and a first-class Python — not
# musl's approximation of one. The runner is Debian UNSTABLE (sid),
# pinned by digest: the newest userland for the model's commands,
# frozen at a known image. The builder is the stock Debian-based rust
# image — any of them works, because sid's glibc is always at least
# as new as the builder's.
#
# Digests pinned from Docker Hub on 2026-08-29 (the same two cc uses);
# Codex's version from the npm registry on 2026-12-03. Bump
# deliberately.

FROM docker.io/library/rust:1.98.0@sha256:271849e998ffce5776454bbf98c5dc21baafc854ff8e566197908d3aca9a81e8 AS build

WORKDIR /build

COPY Cargo.toml Cargo.lock ./
COPY src src

# --locked: the versions the lockfile beside the crate resolved.
RUN cargo build --release --locked

# debian:sid, by digest.
FROM docker.io/library/debian:sid@sha256:c1acdb109bacb5adf0f2078892ac177ee2e2ce6f88e96c5b743998b5489d36a9

# The agent's world: node and npm for Codex (its npm package is a
# launcher over a per-platform binary; the engines floor is far below
# sid's 24.x), Python with pip and venv for skill scripts, git and
# curl because agentic work reaches for both, and CA certificates so
# TLS works at all.
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        ca-certificates \
        curl \
        git \
        nodejs \
        npm \
        python3 \
        python3-pip \
        python3-venv \
    && rm -rf /var/lib/apt/lists/*

# Debian's PEP 668 guard refuses bare `pip install` into the system
# interpreter. This container IS the disposable environment that
# guard exists to protect elsewhere — a skill installing its own
# dependencies inline is the point — so the guard stands down.
ENV PIP_BREAK_SYSTEM_PACKAGES=1

# Codex, pinned. The harness's argv and config keys assume this
# version's: the README says what to compare when it moves.
RUN npm install -g @openai/codex@0.173.0

# Codex is Apache-2.0: its license and its notice go with it.
COPY third_party/codex /usr/share/doc/codex

COPY --from=build /build/target/release/codex-unofficial-agent /usr/local/bin/codex-unofficial-agent

# The image's arguments schema and its description, read by the proxy.
COPY .diverge /.diverge

# The harness's own server, on the loopback: 8080, or whatever `PORT`
# names. Nothing is exposed — the proxy the host injects is the only
# thing that dials it, and it is beside it.

ENTRYPOINT ["/usr/local/bin/codex-unofficial-agent"]
