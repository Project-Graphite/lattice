#!/bin/sh
set -eu

cd "$(dirname "$0")/../.."
echo 'deb http://deb.debian.org/debian bookworm-backports main' > /etc/apt/sources.list.d/backports.list
apt-get update
apt-get install -y --no-install-recommends dbus fonts-dejavu-core xauth xvfb
apt-get install -y --no-install-recommends -t bookworm-backports mesa-vulkan-drivers

unpacked=$(mktemp -d)
tar -xzf dist/lattice-*-linux-*.tar.gz -C "$unpacked" --strip-components=1
sh "$unpacked/install.sh"
dbus-run-session -- xvfb-run -a "$HOME/.local/bin/lattice" --self-check
