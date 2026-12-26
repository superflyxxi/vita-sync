FROM node:26
WORKDIR /app
ENTRYPOINT ["node", "/app/server.js"]
COPY package.json package-lock.json /app/
RUN npm ci --omit=dev
COPY . /app
