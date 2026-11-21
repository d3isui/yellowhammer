#!/usr/bin/env bash
# Installs Yellowhammer for the current user: binaries in ~/.local/bin,
# icons, a launcher entry and the .yhmap file type. Works from a downloaded
# release, or from a source checkout after `cargo build --release`.
# Pass --uninstall to remove it again.
set -euo pipefail
cd "$(dirname "$0")/.."

DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
BIN="$HOME/.local/bin"
ICONS="$DATA/icons/hicolor"

if [[ "${1:-}" == "--uninstall" ]]; then
  rm -f "$BIN/yellowhammer" "$BIN/yellowhammer-cli" \
        "$DATA/applications/yellowhammer.desktop" "$DATA/mime/packages/yellowhammer.xml" \
        "$ICONS/scalable/apps/yellowhammer.svg"
  for n in 16 24 32 48 64 128 256 512; do rm -f "$ICONS/${n}x${n}/apps/yellowhammer.png"; done
  echo "Removed Yellowhammer."
else
  # a source checkout has them in target/release; a downloaded release next to this folder
  for b in yellowhammer yellowhammer-cli; do
    for src in "target/release/$b" "$b"; do
      if [[ -f $src ]]; then install -Dm755 "$src" "$BIN/$b"; break; fi
    done
  done
  for n in 16 24 32 48 64 128 256 512; do
    install -Dm644 "assets/brand/png/icon-$n.png" "$ICONS/${n}x${n}/apps/yellowhammer.png"
  done
  install -Dm644 assets/brand/icon.svg "$ICONS/scalable/apps/yellowhammer.svg"
  install -Dm644 packaging/linux/yellowhammer.desktop "$DATA/applications/yellowhammer.desktop"
  install -Dm644 packaging/linux/yellowhammer-mime.xml "$DATA/mime/packages/yellowhammer.xml"
  echo "Installed Yellowhammer to $BIN (make sure it's on your PATH)."
fi

command -v update-desktop-database >/dev/null && update-desktop-database -q "$DATA/applications" || true
command -v update-mime-database   >/dev/null && update-mime-database "$DATA/mime" >/dev/null || true
command -v gtk-update-icon-cache  >/dev/null && gtk-update-icon-cache -qtf "$ICONS" || true
