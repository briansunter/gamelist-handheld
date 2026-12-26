#!/bin/bash
# Game List launcher for ROCKNIX (Anbernic RG35XXSP & aarch64 handhelds)
# Installed in /storage/roms/ports/ alongside ./gamelist/

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
APP_DIR="$SCRIPT_DIR/gamelist"
LAUNCH_FILE="/tmp/gamelist_launch.sh"

cd "$APP_DIR" || exit 1

# Keep config.toml and cover art cache neatly inside the port folder
export GAMELIST_CONFIG="$APP_DIR/config.toml"
export GAMELIST_CACHE_DIR="$APP_DIR/cache"

# Use ROCKNIX's GameController DB if not already exported by EmulationStation
if [ -z "${SDL_GAMECONTROLLERCONFIG:-}" ] && [ -z "${SDL_GAMECONTROLLERCONFIG_FILE:-}" ]; then
  if [ -f "/storage/.config/SDL-GameControllerDB/gamecontrollerdb.txt" ]; then
    export SDL_GAMECONTROLLERCONFIG_FILE="/storage/.config/SDL-GameControllerDB/gamecontrollerdb.txt"
  elif [ -f "/usr/share/sdl2/gamecontrollerdb.txt" ]; then
    export SDL_GAMECONTROLLERCONFIG_FILE="/usr/share/sdl2/gamecontrollerdb.txt"
  fi
fi

# Prefer Wayland when running under ROCKNIX Sway/KWin
if [ -z "${SDL_VIDEODRIVER:-}" ] && [ -n "${WAYLAND_DISPLAY:-}" ]; then
  export SDL_VIDEODRIVER="wayland"
fi

: > "$APP_DIR/log.txt"

# Loop so launching a ROM or Port tears down SDL2 cleanly, runs the game,
# and returns right back to Game List when you exit the game!
while true; do
  rm -f "$LAUNCH_FILE"
  "$APP_DIR/gamelist-rocknix" "$@" >> "$APP_DIR/log.txt" 2>&1
  if [ -s "$LAUNCH_FILE" ]; then
    mv "$LAUNCH_FILE" "${LAUNCH_FILE}.run"
    echo "[GameList] Running handoff via ${LAUNCH_FILE}.run" >> "$APP_DIR/log.txt"
    cat "${LAUNCH_FILE}.run" >> "$APP_DIR/log.txt"
    /bin/bash "${LAUNCH_FILE}.run" >> "$APP_DIR/log.txt" 2>&1
    rm -f "${LAUNCH_FILE}.run"
    sync || true
    cd "$APP_DIR" || exit 1
    continue
  fi
  break
done
