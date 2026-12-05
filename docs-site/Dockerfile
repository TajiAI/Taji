# The built site and its server; build first with `DOCS_URL=https://docs.taji.is pnpm build` in this directory.
FROM node:26.13.1-alpine
WORKDIR /app
COPY serve.ts ./
COPY build ./build
USER node
CMD ["node", "serve.ts"]
