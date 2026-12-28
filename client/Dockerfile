# renovate: datasource=docker depName=vitasdk/vitasdk
FROM vitasdk/vitasdk:2026.08-20261227

ENV RUSTUP_HOME=/usr/local/rustup \
	CARGO_HOME=/usr/local/cargo \
	PATH=/usr/local/cargo/bin:$VITASDK/bin:$PATH \
	RELEASE_DIR=target/armv7-sony-vita-newlibeabihf/release
ENTRYPOINT ["cp", "-v", "/build/target/armv7-sony-vita-newlibeabihf/release/vita-sync.vpk"]

# 1. Install system dependencies (curl/ca-certificates for rustup, lftp for Vita FTP deploy)
RUN apt-get update && \
	apt-get install -y --no-install-recommends ca-certificates build-essential && \
	rm -rf /var/lib/apt/lists/*

# 2. Install Rust nightly + rust-src (for -Z build-std) + cargo-vita
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain nightly --profile minimal && \
	rustup component add rust-src --toolchain nightly
RUN cargo install cargo-vita

WORKDIR /build

# 3. Cache dependency + std compilation layer
COPY Cargo.lock Cargo.toml ./
#RUN mkdir src && echo "fn main() {}" > src/main.rs && \
#	cargo generate-lockfile
RUN mkdir src && echo "fn main() {}" > src/main.rs && \
	cargo +nightly vita build vpk --release

# 4. Copy ONLY src/ (and sce_sys/ if used) so Cargo.toml/Cargo.lock timestamps stay intact
COPY sce_sys ./sce_sys
COPY src ./src
# Aloow specifying version
ARG APP_VERSION=0.0.0
RUN sed -i -e "s/^version = \".*\"/version = \"${APP_VERSION}\"/" Cargo.toml && \
	sed -i "s/__APP_VERSION__/${APP_VERSION}/g" sce_sys/livearea/contents/template.xml && \
	touch src/main.rs && \
	cargo +nightly vita build vpk --release && \
	vita-make-fself -c ${RELEASE_DIR}/vita-sync.velf ${RELEASE_DIR}/eboot.bin && \
	vita-mksfoex -s TITLE_ID=VSYNC0001 -d ATTRIBUTE=32768 "Vita Sync" ${RELEASE_DIR}/param.sfo && \
	vita-pack-vpk -s ${RELEASE_DIR}/param.sfo -b ${RELEASE_DIR}/eboot.bin \
		-a sce_sys/livearea/contents/template.xml=sce_sys/livearea/contents/template.xml \
		-a sce_sys/icon0.png=sce_sys/icon0.png \
		-a sce_sys/livearea/contents/startup.png=sce_sys/livearea/contents/startup.png \
		${RELEASE_DIR}/vita-sync.vpk
		#-a sce_sys/livearea/contents/bg.png=sce_sys/livearea/contents/bg.png \
