#!/usr/bin/env bash
set -euo pipefail

# ─── Configuration ────────────────────────────────────────────────────────────
PG_MAJOR="${PG_MAJOR:-16}"
PG_BIN="/usr/lib/postgresql/${PG_MAJOR}/bin"
PGDATA="/data/postgresql"
DB_NAME="${DB_NAME:-kioku}"
DB_USER="${DB_USER:-kioku}"
DB_PASSWORD="${DB_PASSWORD:-kioku}"
REDIS_PASSWORD="${REDIS_PASSWORD:-kioku-redis}"
MINIO_ROOT_USER="${MINIO_ACCESS_KEY:-kioku}"
MINIO_ROOT_PASSWORD="${MINIO_SECRET_KEY:-kioku-minio-password}"

echo "[KIOKU] Preparing stateful runtime..."

# Refresh ld.so.cache for the host GPU libraries bind-mounted at container start.
ldconfig

REDIS_LOCAL_URL="redis://:${REDIS_PASSWORD}@localhost:6379/0"

# ─── Prepare directories ──────────────────────────────────────────────────────
mkdir -p \
    /data/postgresql /data/redis /data/minio /data/ollama/models \
    /data/recordings \
    /run/sshd /var/run/postgresql /root/.ssh /var/log/containers
chmod 700 /root/.ssh
chown postgres:postgres "$PGDATA" /var/run/postgresql 2>/dev/null || true
chown -R redis:redis /data/redis 2>/dev/null || true

# ─── SSH ──────────────────────────────────────────────────────────────────────
if [[ -n "${PUBLIC_KEY:-}" ]]; then
    printf '%s\n' "$PUBLIC_KEY" > /root/.ssh/authorized_keys
    chmod 600 /root/.ssh/authorized_keys
fi
sed -i 's/^#\?PermitRootLogin .*/PermitRootLogin yes/' /etc/ssh/sshd_config
sed -i 's/^#\?PubkeyAuthentication .*/PubkeyAuthentication yes/' /etc/ssh/sshd_config
sed -i 's/^#\?PasswordAuthentication .*/PasswordAuthentication no/' /etc/ssh/sshd_config

# ─── PostgreSQL ───────────────────────────────────────────────────────────────
if [[ ! -f "$PGDATA/PG_VERSION" ]]; then
    echo "[KIOKU] Initializing PostgreSQL ${PG_MAJOR}..."
    sudo -u postgres "$PG_BIN/initdb" -D "$PGDATA"
    echo "listen_addresses='*'" >> "$PGDATA/postgresql.conf"
    echo "host all all 0.0.0.0/0 trust" >> "$PGDATA/pg_hba.conf"

    sudo -u postgres "$PG_BIN/pg_ctl" -D "$PGDATA" -w start
    sudo -u postgres psql -v ON_ERROR_STOP=1 -c "CREATE USER ${DB_USER} WITH PASSWORD '${DB_PASSWORD}';" 2>/dev/null || true
    sudo -u postgres psql -v ON_ERROR_STOP=1 -c "CREATE DATABASE ${DB_NAME} OWNER ${DB_USER};"
    sudo -u postgres psql -v ON_ERROR_STOP=1 -d "$DB_NAME" -c "CREATE EXTENSION IF NOT EXISTS vector;"
    sudo -u postgres psql -v ON_ERROR_STOP=1 -d "$DB_NAME" -c "CREATE EXTENSION IF NOT EXISTS pgcrypto;"
    sudo -u postgres psql -v ON_ERROR_STOP=1 -d "$DB_NAME" -c "CREATE EXTENSION IF NOT EXISTS \"uuid-ossp\";"
    sudo -u postgres psql -v ON_ERROR_STOP=1 -d "$DB_NAME" -c "CREATE SCHEMA IF NOT EXISTS hivemind AUTHORIZATION ${DB_USER};"
    sudo -u postgres psql -v ON_ERROR_STOP=1 -d "$DB_NAME" -c "CREATE SCHEMA IF NOT EXISTS kioku AUTHORIZATION ${DB_USER};"
    sudo -u postgres psql -v ON_ERROR_STOP=1 -d "$DB_NAME" -c "ALTER SCHEMA hivemind OWNER TO ${DB_USER};"
    sudo -u postgres psql -v ON_ERROR_STOP=1 -d "$DB_NAME" -c "ALTER SCHEMA kioku OWNER TO ${DB_USER};"
    sudo -u postgres psql -v ON_ERROR_STOP=1 -d "$DB_NAME" -c "GRANT ALL ON SCHEMA hivemind TO ${DB_USER};"
    sudo -u postgres psql -v ON_ERROR_STOP=1 -d "$DB_NAME" -c "GRANT ALL ON SCHEMA kioku TO ${DB_USER};"
    sudo -u postgres psql -v ON_ERROR_STOP=1 -d "$DB_NAME" -c "ALTER ROLE ${DB_USER} IN DATABASE ${DB_NAME} SET search_path TO hivemind,public;"
    sudo -u postgres "$PG_BIN/pg_ctl" -D "$PGDATA" -m fast -w stop
