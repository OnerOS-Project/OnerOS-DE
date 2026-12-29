# Installation

OnerOS DE runs on X11 and is started by the login screen. It is an early version: keep another desktop installed to fall back to. To look at it without installing anything, use `make run` ([DEVELOPMENT.md](DEVELOPMENT.md)).

OnerOS DE is under the GPL, version 3 only. There are no ready packages. Whoever passes on builds must offer the source with them and add the licence texts of the Rust crates inside, which the build does not collect yet.

## What has been tried

| Way | Tried |
|---|---|
| `scripts/install.sh` | Copying, repeating and removing in a temporary directory, and starting the installed session nested, on x86_64 (`make test-install`). **Not** on a real Debian, Fedora, Arch or openSUSE; the package names below have not been checked there |
| NixOS module | In a virtual machine with `nixos-26.11` on x86_64 (`make test-nixos`): login through LightDM, a notification, locking, a wrong and the right password, logging out. Without a flake it was only evaluated, not built into a system |
| Real hardware | Not yet |

## Requirements

| Needed | For |
|---|---|
| X server and a login screen such as LightDM | Starting the session |
| Rust 1.99 or newer, a C compiler, GNU Make | Building |
| Linux-PAM and its development files | The lock screen |
| D-Bus | Notifications, icons of programs, passwords for polkit, the player, sleep |

Useful, and looked for when needed: Roboto and Fira Code (fonts), Papirus (icons), a terminal such as `xterm`, PipeWire with `pipewire-pulse` or PulseAudio (sound), NetworkManager with `nmcli` (networks), BlueZ (Bluetooth), `rfkill`, `udisks2` (drives), `polkit`, `systemd` (sleep and shutting down), AccountsService (choosing another desktop on the lock screen).

## Linux other than NixOS

1. Install what building needs. `scripts/install.sh` names the packages if something is missing:

   ```sh
   # Debian, Ubuntu
   sudo apt install build-essential libpam0g-dev fonts-roboto fonts-firacode papirus-icon-theme xterm
   # Fedora
   sudo dnf install gcc make pam-devel google-roboto-fonts fira-code-fonts papirus-icon-theme xterm
   # Arch
   sudo pacman -S --needed base-devel pam ttf-roboto ttf-fira-code papirus-icon-theme xterm
   # openSUSE
   sudo zypper install gcc make pam-devel google-roboto-fonts fira-code-fonts papirus-icon-theme xterm
   ```

   Distributions often have an older Rust. [rustup](https://rustup.rs) reads the right version from `rust-toolchain.toml`.

2. See what would happen, then install, as an ordinary user:

   ```sh
   scripts/install.sh --dry-run
   scripts/install.sh
   ```

   It builds first, then asks before it changes the system and uses `sudo` or `doas` only for copying.

3. Log out and choose **OnerOS** on the login screen.

| Installed | Contents |
|---|---|
| `/usr/local/bin/oneros-*` | Programs, and `oneros-start`, which the login screen runs. They must stay in one directory |
| `/usr/local/share/oneros` | `session.conf` ([SESSION.md](SESSION.md)) and wallpapers |
| `/usr/share/xsessions/oneros.desktop` | Entry for the login screen, always there because most look nowhere else |
| `/etc/pam.d/oneros-lock` | Rules for passwords on the lock screen, those of the distribution. A file that is not from the script stays as it is |

`--prefix DIR` chooses another place than `/usr/local`; `XSESSIONS` in the environment another one for the entry. Run the script again to update.

To remove it, with the same `--prefix` as before: `scripts/install.sh --uninstall`. Settings in `~/.config/oneros` and logs in `~/.local/state/oneros` stay.

For packages: `cargo build --release --locked`, then `make install DESTDIR=… PREFIX=/usr`. The PAM file is not part of that and must come from the package.

## NixOS

The package needs Rust 1.99, which is in `nixos-26.11`. `scripts/install-nixos.sh` builds it and shows what to add; it never edits a file that exists.

### Configuration without a flake

```sh
scripts/install-nixos.sh --write      # writes /etc/nixos/oneros.nix
```

Add `./oneros.nix` to `imports` in `/etc/nixos/configuration.nix`, then:

```sh
sudo nixos-rebuild switch             # or: scripts/install-nixos.sh --switch
```

The written file names the directory of this project, which must stay where it is.

### Configuration as a flake

```nix
{
  inputs.oneros.url = "git+file:///path/to/de";

  outputs = { nixpkgs, oneros, ... }: {
    nixosConfigurations.computer = nixpkgs.lib.nixosSystem {
      modules = [
        ./configuration.nix
        oneros.nixosModules.default
        { services.xserver.desktopManager.oneros.enable = true; }
      ];
    };
  };
}
```

Use `git+file`, not a plain path, which would copy gigabytes of build output into the store. After an update of the project: `nix flake update oneros`.

The module adds the session to the login screen, the PAM service `oneros-lock`, the fonts, Papirus and `xterm`, and turns on polkit, udisks2 and AccountsService unless you decide otherwise. It does not choose a login screen.

Restart the computer after the first `nixos-rebuild switch`. NixOS does not restart a running login screen, and LightDM reads its list of sessions only when it starts.

To go back, set `enable = false` or remove the import and switch again; an earlier generation can also be chosen when the computer starts.

## If something goes wrong

- **The entry is missing:** the login screen may look in another directory, or it offers Wayland sessions only.
- **"Failed to start session" on NixOS:** LightDM has been running since before the installation. Its greeter shows OnerOS, but LightDM itself still looks for sessions in the old directory. Restart the computer.
- **Back to the login screen at once, or a black screen:** choose another desktop there. The messages are in `~/.local/state/oneros/log/oneros-session.log`; in the session itself "Dzienniki" shows them.
- **"Brak pliku /etc/pam.d/oneros-lock":** the rules for passwords are missing. The screen is not locked then, because nobody could unlock it.
- **The screen stays locked:** switch to a text console with Ctrl+Alt+F3, log in and run `loginctl terminate-session` with the number that `loginctl` shows. Unsaved work is lost.
- **The shell hangs:** Ctrl+Alt+Shift+End.

## Known gaps

Programs in `~/.config/autostart` are not started. The panel shows icons of programs that use StatusNotifier; old ones that know only the former protocol (XEmbed) do not appear. Installing neither changes the default desktop of anyone nor removes another one.
