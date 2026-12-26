#!/bin/sh
set -eu

cd "$(dirname "$0")/../.."
sh scripts/linux/screen.sh

unpacked=$(mktemp -d)
tar -xzf dist/lattice-*-linux-*.tar.gz -C "$unpacked" --strip-components=1
sh "$unpacked/install.sh"
dbus-run-session -- xvfb-run -a "$HOME/.local/bin/lattice" --self-check