fi

# ─── Redis ────────────────────────────────────────────────────────────────────
sed -i 's/^bind 127.0.0.1.*/bind 0.0.0.0/' /etc/redis/redis.conf 2>/dev/null || true
sed -i 's/^protected-mode yes/protected-mode no/' /etc/redis/redis.conf 2>/dev/null || true
sed -i 's|^dir .*|dir /data/redis|' /etc/redis/redis.conf 2>/dev/null || true
if grep -q '^requirepass ' /etc/redis/redis.conf 2>/dev/null; then
    sed -i "s/^requirepass .*/requirepass ${REDIS_PASSWORD}/" /etc/redis/redis.conf
else
    echo "requirepass ${REDIS_PASSWORD}" >> /etc/redis/redis.conf
fi
grep -q '^appendonly ' /etc/redis/redis.conf 2>/dev/null \
    && sed -i 's/^appendonly .*/appendonly yes/' /etc/redis/redis.conf \
    || echo 'appendonly yes' >> /etc/redis/redis.conf

# ─── One-shot helper scripts ──────────────────────────────────────────────────
cat > /usr/local/bin/kioku-pull-models.sh <<'PULLSCRIPT'
#!/usr/bin/env bash
set -euo pipefail
echo "[KIOKU] Waiting for Ollama before pulling embedding model..."
for _ in $(seq 1 60); do
    if curl -fsS http://127.0.0.1:11434/api/tags >/dev/null 2>&1; then
        ollama pull nomic-embed-text-v2-moe
        exit 0
    fi
    sleep 5
done
echo "[KIOKU] Ollama did not become ready in time"
exit 1
PULLSCRIPT
chmod +x /usr/local/bin/kioku-pull-models.sh

# hivemind probes the embedding model lazily on the first vector request, so
# block its startup on the model being present to avoid an initial dimension
# race while kioku-pull-models.sh is still downloading it.
cat > /usr/local/bin/kioku-wait-for-embedding-model.sh <<'WAITSCRIPT'
#!/usr/bin/env bash
set -euo pipefail
echo "[KIOKU] Waiting for embedding model before starting hivemind..."
for _ in $(seq 1 60); do
    if curl -fsS http://127.0.0.1:11434/api/tags 2>/dev/null | grep -q 'nomic-embed-text-v2-moe'; then
        echo "[KIOKU] Embedding model present, starting hivemind."
        exit 0
    fi
    sleep 5
done
echo "[KIOKU] Embedding model still not present after 5 minutes — starting hivemind anyway."
exit 0
WAITSCRIPT
chmod +x /usr/local/bin/kioku-wait-for-embedding-model.sh

cat > /usr/local/bin/kioku-init-minio.sh <<MINIO_INIT
#!/usr/bin/env bash
set -euo pipefail
echo "[KIOKU] Waiting for MinIO..."
for _ in \$(seq 1 60); do
    if mc alias set minio http://localhost:9000 "${MINIO_ROOT_USER}" "${MINIO_ROOT_PASSWORD}" >/dev/null 2>&1; then
        mc mb --ignore-existing "minio/${MINIO_BUCKET:-kioku-recordings}"
        echo "[KIOKU] MinIO bucket ready."
        exit 0
    fi
    sleep 5
done
echo "[KIOKU] MinIO did not become ready in time"
exit 1
MINIO_INIT
chmod +x /usr/local/bin/kioku-init-minio.sh

# ─── Supervisord config ───────────────────────────────────────────────────────
cat > /etc/supervisor/conf.d/kioku.conf <<SUPERVISOR
[supervisord]
nodaemon=true
logfile=/var/log/supervisord.log

# ── Infrastructure ────────────────────────────────────────────────────────────

