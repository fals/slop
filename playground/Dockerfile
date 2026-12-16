# Playground: slop + the official Claude Code client + rustlings to hack on.
FROM rust:1-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked && cp target/release/slop /usr/local/bin/slop

FROM rust:1-bookworm
RUN apt-get update && apt-get install -y --no-install-recommends \
        git curl ca-certificates python3 ripgrep less sudo \
    && rm -rf /var/lib/apt/lists/* \
    && rustup component add clippy rustfmt
RUN useradd -m -s /bin/bash dev && echo 'dev ALL=(ALL) NOPASSWD:ALL' > /etc/sudoers.d/dev
COPY --from=build /usr/local/bin/slop /usr/local/bin/slop
COPY playground/entrypoint.sh /usr/local/bin/playground
USER dev
ENV PATH=/home/dev/.local/bin:/usr/local/cargo/bin:$PATH \
    CARGO_HOME=/home/dev/.cargo
ENV PATH=/home/dev/.cargo/bin:$PATH
# Official Claude Code native build (used by slop's claude-cli provider).
RUN curl -fsSL https://claude.ai/install.sh | bash
# rustlings: small exercises to fix, plus its own source to add features to.
RUN cargo install --locked rustlings \
    && git clone --depth 1 https://github.com/rust-lang/rustlings /home/dev/seed/rustlings-src \
    && rm -rf /home/dev/seed/rustlings-src/.git
WORKDIR /home/dev/work
ENTRYPOINT ["playground"]
