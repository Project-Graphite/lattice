#!/bin/sh
set -eu

cd "$(dirname "$0")/../.."
version="${VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)}"
version="${version#v}"
tag=$(sed -n 's/^beacon-cli = .*tag = "\([^"]*\)".*/\1/p' Cargo.toml)
target="${CARGO_TARGET_DIR:-target}"
name="lattice-$version-linux-$(uname -m)"
ready="$target/ready/$name"

cargo build --release --locked
cargo install --locked --git https://github.com/Project-Graphite/beacon --tag "$tag" --root "$target/beacon" beacon-hook

rm -rf "$target/ready"
mkdir -p "$ready" dist
cp "$target/release/lattice" "$target/beacon/bin/beacon-hook" LICENSE THIRD-PARTY-NOTICES.txt PRIVACY.md assets/lattice.png scripts/linux/install.sh "$ready"
tar -czf "dist/$name.tar.gz" -C "$target/ready" --owner=0 --group=0 "$name"
echo "dist/$name.tar.gz"
