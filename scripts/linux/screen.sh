#!/bin/sh
set -eu

echo 'deb http://deb.debian.org/debian bookworm-backports main' > /etc/apt/sources.list.d/backports.list
apt-get update
apt-get install -y --no-install-recommends dbus fonts-dejavu-core xauth xvfb
apt-get install -y --no-install-recommends -t bookworm-backports mesa-vulkan-drivers
