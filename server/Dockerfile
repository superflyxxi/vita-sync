FROM node:26
WORKDIR /app
ENTRYPOINT ["node", "/app/server.js"]
COPY . /app/
RUN ls -lha /app && npm ci
USER 1000:100
