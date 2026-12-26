#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/dist/rocknix"
IMAGE="gamelist-rocknix-builder:arm64"

echo "==> Building aarch64 Linux binary for ROCKNIX via Docker..."
docker build --platform linux/arm64 -f "$ROOT/Dockerfile.rocknix" -t "$IMAGE" "$ROOT"

echo "==> Packaging ROCKNIX bundle into $OUT..."
rm -rf "$OUT"
mkdir -p "$OUT/gamelist"

CID="$(docker create --platform linux/arm64 "$IMAGE")"
trap 'docker rm -f "$CID" >/dev/null 2>&1 || true' EXIT

docker cp "$CID:/src/target/release/gamelist-rocknix" "$OUT/gamelist/gamelist-rocknix"
chmod +x "$OUT/gamelist/gamelist-rocknix"

cp "$ROOT/rocknix/GameList.sh" "$OUT/GameList.sh"
chmod +x "$OUT/GameList.sh"
cp "$ROOT/rocknix/config.example.toml" "$OUT/gamelist/config.example.toml"

echo "==> Bundle ready:"
ls -lh "$OUT" "$OUT/gamelist"
file "$OUT/gamelist/gamelist-rocknix"
echo ""
echo "Copy both '$OUT/GameList.sh' and '$OUT/gamelist/' to:"
echo "  /storage/roms/ports/   (on your ROCKNIX SD card)"
