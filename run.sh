#!/bin/sh
# Builds ~/hibiscus-analyzer/report.html from a copy of the Hibiscus DB and opens it.
set -e
DIR=$(dirname "$(readlink -f "$0")")
H2=/usr/lib/jameica/plugins/hibiscus/lib/h2/migration-h2/enabled/h2-1.4.199-fork.jar
HIBISCUS_DB_PASSWORD=$(cat "$HOME/.config/hibiscus-analyzer/password") \
  java -cp "$H2" "$DIR/HibiscusAnalyzer.java" "$DIR/template.html" "$DIR/report.html"
[ "$1" = "--no-open" ] || xdg-open "$DIR/report.html" >/dev/null 2>&1 &
