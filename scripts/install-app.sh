#!/bin/sh
# Install the locally built, native LiveWall GUI into the current user's app menu.
set -eu

die() {
    printf 'LiveWall: %s\n' "$*" >&2
    exit 1
}

usage() {
    printf 'Usage: %s [path-to-built-livewall | --uninstall]\n' "$0"
}

[ "$#" -le 1 ] || { usage >&2; exit 2; }
case "${1:-}" in
    -h|--help) usage; exit 0 ;;
    --uninstall|'') ;;
    -*) usage >&2; exit 2 ;;
esac

[ "$(id -u)" -ne 0 ] || die 'Run this as your normal user, without sudo.'
root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd -P)
data=${XDG_DATA_HOME:-"${HOME:?Set HOME}/.local/share"}
case "$data" in
    /*) ;;
    *) die 'XDG_DATA_HOME must be an absolute path.' ;;
esac
# The Desktop Entry specification excludes "=" from executable names.
# Avoid field-code expansion and reject control bytes before writing a launcher.
case "$data" in
    *'='*|*'%'*) die 'Use an XDG_DATA_HOME path without = or % for the app launcher.' ;;
esac
case "$data" in
    *'
'*) die 'XDG_DATA_HOME must not contain control characters.' ;;
esac
if printf '%s' "$data" | LC_ALL=C grep -q '[[:cntrl:]]'; then
    die 'XDG_DATA_HOME must not contain control characters.'
fi

id=io.github.nicetrykiddo.LiveWall
livewall_data="$data/livewall"
app_dir="$livewall_data/bin"
sample_dir="$livewall_data/sample"
application_dir="$data/applications"
icon_dir="$data/icons/hicolor/scalable/apps"
binary="$app_dir/livewall"
launcher="$application_dir/$id.desktop"
icon="$icon_dir/$id.svg"
sample="$sample_dir/asterline.mp4"

if [ "${1:-}" = --uninstall ]; then
    rm -f -- "$binary" "$launcher" "$icon" "$sample"
    printf 'Removed the LiveWall app-menu files for this user.\n'
    exit 0
fi

source=${1:-"${CARGO_TARGET_DIR:-"$root/target"}/release/livewall"}
[ -f "$source" ] && [ -x "$source" ] ||
    die 'No executable build found. Run cargo build --release --locked, or pass the built binary path.'
for path in "$binary" "$launcher" "$icon" "$sample"; do
    [ ! -L "$path" ] || die "Will not replace a symlink: $path"
done

install -d -- "$app_dir" "$application_dir" "$icon_dir" "$sample_dir"
temp=$(mktemp "$application_dir/.livewall-XXXXXXXX.desktop")
trap 'rm -f -- "$temp"' EXIT
trap 'exit 1' HUP INT TERM

# Desktop Entry string escapes are processed before the argument quotes.
# Escape reserved characters for both passes; do not invoke a shell from Exec.
exec_arg=$(printf '%s' "$binary" | sed 's/[\\"\`$]/\\&/g; s/\\/\\\\/g')
try_exec=$(printf '%s' "$binary" | sed 's/\\/\\\\/g')
while IFS= read -r line; do
    case "$line" in
        Exec=*) printf 'Exec="%s" gui\n' "$exec_arg" ;;
        TryExec=*) printf 'TryExec=%s\n' "$try_exec" ;;
        *) printf '%s\n' "$line" ;;
    esac
done < "$root/packaging/$id.desktop" > "$temp"
work_dir=$(printf '%s' "$livewall_data" | sed 's/\\/\\\\/g')
printf 'Path=%s\n' "$work_dir" >> "$temp"
if command -v desktop-file-validate >/dev/null 2>&1; then
    desktop-file-validate "$temp"
fi

install -m 0755 -- "$source" "$binary"
install -m 0644 -- "$root/packaging/$id.svg" "$icon"
install -m 0644 -- "$root/sample/asterline.mp4" "$sample"
chmod 0644 "$temp"
mv -f -- "$temp" "$launcher"
printf 'LiveWall is installed. Open LiveWall in your application menu.\n'
