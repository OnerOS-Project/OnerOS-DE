#!/usr/bin/env bash
# Builds OnerOS DE and helps to add it to the configuration of NixOS.
# docs/specs/INSTALLATION.md explains it.
set -euo pipefail

usage() {
    cat <<'END'
Usage: scripts/install-nixos.sh [OPTIONS]

  (none)      Build the package and show what to add to the configuration
  --write     Also write oneros.nix beside configuration.nix
  --switch    Then run nixos-rebuild switch
  --dry-run   Show what would happen, change nothing
  --help      Show this

It never edits existing files: you add the import yourself. NIXOS_DIR names the
directory of the configuration if it is not /etc/nixos.
END
}

say() { printf "%s\n" "$@"; }
fail() {
    printf 'install-nixos.sh: %s\n' "$*" >&2
    exit 1
}

write=no switch=no dry=no
for word in "$@"; do
    case $word in
    --write) write=yes ;;
    --switch) switch=yes ;;
    --dry-run) dry=yes ;;
    -h | --help)
        usage
        exit
        ;;
    *)
        usage >&2
        exit 2
        ;;
    esac
done

[ -e /etc/NIXOS ] || fail "this is not NixOS; use scripts/install.sh"
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
[[ $root =~ ^/[A-Za-z0-9._/+-]+$ ]] || fail "$root: move the project to a path without spaces"
directory=${NIXOS_DIR:-/etc/nixos}
file=$directory/oneros.nix

run() {
    if [ "$dry" = yes ]; then
        say "+ $*"
    else
        "$@"
    fi
}

as_root() {
    if [ "$(id -u)" -eq 0 ]; then "$@"; else sudo "$@"; fi
}

# git+file leaves out build output, which a plain path would copy to the store.
flake=git+file://$root
run nix --extra-experimental-features 'nix-command flakes' build --no-link "$flake"

if [ -e "$directory/flake.nix" ]; then
    cat <<END

Your configuration is a flake. Add to $directory/flake.nix:

  inputs.oneros.url = "$flake";

and to the modules of your system, with \`oneros\` among the arguments of outputs:

  oneros.nixosModules.default
  { services.xserver.desktopManager.oneros.enable = true; }

After an update of this project: nix flake update oneros
END
    [ "$write" = no ] || fail "--write is only for a configuration without a flake"
else
    module="# Written by scripts/install-nixos.sh of OnerOS DE. The project must stay there.
{
  imports = [ $root/nix/module.nix ];
  services.xserver.desktopManager.oneros.enable = true;
}"
    if [ "$write" = no ]; then
        say "" "Put this into $file, or run this script with --write:" "" "$module"
    elif [ "$dry" = yes ]; then
        say "+ write $file:" "$module"
    elif [ -e "$file" ] && ! printf '%s\n' "$module" | cmp -s - "$file"; then
        fail "$file is there with other contents; it stays as it is"
    elif [ ! -e "$file" ]; then
        printf '%s\n' "$module" | as_root tee "$file" >/dev/null
        say "Wrote $file."
    fi
    if ! grep -qs 'oneros\.nix' "$directory/configuration.nix"; then
        say "" "Add ./oneros.nix to the imports in $directory/configuration.nix."
        [ "$switch" = no ] || [ "$dry" = yes ] || fail "not switching before that is done"
    fi
fi

if [ "$switch" = yes ]; then
    if [ "$dry" = yes ]; then
        say "+ nixos-rebuild switch"
    else
        as_root nixos-rebuild switch
        say "Done. Restart the computer, then choose OnerOS on the login screen." \
            "NixOS leaves a running login screen alone, so until then it may offer" \
            "OnerOS but fail to start it."
    fi
else
    say "" "Then run: sudo nixos-rebuild switch" "and restart the computer before choosing OnerOS."
fi
