#!/usr/bin/env bash
set -euo pipefail

project_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
data_home=${XDG_DATA_HOME:-"$HOME/.local/share"}
app_dir="$data_home/music_scroller"
applications_dir="$data_home/applications"
desktop_file="$applications_dir/music_scroller.desktop"

if ! command -v cargo >/dev/null 2>&1; then
    echo "Rust and Cargo are required to install Music Scroller." >&2
    exit 1
fi

echo "Building Music Scroller..."
cargo build --release --manifest-path "$project_dir/Cargo.toml"

mkdir -p "$app_dir" "$applications_dir"
install -m 755 "$project_dir/target/release/music_scroller" "$app_dir/music_scroller"

# Seed the app's writable song library without overwriting an existing install.
mkdir -p "$app_dir/songs"
if [[ -d "$project_dir/songs" ]]; then
    cp -an "$project_dir/songs/." "$app_dir/songs/"
fi

cat > "$desktop_file" <<EOF
[Desktop Entry]
Version=1.0
Type=Application
Name=Music Scroller
GenericName=Music & Chord Scroller
Comment=GTK4 music and chord scroller with audio playback and metronome
Exec="$app_dir/music_scroller"
Path=$app_dir
Icon=applications-multimedia
Terminal=false
Categories=AudioVideo;Audio;Player;
Keywords=music;chords;scroller;player;
StartupNotify=true
StartupWMClass=com.mike.musicscroller
EOF

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$applications_dir" || true
fi

echo "Installed Music Scroller. It should now appear in your application menu."
echo "Launcher: $desktop_file"
