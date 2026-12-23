#!/bin/sh
set -eu

folder="${HOME}/.local/lib/lattice"
remove=
for given in "$@"; do
    case "$given" in
        --remove) remove=1 ;;
        -*) echo "Use: sh install.sh [--remove] [folder]" >&2; exit 2 ;;
        *) folder="$given" ;;
    esac
done
case "$folder" in
    /*) ;;
    *) folder="$(pwd)/$folder" ;;
esac

data="${XDG_DATA_HOME:-$HOME/.local/share}"
command="$HOME/.local/bin/lattice"
entry="$data/applications/lattice.desktop"
picture="$data/icons/hicolor/256x256/apps/lattice.png"
start="${XDG_CONFIG_HOME:-$HOME/.config}/autostart/lattice.desktop"

if [ -n "$remove" ]; then
    if [ -x "$folder/lattice" ]; then
        "$folder/lattice" --disconnect-agents || echo "Some agents may still be connected." >&2
    fi
    if [ "$(readlink "$command" 2>/dev/null)" = "$folder/lattice" ]; then
        rm -f "$command"
    fi
    rm -f "$entry" "$picture" "$start" "$folder"/lattice "$folder"/lattice.* "$folder"/beacon-hook "$folder"/beacon-hook.*
    rm -f "$folder/LICENSE" "$folder/THIRD-PARTY-NOTICES.txt" "$folder/PRIVACY.md" "$folder/install.sh"
    rmdir "$folder" 2>/dev/null || true
    echo "Lattice is removed. Your settings stay in $data/lattice until you delete them."
    exit 0
fi

here=$(cd "$(dirname "$0")" && pwd)
if missing=$(ldd "$here/lattice" | grep 'not found'); then
    echo "Lattice needs libraries that are not installed:" >&2
    echo "$missing" >&2
    echo "On Debian and Ubuntu: sudo apt install libwebkit2gtk-4.1-0 libxkbcommon-x11-0" >&2
    echo "On Fedora: sudo dnf install webkit2gtk4.1 libxkbcommon-x11" >&2
    echo "On Arch: sudo pacman -S webkit2gtk-4.1 libxkbcommon-x11" >&2
    exit 1
fi

mkdir -p "$folder" "$(dirname "$command")" "$(dirname "$entry")" "$(dirname "$picture")"
for file in lattice beacon-hook LICENSE THIRD-PARTY-NOTICES.txt PRIVACY.md install.sh; do
    cp "$here/$file" "$folder/$file.new"
    mv -f "$folder/$file.new" "$folder/$file"
done
ln -sf "$folder/lattice" "$command"
cp "$here/lattice.png" "$picture"
quoted=$(printf '%s' "$folder/lattice" | sed 's/[\\"$`]/\\\\&/g; s/%/%%/g')
cat > "$entry" <<END
[Desktop Entry]
Type=Application
Name=Lattice
Comment=Agents, terminals, folders, the web and Strata in one window
Exec="$quoted"
Icon=lattice
Terminal=false
Categories=Development;
StartupWMClass=ProjectGraphite.Lattice
END
echo "Lattice is installed in $folder. Start it from your applications or with: lattice"
case ":$PATH:" in
    *":$HOME/.local/bin:"*) ;;
    *) echo "$HOME/.local/bin is not on your PATH, so the command works after you add it." ;;
esac
