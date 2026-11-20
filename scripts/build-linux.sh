#!/usr/bin/env bash
# Compila Reva en Linux / WSL (WSLg en Windows 11 muestra la ventana).
#   ./scripts/build-linux.sh           # .deb + binario
#   ./scripts/build-linux.sh --deps    # instala antes las dependencias de sistema (apt)
#   ./scripts/build-linux.sh --dev     # modo desarrollo
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ "${1:-}" == "--deps" ]]; then
  sudo apt-get update
  sudo apt-get install -y libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev libayatana-appindicator3-dev patchelf build-essential curl
  command -v node >/dev/null || { curl -fsSL https://deb.nodesource.com/setup_20.x | sudo -E bash - && sudo apt-get install -y nodejs; }
  command -v cargo >/dev/null || curl https://sh.rustup.rs -sSf | sh -s -- -y
fi
source "$HOME/.cargo/env" 2>/dev/null || true
npm --prefix ui ci --no-audit --no-fund
cd apps/desktop
if [[ "${1:-}" == "--dev" ]]; then exec ../../ui/node_modules/.bin/tauri dev; fi
(cd ../.. && cargo test --release -q)
../../ui/node_modules/.bin/tauri build --bundles deb
echo "Paquete: $(ls ../../target/release/bundle/deb/*.deb)"
echo "App:     ../../target/release/reva-desktop   ·   CLI: ../../target/release/reva"
