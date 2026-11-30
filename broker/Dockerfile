FROM node:24.22.3-bookworm-slim@sha256:873f586f3794f52281bd039bf02c048a0be08fde619338f9941bad1eb6b34530
WORKDIR /app
COPY package.json package-lock.json ./
RUN npm ci --omit=dev --ignore-scripts --no-audit --no-fund \
    && npm cache clean --force
COPY beacon.mjs store.mjs database.mjs durable-vault.mjs client-policy.mjs secrets.mjs admin.mjs server.mjs healthcheck.mjs ./
RUN mkdir -p /data && chown node:node /data && chmod 700 /data
ENV NODE_ENV=production BROKER_BIND=0.0.0.0 BROKER_DATA_DIR=/data
USER node
EXPOSE 3001
HEALTHCHECK --interval=30s --timeout=3s --start-period=10s --retries=3 CMD ["node", "/app/healthcheck.mjs"]
CMD ["node", "/app/server.mjs"]
