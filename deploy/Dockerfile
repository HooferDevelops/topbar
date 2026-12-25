FROM nginx:stable-alpine@sha256:83cc137be6094da4a311e2882a048eb15d463ff06250f4c05dd611d27468bdce
COPY --chmod=0444 nginx.conf /etc/nginx/nginx.conf
COPY --chmod=0444 public/latest.json public/topbar.exe /srv/
USER 101:101
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 \
    CMD ["wget", "-q", "-O", "/dev/null", "http://127.0.0.1:8080/latest.json"]
ENTRYPOINT ["nginx", "-g", "daemon off;"]
