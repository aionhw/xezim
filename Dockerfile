ARG RUST_VERSION=1.100
FROM rust:${RUST_VERSION}-bookworm AS build
WORKDIR /src
RUN apt-get update && apt-get install -y --no-install-recommends clang llvm \
    && rm -rf /var/lib/apt/lists/*
COPY Cargo.toml ./
COPY .cargo/config.toml .cargo/clang-linker.sh .cargo/
COPY src/ src/
COPY include/ include/
RUN XEZIM_UVM_DIR=/opt/uvm cargo build --release --bin xezim \
    && llvm-strip --strip-debug target/release/xezim

FROM debian:bookworm-slim
LABEL org.opencontainers.image.source="https://github.com/aionhw/xezim"
COPY --from=build /src/target/release/xezim /usr/local/bin/xezim
COPY include/ /usr/local/include/xezim/
COPY LICENSE /usr/share/doc/xezim/LICENSE
ENV XEZIM_CACHE_DIR=/tmp/xezim-cache
WORKDIR /work
ENTRYPOINT ["/usr/local/bin/xezim"]
