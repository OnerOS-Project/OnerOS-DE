{
  description = "OnerOS DE, a lightweight desktop environment";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";

  outputs =
    { nixpkgs, ... }:
    let
      inherit (nixpkgs) lib;
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];

      # Everyday tools. rustup installs the version pinned in rust-toolchain.toml.
      tools =
        pkgs: with pkgs; [
          rustup
          gnumake
          pkg-config
          cargo-deny
          gdb
          valgrind
          perf
          strace
          python3
          # Nested session
          dbus
          xorg-server
          xprop
          xterm
          resvg # make wallpapers
          papirus-icon-theme # icons for GTK, Qt and the shell in `make run`
          # Prototypes
          foot
          libxkbcommon
          pixman
          fontconfig
          linux-pam # oneros-lock links against libpam
        ];

      # Opt-in: `nix develop .#arm64` and so on. Each adds a C cross toolchain.
      crossTargets = {
        x86 = {
          triple = "i686-unknown-linux-gnu";
          cross = "gnu32";
          runner = null; # x86_64 hosts run it directly
        };
        arm64 = {
          triple = "aarch64-unknown-linux-gnu";
          cross = "aarch64-multiplatform";
          runner = "qemu-aarch64";
        };
        armhf = {
          triple = "armv7-unknown-linux-gnueabihf";
          cross = "armv7l-hf-multiplatform";
          runner = "qemu-arm";
        };
      };

      # The fonts of the project. Programs that ask for the default font, or for
      # one of GNOME that is missing here, get that of the shell.
      fonts =
        pkgs:
        let
          families = [
            "sans"
            "sans-serif"
            "system-ui"
            "Adwaita Sans"
            "Cantarell"
          ];
          prefer = family: font: ''
            <match target="pattern">
              <test name="family"><string>${family}</string></test>
              <edit name="family" mode="prepend" binding="strong"><string>${font}</string></edit>
            </match>
          '';
        in
        pkgs.writeText "fonts.conf" ''
          <?xml version="1.0"?>
          <!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd">
          <fontconfig>
            ${lib.concatMapStrings (family: prefer family "Roboto") families}
            ${prefer "Adwaita Mono" "Fira Code"}
            <include>${
              pkgs.makeFontsConf {
                fontDirectories = with pkgs; [
                  roboto
                  fira-code
                  dejavu_fonts
                ];
              }
            }</include>
          </fontconfig>
        '';

      crossShell =
        pkgs:
        {
          triple,
          cross,
          runner,
        }:
        let
          cc = pkgs.pkgsCross.${cross}.stdenv.cc;
          compiler = "${cc}/bin/${cc.targetPrefix}cc";
          lower = lib.replaceStrings [ "-" ] [ "_" ] triple;
          upper = lib.toUpper lower;
        in
        pkgs.mkShell (
          {
            packages = tools pkgs ++ lib.optional (runner != null) pkgs.qemu-user;
            # For the target, unlike the tools.
            "CARGO_TARGET_${upper}_RUSTFLAGS" = "-L ${lib.getLib pkgs.pkgsCross.${cross}.linux-pam}/lib";
            "CARGO_TARGET_${upper}_LINKER" = compiler;
            "CC_${lower}" = compiler;
          }
          // lib.optionalAttrs (runner != null) {
            "CARGO_TARGET_${upper}_RUNNER" = runner;
          }
        );
    in
    {
      packages = lib.genAttrs systems (system: {
        default = nixpkgs.legacyPackages.${system}.callPackage ./nix/package.nix { };
      });

      nixosModules.default = ./nix/module.nix;

      checks = lib.genAttrs systems (system: {
        login = nixpkgs.legacyPackages.${system}.testers.runNixOSTest ./nix/test.nix;
      });

      devShells = lib.genAttrs systems (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
        in
        {
          default = pkgs.mkShell {
            packages = tools pkgs;
            # Widget style for Qt 6 applications in `make run`. Not set as
            # QT_PLUGIN_PATH, which would affect every program in this shell.
            ONEROS_QT_PLUGINS = "${pkgs.kdePackages.breeze}/lib/qt-6/plugins";
            # The same fonts for everyone, whatever the host has installed.
            FONTCONFIG_FILE = fonts pkgs;
          };
        }
        // lib.optionalAttrs (system == "x86_64-linux") (
          lib.mapAttrs (_: crossShell pkgs) crossTargets
        )
      );
    };
}
