FROM node:26
USER 1000:100
WORKDIR /app
ENTRYPOINT ["node", "/app/server.js"]
COPY package.json package-lock.json /app/
RUN npm ci --omit=dev
COPY . /app
