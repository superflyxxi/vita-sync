# renovate: datasource=docker depName=vitasdk/vitasdk
FROM vitasdk/vitasdk:2026.08

ENV RUSTUP_HOME=/usr/local/rustup \
	CARGO_HOME=/usr/local/cargo \
	PATH=/usr/local/cargo/bin:$VITASDK/bin:$PATH \
	RELEASE_DIR=target/armv7-sony-vita-newlibeabihf/release

# 1. Install system dependencies (curl/ca-certificates for rustup, lftp for Vita FTP deploy)
RUN apt-get update && \
	apt-get install -y --no-install-recommends ca-certificates build-essential lftp && \
	rm -rf /var/lib/apt/lists/*

# 2. Install Rust nightly + rust-src (for -Z build-std) + cargo-vita
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain nightly --profile minimal && \
	rustup component add rust-src --toolchain nightly
RUN cargo install cargo-vita

WORKDIR /build

# 3. Cache dependency + std compilation layer
COPY Cargo.lock Cargo.toml ./
RUN mkdir src && echo "fn main() {}" > src/main.rs && \
	cargo +nightly vita build vpk --release

# 4. Copy ONLY src/ (and sce_sys/ if used) so Cargo.toml/Cargo.lock timestamps stay intact
COPY src ./src
RUN touch src/main.rs && \
	cargo +nightly vita build vpk --release && \
	vita-make-fself -c ${RELEASE_DIR}/vita-save-client.velf ${RELEASE_DIR}/eboot.bin && \
	vita-mksfoex -s TITLE_ID=VSYNC0001 -d ATTRIBUTE=32768 "Vita Save Sync" ${RELEASE_DIR}/param.sfo && \
	vita-pack-vpk -s ${RELEASE_DIR}/param.sfo -b ${RELEASE_DIR}/eboot.bin ${RELEASE_DIR}/vita-save-client.vpk

# ENTRYPOINT ["lftp", "-p", "1337", "-e", "cd ux0:; put /build/target/armv7-sony-vita-newlibeabihf/release/vita-save-client.vpk; bye"]
ENTRYPOINT ["cp", "-v", "/build/target/armv7-sony-vita-newlibeabihf/release/vita-save-client.vpk"]
