#!/usr/bin/env bash
set -euo pipefail

version=$(jq -r '.releases[0].app_version' <<< "$PLAN")
install_dir="$RUNNER_TEMP/forager-release"
config_dir="$RUNNER_TEMP/forager-config"
state_dir="$RUNNER_TEMP/forager-state"
home_dir="$RUNNER_TEMP/forager-home"
mkdir -p "$install_dir" "$state_dir" "$home_dir"
tar -xJf "artifacts/forager-$TARGET.$ARCHIVE" -C "$install_dir"
binary=$(find "$install_dir" -type f -name forager -print -quit)
test -n "$binary"
test -x "$binary"
test "$(uname -m)" = "$HOST_ARCH"
file "$binary" | grep -F "$FILE_ARCH"
binary_dir=$(dirname "$binary")
PATH="$binary_dir:$PATH"
export PATH
test "$(command -v forager)" = "$binary"
test "$(forager --version)" = "forager $version"
# `config set` writes the file with the private permissions the report checks.
printf '%s' '["release-gate"]' | FORAGER_CONFIG_DIR="$config_dir" HOME="$home_dir" \
  forager config set providers.exa.keys - > /dev/null
doctor=$(FORAGER_CONFIG_DIR="$config_dir" XDG_STATE_HOME="$state_dir" \
  HOME="$home_dir" forager doctor --offline)
jq -e '
  .ok == true
  and .mode == "offline"
  and all(.providers[]; has("reachable") | not)
  and any(.providers[]; .provider == "exa" and .source == "file")
  and (.permission_warnings | length) == 0
' <<< "$doctor"
