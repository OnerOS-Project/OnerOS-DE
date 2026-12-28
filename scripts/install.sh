#!/usr/bin/env bash
# Builds and installs OnerOS DE on Linux distributions other than NixOS.
# OnerOS-DE-docs/docs/INSTALLATION.md explains it.
set -euo pipefail

usage() {
    cat <<'END'
Usage: scripts/install.sh [OPTIONS]

  --prefix DIR   Install to DIR instead of /usr/local
  --no-build     Use the programs that are already in target/release
  --uninstall    Remove an installation; settings of users stay
  --dry-run      Show what would happen, change nothing
  --yes          Do not ask before the system is changed
  --help         Show this

Run it as an ordinary user. It asks for the password with sudo or doas once
everything is built. With DESTDIR set, it copies to that directory instead and
needs no password.
END
}

say() { printf '%s\n' "$*"; }
fail() {
    printf 'install.sh: %s\n' "$*" >&2
    exit 1
}

built=${BUILT:-target/release}
prefix=/usr/local build=yes action=install dry=no ask=yes
while [ $# -gt 0 ]; do
    case $1 in
    --prefix)
        [ $# -ge 2 ] || fail "--prefix needs a directory"
        prefix=$2
        shift
        ;;
    --prefix=*) prefix=${1#*=} ;;
    --no-build) build=no ;;
    --uninstall) action=uninstall ;;
    --dry-run) dry=yes ;;
    --yes) ask=no ;;
    -h | --help)
        usage
        exit
        ;;
    *)
        usage >&2
        exit 2
        ;;
    esac
    shift
done

cd "$(dirname "${BASH_SOURCE[0]}")/.."
staging=${DESTDIR:-}
xsessions=${XSESSIONS:-/usr/share/xsessions}
service=/etc/pam.d/oneros-lock
mark="# Installed by OnerOS DE. Remove this line to keep the file as it is."

# These end up in files where a space would separate words.
for path in "$prefix" "$xsessions" ${staging:+"$staging"}; do
    [[ $path =~ ^/[A-Za-z0-9._/+-]+$ ]] ||
        fail "$path: give an absolute path of letters, digits and . _ + - only"
done
if [ -z "$staging" ] && [ -e /etc/NIXOS ]; then
    fail "this is NixOS; use scripts/install-nixos.sh"
fi

# What to install where something is missing.
packages() {
    local ID='' ID_LIKE='' word
    # shellcheck disable=SC1091
    [ ! -r /etc/os-release ] || . /etc/os-release
    for word in $ID $ID_LIKE; do
        case $word in
        debian | ubuntu)
            say "sudo apt install build-essential libpam0g-dev fonts-roboto fonts-firacode papirus-icon-theme xterm"
            return
            ;;
        fedora | rhel)
            say "sudo dnf install gcc make pam-devel google-roboto-fonts fira-code-fonts papirus-icon-theme xterm"
            return
            ;;
        arch)
            say "sudo pacman -S --needed base-devel pam ttf-roboto ttf-fira-code papirus-icon-theme xterm"
            return
            ;;
        suse | opensuse)
            say "sudo zypper install gcc make pam-devel google-roboto-fonts fira-code-fonts papirus-icon-theme xterm"
            return
            ;;
        esac
    done
    say "a C compiler, GNU Make and the development files of Linux-PAM, with the package manager"
}

check_tools() {
    local missing=()
    command -v make >/dev/null || missing+=("GNU Make")
    if [ "$build" = yes ]; then
        command -v cargo >/dev/null || missing+=("cargo (https://rustup.rs)")
        if ! command -v cc >/dev/null; then
            missing+=("a C compiler")
        elif ! echo 'int main(void){return 0;}' |
            cc -x c - -lpam -o /dev/null 2>/dev/null; then
            missing+=("libpam for development")
        fi
    fi
    if [ ${#missing[@]} -gt 0 ]; then
        printf 'Missing: %s\n' "${missing[@]}" >&2
        say "Try: $(packages)" >&2
        exit 1
    fi
}

# The rules of the distribution for passwords. Their name differs.
stack() {
    local name
    for name in system-auth common-auth base-auth; do
        if [ -e "/etc/pam.d/$name" ] || [ -e "$staging/etc/pam.d/$name" ]; then
            say "$name"
            return
        fi
    done
}

rules() {
    local name=$1
    say "#%PAM-1.0"
    say "$mark"
    say "auth     include  $name"
    # Only system-auth holds both.
    [ "$name" = system-auth ] || name=${name%-auth}-account
    say "account  include  $name"
}

as_root=()
if [ -z "$staging" ] && [ "$(id -u)" -ne 0 ]; then
    if command -v sudo >/dev/null; then
        as_root=(sudo)
    elif command -v doas >/dev/null; then
        as_root=(doas)
    elif [ "$dry" = no ]; then
        fail "neither sudo nor doas is there; build with cargo build --release --locked, then run this as root with --no-build"
    fi
fi

run() {
    if [ "$dry" = yes ]; then
        say "+ $*"
    else
        "$@"
    fi
}

copy() {
    run "${as_root[@]}" make --no-print-directory "$1" \
        "PREFIX=$prefix" "XSESSIONS=$xsessions" "DESTDIR=$staging" "BUILT=$built"
}

confirm() {
    [ "$ask" = yes ] && [ "$dry" = no ] && [ -z "$staging" ] || return 0
    local answer=''
    read -r -p "$1 [y/N] " answer || true
    case $answer in
    y | Y | yes | t | T | tak) ;;
    *) fail "stopped; nothing was changed" ;;
    esac
}

ours() { [ -f "$staging$service" ] && grep -qxF "$mark" "$staging$service"; }

if [ "$action" = uninstall ]; then
    command -v make >/dev/null || fail "GNU Make is missing"
    confirm "Remove OnerOS DE from $prefix, $xsessions and $service?"
    copy uninstall
    if ours; then
        run "${as_root[@]}" rm -f "$staging$service"
    fi
    say "Removed. Settings stay in ~/.config/oneros, logs in ~/.local/state/oneros/log."
    exit
fi

check_tools
base=$(stack)
if [ -z "$base" ] && [ ! -e "$staging$service" ]; then
    say "Warning: no rules for passwords found in /etc/pam.d. The lock screen will" >&2
    say "refuse to lock until you write $service." >&2
fi

if [ "$build" = yes ]; then
    [ "$(id -u)" -ne 0 ] || say "Warning: building as root; an ordinary user is enough." >&2
    run cargo build --workspace --exclude oneros-nested --locked --release
fi
if [ "$dry" = no ]; then
    [ -x "$built/oneros-session" ] || fail "no programs in $built; leave out --no-build"
fi

confirm "Install OnerOS DE to $prefix, $xsessions and $service?"
copy install
if [ -n "$base" ]; then
    if [ -e "$staging$service" ] && ! ours; then
        say "$service is not from this script and stays as it is."
    elif [ "$dry" = yes ]; then
        say "+ write $staging$service:"
        rules "$base"
    else
        file=$(mktemp)
        trap 'rm -f "$file"' EXIT
        rules "$base" >"$file"
        "${as_root[@]}" install -D -m 644 "$file" "$staging$service"
    fi
fi

[ "$dry" = no ] || exit 0
say "Installed. Log out and choose OnerOS on the login screen."
