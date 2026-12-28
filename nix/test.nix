# Logs in through LightDM, locks the screen and unlocks it with the password.
{
  name = "oneros-login";

  nodes.machine =
    { pkgs, ... }:
    {
      imports = [ ./module.nix ];
      services.xserver.desktopManager.oneros.enable = true;
      services.xserver.displayManager.lightdm.enable = true;
      services.displayManager = {
        defaultSession = "oneros";
        autoLogin = {
          enable = true;
          user = "alice";
        };
      };
      users.users.alice = {
        isNormalUser = true;
        password = "sekret";
      };
      environment.systemPackages = [
        pkgs.xdotool
        pkgs.libnotify
      ];
      virtualisation.memorySize = 1024;
    };

  testScript = ''
    def alice(command):
        env = "DISPLAY=:0 DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$(id -u alice)/bus"
        return f"su alice -c '{env} {command}'"

    def running(name):
        # The kernel keeps 15 characters of a name. One that has ended may still
        # wait for its parent.
        return f"pgrep -u alice -r D,R,S -x {name[:15]}"

    machine.wait_for_unit("display-manager.service")
    for name in ["session", "wm", "wallpaper", "panel", "rescue", "agent"]:
        machine.wait_until_succeeds(running(f"oneros-{name}"), timeout=60)
    machine.wait_until_succeeds(alice("notify-send Witaj w-OnerOS"), timeout=30)
    machine.sleep(2)
    machine.screenshot("desktop")

    with subtest("the lock screen takes only the right password"):
        machine.succeed("test -e /etc/pam.d/oneros-lock")
        machine.succeed(alice("xdotool key super+l"))
        machine.wait_until_succeeds(running("oneros-lock"), timeout=20)
        machine.sleep(2)
        machine.send_chars("zle\n")
        machine.sleep(5)
        machine.screenshot("refused")
        machine.succeed(running("oneros-lock"))
        machine.send_chars("sekret\n")
        machine.wait_until_fails(running("oneros-lock"), timeout=20)

    with subtest("nothing was restarted, and logging out ends the session"):
        logs = "/home/alice/.local/state/oneros/log"
        print(machine.succeed(f"tail -n 20 {logs}/*.log"))
        machine.fail(f"grep restarting {logs}/oneros-session.log")
        machine.succeed("pkill -TERM -u alice -x oneros-session")
        machine.wait_until_fails(running("oneros-wm"), timeout=20)
  '';
}