[program:postgresql]
command=${PG_BIN}/postgres -D ${PGDATA}
user=postgres
autostart=true
autorestart=true
stdout_logfile=/var/log/postgres.log
stderr_logfile=/var/log/postgres.err

[program:redis]
command=/usr/bin/redis-server /etc/redis/redis.conf --daemonize no
autostart=true
autorestart=true
stdout_logfile=/var/log/redis.log
stderr_logfile=/var/log/redis.err

[program:minio]
command=/usr/local/bin/minio server /data/minio --address ":9000" --console-address ":9001"
environment=MINIO_ROOT_USER="${MINIO_ROOT_USER}",MINIO_ROOT_PASSWORD="${MINIO_ROOT_PASSWORD}"
autostart=true
autorestart=true
stdout_logfile=/var/log/minio.log
stderr_logfile=/var/log/minio.err

[program:ollama]
command=/usr/local/bin/ollama serve
environment=OLLAMA_HOST="0.0.0.0:11434",OLLAMA_MODELS="/data/ollama/models"
autostart=true
autorestart=true
stdout_logfile=/var/log/ollama.log
stderr_logfile=/var/log/ollama.err

[program:sshd]
command=/usr/sbin/sshd -D -e
autostart=true
autorestart=true
stdout_logfile=/var/log/sshd.log
stderr_logfile=/var/log/sshd.err

# ── One-shot init jobs ────────────────────────────────────────────────────────

[program:ollama-pull]
command=/usr/local/bin/kioku-pull-models.sh
autostart=true
autorestart=false
startsecs=0
stdout_logfile=/var/log/ollama-pull.log
stderr_logfile=/var/log/ollama-pull.err

[program:minio-init]
command=/usr/local/bin/kioku-init-minio.sh
autostart=true
autorestart=false
startsecs=0
stdout_logfile=/var/log/minio-init.log
stderr_logfile=/var/log/minio-init.err

# ── Kioku backends ─────────────────────────────────────────────────────────────

[program:kioku-server]
command=/usr/local/bin/kioku-server
environment=DB_HOST="127.0.0.1",DB_PORT="5432",DB_NAME="${DB_NAME}",DB_USER="${DB_USER}",DB_PASSWORD="${DB_PASSWORD}",DB_MAX_CONNECTIONS="10",DB_SCHEMA="hivemind",JWT_SECRET="${HIVEMIND_JWT_SECRET}",JWT_TTL_SECONDS="2592000",ENCRYPTION_SECRET="${HIVEMIND_ENCRYPTION_SECRET}",INTERNAL_SECRET="${INTERNAL_API_SECRET:-}",KIOKU_API_URL="http://127.0.0.1:8056",KIOKU_ADMIN_API_URL="http://127.0.0.1:8001",KIOKU_ADMIN_TOKEN="${KIOKU_ADMIN_API_TOKEN}",HOST="0.0.0.0",PORT="8056",EMBEDDING_API_URL="http://127.0.0.1:11434",EMBEDDING_MODEL="nomic-embed-text-v2-moe",ADMIN_API_URL="http://127.0.0.1:8001",MEETING_API_URL="http://127.0.0.1:8081",TRANSCRIPTION_COLLECTOR_URL="http://127.0.0.1:8081",MCP_URL="http://127.0.0.1:18888",HIVEMIND_API_URL="http://127.0.0.1:9100",REDIS_URL="${REDIS_LOCAL_URL}",PUBLIC_BASE_URL="${KIOKU_PUBLIC_URL:-http://localhost:8056}",CORS_ORIGINS="${CORS_ORIGINS:-*}",RUST_LOG="${LOG_LEVEL:-info}"
startretries=12
autorestart=true
stdout_logfile=/var/log/kioku-server.log
stderr_logfile=/var/log/kioku-server.err

[program:kioku-worker]
command=/usr/local/bin/kioku-worker
environment=DB_HOST="127.0.0.1",DB_PORT="5432",DB_NAME="${DB_NAME}",DB_USER="${DB_USER}",DB_PASSWORD="${DB_PASSWORD}",REDIS_URL="${REDIS_LOCAL_URL}",RUST_LOG="${LOG_LEVEL:-info}"
startretries=12
autorestart=true
stdout_logfile=/var/log/kioku-worker.log
stderr_logfile=/var/log/kioku-worker.err

