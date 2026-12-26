# Building, Testing, and Deploying

This guide covers building **Game List Handheld** locally for desktop preview (macOS/Linux), cross-compiling the `aarch64` Linux binary for ROCKNIX handhelds, and deploying to your device.

## Prerequisites

- **For desktop development / testing**:
  - Rust toolchain (stable, `rustc >= 1.88`)
  - SDL2 development library (`brew install sdl2` on macOS, or `sudo apt install libsdl2-dev pkg-config` on Debian/Ubuntu)
- **For building ROCKNIX `aarch64` releases**:
  - Docker (with `linux/arm64` support — works natively on Apple Silicon Macs via OrbStack/Docker Desktop, or via QEMU binfmt on x86_64)

## Local Desktop Build & Preview

Run in a crisp 2× (`1280×960`) window on macOS or Linux using your keyboard or USB/Bluetooth gamepad:

```sh
# Built-in offline retro showcase mode (no account or server required)
cargo run --release -- --demo

# Connect to production Game List using your local config.toml
cp rocknix/config.example.toml config.toml
# Edit config.toml and add your glk_... API key
cargo run --release

# Connect to a local Game List Worker (e.g. running at 127.0.0.1:8080)
GAMELIST_URL=http://127.0.0.1:8080 cargo run --release
```

### Desktop Keyboard Controls

| Key | Handheld Equivalent |
|---|---|
| Arrow keys / `WASD` | D-Pad |
| `Enter` / `Space` / `Z` | `A` (Confirm) |
| `Esc` / `Backspace` / `X` | `B` (Back) |
| `C` / `Tab` | `X` (Manage) |
| `V` / `F` | `Y` (Search / Toggle View) |
| `Q` / `[` and `E` / `]` | `L1` / `R1` |
| `1` / `PgUp` and `2` / `PgDn` | `L2` / `R2` |
| `R` / `F5` | `START` (Sync / Play on Detail) |
| `/` | `SELECT` (Filter) |

*(When the On-Screen Keyboard modal is open, direct physical keyboard typing also works.)*

## Useful CLI Diagnostic Flags

```sh
# Verify API authentication and print synced lists + game counts
cargo run -- --check-sync

# Scan local ROM folders (respects es_systems.cfg or GAMELIST_ROMS_DIR) and print matches
GAMELIST_ROMS_DIR=/path/to/roms cargo run -- --check-roms

# Render 640x480 PNG screenshots of all UI screens headlessly (no display needed)
GAMELIST_CONFIG=/dev/null cargo run -- --screenshot-demo ./screenshots

# Adjust desktop preview window scale (1, 2, or 3)
cargo run -- --demo --windowed --scale 2
```

## Cross-Compiling for ROCKNIX (`aarch64`)

The project includes [Dockerfile.rocknix](../Dockerfile.rocknix) (Debian Bookworm / `glibc 2.36`, compatible with ROCKNIX `glibc 2.38+`) and [scripts/build-rocknix.sh](../scripts/build-rocknix.sh):

```sh
./scripts/build-rocknix.sh
```

This builds a stripped `aarch64` ELF binary and packages a ready-to-install bundle at `dist/rocknix/`:

```text
dist/rocknix/
├── GameList.sh
└── gamelist/
    ├── gamelist-rocknix
    └── config.example.toml
```

Verify the binary only dynamically links `libSDL2-2.0.so.0` and standard C/math libs:

```sh
docker run --rm --platform linux/arm64 gamelist-rocknix-builder:arm64 \
  readelf -d /src/target/release/gamelist-rocknix | grep NEEDED
```

Expected output:

```text
Shared library: [libSDL2-2.0.so.0]
Shared library: [libgcc_s.so.1]
Shared library: [libm.so.6]
Shared library: [libc.so.6]
```

## Deploying to Your ROCKNIX Device

### Option A: Over SSH (`scripts/deploy-rocknix.sh`)

Enable SSH on your handheld in ROCKNIX (**Network Settings → Enable SSH**), then deploy:

```sh
./scripts/deploy-rocknix.sh root@rocknix.local
# Or using your device's IP address / Tailscale hostname:
./scripts/deploy-rocknix.sh root@192.168.1.50
```

The deploy script preserves any existing cover cache and logs on the device. If `dist/rocknix/gamelist/config.toml` exists locally, it syncs it with `chmod 600`.

### Option B: SD Card Copy

Copy both `dist/rocknix/GameList.sh` and `dist/rocknix/gamelist/` into `/storage/roms/ports/` on your SD card, then refresh gamelists in EmulationStation.

## Verification & Quality Checks

Before opening a PR, run the same checks as GitHub Actions CI:

```sh
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

## Troubleshooting on ROCKNIX

- **Check logs**: Every launch writes stdout/stderr and launch commands to `/storage/roms/ports/gamelist/log.txt`.
- **Verify sync from SSH**:
  ```sh
  GAMELIST_CONFIG=/storage/roms/ports/gamelist/config.toml \
    /storage/roms/ports/gamelist/gamelist-rocknix --check-sync
  ```
- **Verify local ROM matching from SSH**:
  ```sh
  GAMELIST_CONFIG=/storage/roms/ports/gamelist/config.toml \
  GAMELIST_CACHE_DIR=/storage/roms/ports/gamelist/cache \
    /storage/roms/ports/gamelist/gamelist-rocknix --check-roms
  ```
- **Swapped A/B buttons**: Different handhelds map A/B differently in `gamecontrollerdb.txt`. Toggle **Settings → Swap A / B Buttons** on-device, or set `swap_ab = true` in `config.toml`.
- **Small text**: Toggle **Settings → Text Size** between `Large (RG35XXSP)` and `Compact`.
