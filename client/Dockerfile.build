FROM rust:1.86-alpine
# renovate: datasource=github-releases depName=vitasdk/vdpm
ARG VDPM_VERSION=v0.1.6
RUN BUILDDEPS="git bash curl" && \
	apk --no-cache add ${BUILDDEPS} && \
	git clone --branch ${VDPM_VERSION} https://github.com/vitasdk/vdpm /opt/vdpm && \
	cd /opt/vdpm && \
	./bootstrap-vitasdk.sh && \
	apk --no-cache del ${BUILDDEPS}

ENV VITASDK=/usr/local/vitasdk
ENV PATH=$VITASDK/bin:$PATH
ENV RELEASE_DIR=target/armv7-sony-vita-newlibeabihf/release

RUN rustup toolchain install nightly && \
	rustup component add rust-src --toolchain nightly
RUN apk --no-cache add musl-dev lftp
RUN cargo install cargo-vita
WORKDIR /build
#ENTRYPOINT ["lftp", "-p", "1337", "-e", "cd ux0:; put /build/target/armv7-sony-vita-newlibeabihf/release/vita-save-client.vpk; bye"]
ENTRYPOINT ["cp", "-v", "/build/target/armv7-sony-vita-newlibeabihf/release/vita-save-client.vpk"]

# Do this so build dependencies are cached
COPY Cargo.lock Cargo.toml ./
# build lock RUN mkdir src && echo "fn main() {}" > src/main.rs && cargo generate-lockfile
RUN mkdir src && echo "fn main() {}" > src/main.rs && \
	cargo +nightly vita build vpk --release

ADD . .
# touch main so it recompiles
# 2. Convert the compiled ELF into an UNSAFE eboot.bin (omit the -s flag!)
# 3. Generate a param.sfo with ATTRIBUTE=32768 (Unsafe / Full ux0 access)
# 4. Replace param.sfo inside the generated .vpk (a .vpk is just a standard ZIP file)
RUN touch src/main.rs && \
	cargo +nightly vita build vpk --release && \
	vita-make-fself -c ${RELEASE_DIR}/vita-save-client.velf ${RELEASE_DIR}/eboot.bin && \
	vita-mksfoex -s TITLE_ID=VSYNC0001 -d ATTRIBUTE=32768 "Vita Save Sync" ${RELEASE_DIR}/param.sfo && \
	vita-pack-vpk -s ${RELEASE_DIR}/param.sfo -b ${RELEASE_DIR}/eboot.bin ${RELEASE_DIR}/vita-save-client.vpk