[program:hivemind]
command=/bin/bash -c '/usr/local/bin/kioku-wait-for-embedding-model.sh; exec /usr/local/bin/kioku-hivemind'
environment=DB_HOST="localhost",DB_PORT="5432",DB_NAME="${DB_NAME}",DB_USER="${DB_USER}",DB_PASSWORD="${DB_PASSWORD}",DB_MAX_CONNECTIONS="10",DB_SCHEMA="hivemind",JWT_SECRET="${HIVEMIND_JWT_SECRET}",JWT_TTL_SECONDS="2592000",ENCRYPTION_SECRET="${HIVEMIND_ENCRYPTION_SECRET}",INTERNAL_SECRET="${INTERNAL_API_SECRET:-}",KIOKU_API_URL="http://localhost:8056",KIOKU_ADMIN_API_URL="http://127.0.0.1:8001",KIOKU_ADMIN_TOKEN="${KIOKU_ADMIN_API_TOKEN}",HOST="0.0.0.0",PORT="9100",EMBEDDING_API_URL="http://localhost:11434",EMBEDDING_MODEL="nomic-embed-text-v2-moe"
autostart=true
autorestart=true
stdout_logfile=/var/log/hivemind.log
stderr_logfile=/var/log/hivemind.err

# The server owns 127.0.0.1:18888. Compose publishes this listener on host port 18888.
[program:mcp]
command=/usr/local/bin/kioku-mcp
environment=KIOKU_API_URL="http://127.0.0.1:8056",HIVEMIND_API_URL="http://127.0.0.1:9100",PORT="18889",RUST_LOG="${LOG_LEVEL:-info}"
autostart=true
autorestart=true
stdout_logfile=/var/log/mcp.log
stderr_logfile=/var/log/mcp.err

[program:dashboard]
command=node server.js
directory=/opt/dashboard
environment=NODE_ENV="production",PORT="3001",HOSTNAME="0.0.0.0",KIOKU_API_URL="http://localhost:8056",KIOKU_PUBLIC_API_URL="${KIOKU_PUBLIC_API_URL:-}",KIOKU_ADMIN_API_KEY="${KIOKU_ADMIN_API_TOKEN:-}",KIOKU_ADMIN_API_URL="http://127.0.0.1:8001",KIOKU_ALLOW_DIRECT_LOGIN="${KIOKU_ALLOW_DIRECT_LOGIN:-true}",NEXTAUTH_URL="${NEXTAUTH_URL:-https://dashboard.kioku.chat}",NEXTAUTH_SECRET="${NEXTAUTH_SECRET:-}",GOOGLE_CLIENT_ID="${GOOGLE_CLIENT_ID:-}",GOOGLE_CLIENT_SECRET="${GOOGLE_CLIENT_SECRET:-}",AZURE_AD_CLIENT_ID="${AZURE_AD_CLIENT_ID:-}",AZURE_AD_CLIENT_SECRET="${AZURE_AD_CLIENT_SECRET:-}",AZURE_AD_TENANT_ID="${AZURE_AD_TENANT_ID:-}",SMTP_HOST="${SMTP_HOST:-}",SMTP_USER="${SMTP_USER:-}",SMTP_PASS="${SMTP_PASS:-}",NEXT_PUBLIC_DOCS_URL="${NEXT_PUBLIC_DOCS_URL:-https://docs.kioku.chat}",OPENROUTER_API_KEY="${OPENROUTER_API_KEY:-}",OPENROUTER_LLM_MODEL="${OPENROUTER_LLM_MODEL:-}"
autostart=true
autorestart=true
stdout_logfile=/var/log/dashboard.log
stderr_logfile=/var/log/dashboard.err

SUPERVISOR

# ── Optional: Cloudflare Tunnel ───────────────────────────────────────────────
if [[ -f /etc/cloudflared/config.yml ]]; then
    cat >> /etc/supervisor/conf.d/kioku.conf <<'CLOUDFLARED'

[program:cloudflared]
command=/usr/local/bin/cloudflared tunnel --config /etc/cloudflared/config.yml run
autostart=true
autorestart=true
stdout_logfile=/var/log/cloudflared.log
stderr_logfile=/var/log/cloudflared.err
CLOUDFLARED
    echo "[KIOKU] Cloudflared config found, enabling tunnel"
fi

# ─── Start ────────────────────────────────────────────────────────────────────
echo "[KIOKU] Starting stateful pod..."
exec /usr/bin/supervisord -c /etc/supervisor/conf.d/kioku.conf
