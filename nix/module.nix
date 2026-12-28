# OnerOS DE for NixOS: `services.xserver.desktopManager.oneros.enable = true;`
{
  config,
  lib,
  pkgs,
  ...
}:

let
  cfg = config.services.xserver.desktopManager.oneros;
in
{
  options.services.xserver.desktopManager.oneros = {
    enable = lib.mkEnableOption "OnerOS DE, a lightweight desktop environment";

    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.callPackage ./package.nix { };
      defaultText = lib.literalExpression "pkgs.callPackage ./package.nix { }";
      description = "The package of OnerOS DE to use.";
    };
  };

  config = lib.mkIf cfg.enable {
    services.xserver.enable = lib.mkDefault true;
    services.displayManager.sessionPackages = [ cfg.package ];

    # Without it the lock screen refuses to lock.
    security.pam.services.oneros-lock = { };

    # Mounting drives, and choosing another desktop on the lock screen.
    security.polkit.enable = lib.mkDefault true;
    services.udisks2.enable = lib.mkDefault true;
    services.accounts-daemon.enable = lib.mkDefault true;

    environment.systemPackages = [
      cfg.package
      pkgs.papirus-icon-theme
      pkgs.xterm # the last resort when no terminal is installed
    ];

    fonts.packages = [
      pkgs.roboto
      pkgs.fira-code
    ];
  };
}
