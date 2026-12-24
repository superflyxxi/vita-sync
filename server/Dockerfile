FROM node:26
WORKDIR /app
ENTRYPOINT ["node", "/app/server.js"]
COPY package.json package-lock.json server.js /app/
RUN npm ci
