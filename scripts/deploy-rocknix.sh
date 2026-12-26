#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BUNDLE="$ROOT/dist/rocknix"
HOST="${1:-root@rocknix.local}"
REMOTE_DIR="${2:-/storage/roms/ports}"

if [ ! -f "$BUNDLE/gamelist/gamelist-rocknix" ]; then
  echo "Bundle not found; building first..."
  "$ROOT/scripts/build-rocknix.sh"
fi

echo "==> Deploying Game List to ${HOST}:${REMOTE_DIR}..."
ssh -o ConnectTimeout=8 "$HOST" "mkdir -p '$REMOTE_DIR/gamelist'"

# Sync app files while preserving any existing cache/logs on the device
rsync -avz --progress \
  --exclude 'config.toml' \
  --exclude 'cache/' \
  --exclude 'log.txt' \
  "$BUNDLE/GameList.sh" \
  "$BUNDLE/gamelist" \
  "${HOST}:${REMOTE_DIR}/"

# Copy config.toml if present locally (creates or updates device config)
if [ -f "$BUNDLE/gamelist/config.toml" ]; then
  rsync -avz "$BUNDLE/gamelist/config.toml" "${HOST}:${REMOTE_DIR}/gamelist/config.toml"
  ssh "$HOST" "chmod 600 '$REMOTE_DIR/gamelist/config.toml'"
fi

ssh "$HOST" "chmod +x '$REMOTE_DIR/GameList.sh' '$REMOTE_DIR/gamelist/gamelist-rocknix'"
echo "==> Deployed! On your RG35XXSP: Start -> Game Settings -> Update Gamelists, then open Ports -> GameList."
