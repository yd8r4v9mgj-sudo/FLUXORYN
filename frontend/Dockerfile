# Static frontend served by nginx. No build step: plain ES modules.
FROM nginx:1.27-alpine
ENV PORT=8080 \
    API_BASE_URL=http://localhost:8080
RUN rm -f /etc/nginx/conf.d/default.conf
COPY docker/default.conf.template /etc/nginx/templates/default.conf.template
COPY docker/10-fluxoryn-config.envsh /docker-entrypoint.d/10-fluxoryn-config.envsh
RUN chmod +x /docker-entrypoint.d/10-fluxoryn-config.envsh
COPY public/ /usr/share/nginx/html/
EXPOSE 8080
HEALTHCHECK --interval=15s --timeout=3s CMD wget -qO- "http://127.0.0.1:${PORT}/healthz" || exit 1
