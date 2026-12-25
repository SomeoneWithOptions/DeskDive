#!/bin/sh
# Install a local build setgid `input`, so that only DeskDive can read
# /dev/input/event* and your user stays out of the input group.
set -eu

usage() {
    cat <<'EOF'
usage: scripts/install-omarchy.sh [--binary PATH] [--yes]
       scripts/install-omarchy.sh --uninstall [--yes]

Builds DeskDive with Wayland support, or takes the binary at PATH, and installs
it as /usr/local/bin/deskdive (root:input, mode 2755). Shows every change and
asks before calling sudo. --yes skips the question.
EOF
}

fail() {
    printf 'DeskDive: %s\n' "$1" >&2
    exit 1
}

dir=/usr/local/bin
target=$dir/deskdive
binary=
uninstall=0
yes=0
while [ $# -gt 0 ]; do
    case "$1" in
        --binary)
            [ $# -ge 2 ] || fail '--binary needs a path.'
            binary=$2
            shift
            ;;
        --uninstall) uninstall=1 ;;
        --yes) yes=1 ;;
        -h|--help) usage; exit 0 ;;
        *) usage >&2; exit 2 ;;
    esac
    shift
done

[ "$(uname -s)" = Linux ] || fail 'This installer supports Linux only.'
[ "$(id -u)" != 0 ] || fail 'Run as your normal user. The script calls sudo itself.'

confirm() {
    [ "$yes" = 0 ] || return 0
    printf 'Continue? [y/N] '
    read -r answer || answer=
    case "$answer" in
        y|Y|yes) ;;
        *) fail 'Cancelled. Nothing was changed.' ;;
    esac
}

present() { [ -e "$target" ] || [ -L "$target" ]; }

# Never replace or remove a file that this script did not install.
ours() {
    [ ! -L "$target" ] && [ -f "$target" ] &&
        [ "$(stat -c '%U:%G %a' "$target")" = 'root:input 2755' ]
}

if [ "$uninstall" = 1 ]; then
    if ! present; then
        printf '%s is not installed. Nothing to do.\n' "$target"
        exit 0
    fi
    ours || fail "$target was not installed by this script. Remove it yourself."
    printf 'This will run:\n  sudo rm -- %s\n' "$target"
    printf 'Your settings in ~/.config/deskdive stay.\n'
    confirm
    sudo rm -- "$target"
    printf 'Removed %s\n' "$target"
    exit 0
fi

getent group input >/dev/null || fail 'This system has no input group.'
! present || ours || fail "$target exists and was not installed by this script."
[ "$(stat -c '%U' "$dir")" = root ] || fail "$dir is not owned by root."
# Another user of the directory could replace the binary.
[ -z "$(find "$dir" -maxdepth 0 -perm /022)" ] || fail "$dir is writable by others."
case ",$(findmnt -no OPTIONS -T "$dir")," in
    *,nosuid,*) fail "$dir is mounted nosuid, which disables setgid." ;;
esac

if [ -z "$binary" ]; then
    repo=$(CDPATH='' cd "$(dirname "$0")/.." && pwd)
    printf 'Building DeskDive with Wayland support.\n'
    (cd "$repo" && cargo build --release --locked --features wayland)
    binary=${CARGO_TARGET_DIR:-$repo/target}/release/deskdive
fi
[ -f "$binary" ] || fail "$binary does not exist."
binary=$(realpath -- "$binary")
version=$("$binary" --version) || fail "$binary does not run."

printf '\n%s\n  from    %s\n  sha256  %s\n\n' "$version" "$binary" \
    "$(sha256sum <"$binary" | cut -d' ' -f1)"
if present; then
    printf 'This replaces the installed %s.\n' "$target"
fi
printf 'This will run:\n  sudo install -o root -g input -m 2755 -- %s %s\n' "$binary" "$target"
printf 'DeskDive will be able to read all keyboards and mice. Other apps will not.\n'
confirm
sudo install -o root -g input -m 2755 -- "$binary" "$target"
ours || fail "$target does not have the expected owner and mode."

printf 'Installed %s\n' "$target"
found=$(command -v deskdive || true)
[ "$found" = "$target" ] ||
    printf 'Note: "deskdive" in this shell runs %s. Use the full path.\n' "${found:-nothing}"
printf 'Next step: set wayland_monitor = true under [control], then run %s doctor\n' "$target"
