FROM node:26.13.0-bookworm-slim@sha256:add5c17c14752c54d2f3d519ec46a3815684d41c33f198bcb09fb998f7dcbf68
WORKDIR /app
COPY package.json package-lock.json ./
RUN npm ci --omit=dev --ignore-scripts --no-audit --no-fund \
    && npm cache clean --force
COPY types.mts beacon.mts personal-write.mts store.mts database.mts durable-vault.mts client-policy.mts secrets.mts admin.mts server.mts healthcheck.mts ./
RUN mkdir -p /data && chown node:node /data && chmod 700 /data
ENV NODE_ENV=production BROKER_BIND=0.0.0.0 BROKER_DATA_DIR=/data
USER node
EXPOSE 3001
HEALTHCHECK --interval=30s --timeout=3s --start-period=10s --retries=3 CMD ["node", "/app/healthcheck.mts"]
CMD ["node", "/app/server.mts"]
