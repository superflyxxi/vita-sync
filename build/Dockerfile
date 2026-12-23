FROM alpine
RUN apk --no-cache add git bash curl
RUN git clone https://github.com/vitasdk/vdpm /opt/vdpm \
	&& cd /opt/vdpm \
	&& ./bootstrap-vitasdk.sh
ENTRYPOINT ["/usr/local/"]
