#!/bin/sh
# Builds the GTK app and installs it for the current user (~/.local).
set -e
cd "$(dirname "$(readlink -f "$0")")"
cargo build --release
install -Dm755 target/release/hibiscus-analyzer "$HOME/.local/bin/hibiscus-analyzer"
install -Dm644 data/io.github.hibiscusanalyzer.HibiscusAnalyzer.desktop \
  "$HOME/.local/share/applications/io.github.hibiscusanalyzer.HibiscusAnalyzer.desktop"
for f in data/icons/hicolor/*/apps/*.svg; do
  install -Dm644 "$f" "$HOME/.local/share/icons/hicolor/${f#data/icons/hicolor/}"
done
touch "$HOME/.local/share/icons/hicolor" # let GTK notice the new icons
echo "installed: ~/.local/bin/hibiscus-analyzer (+ desktop entry and icon)"
