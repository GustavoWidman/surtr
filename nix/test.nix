# NixOS on a machine that surtr starts, as someone who installs it gets it.
{ self }:
{
  name = "surtr";

  nodes =
    let
      common =
        { lib, pkgs, ... }:
        {
          imports = [ self.nixosModules.default ];
          virtualisation = {
            useBootLoader = true;
            useEFIBoot = true;
            # these tests are about what is on the disk
            mountHostNixStore = true;
          };
          boot.loader = {
            surtr.enable = true;
            timeout = lib.mkDefault 0;
          };
          environment.systemPackages = [ pkgs.efibootmgr ];
          system.switch.enable = true;
        };
    in
    {
      machine =
        { lib, ... }:
        {
          imports = [ common ];
          boot.loader = {
            efi.canTouchEfiVariables = true;
            systemd-boot.bootCounting.enable = true;
            systemd-boot.bootCounting.tries = 2;
          };
          specialisation = {
            other.configuration.environment.etc.other.text = "yes";
            broken.configuration.boot = {
              kernelParams = [ "init=/missing" ];
              loader.systemd-boot.sortKey = lib.mkForce "a-broken";
            };
          };
        };

      # firmware whose variables nothing may write
      stick = {
        imports = [ common ];
        boot.loader.efi.canTouchEfiVariables = false;
      };
    };

  testScript = ''
    def variable(node, name):
        guid = "4a67b082-0a4c-41cf-b6c7-440b29bb8c4f"
        path = f"/sys/firmware/efi/efivars/{name}-{guid}"
        return node.succeed(f"tail -c +5 {path} | tr -d '\\0'").strip()

    def started_by_surtr(node):
        node.wait_for_unit("multi-user.target")
        assert variable(node, "LoaderInfo").startswith("surtr ")
        print(node.succeed("bootctl status"))

    start_all()

    with subtest("surtr starts NixOS, and systemd knows it"):
        started_by_surtr(machine)
        machine.succeed("bootctl status | grep -E 'Product: surtr'")
        machine.succeed("systemd-analyze | grep '(loader)'")
        # what systemd-boot would have left as well
        machine.succeed("test -s /boot/loader/random-seed")
        machine.succeed("journalctl -k | grep -i 'random: crng init done'")

    with subtest("a boot that works stops the count of its tries"):
        machine.wait_for_unit("boot-complete.target")
        machine.wait_until_succeeds("systemctl is-active systemd-bless-boot.service")
        entry = variable(machine, "LoaderEntrySelected")
        machine.succeed(f"test -e /boot/loader/entries/{entry}")

    with subtest("the firmware starts surtr first, and systemd-boot after it"):
        print(machine.succeed("efibootmgr -v"))
        order = machine.succeed("efibootmgr | sed -n 's/^BootOrder: //p'").strip().split(",")
        names = [machine.succeed(f"efibootmgr | grep '^Boot{number}'") for number in order]
        assert "surtr" in names[0], names
        assert any("Linux Boot Manager" in name for name in names[1:]), names

    with subtest("installing once more changes nothing"):
        before = machine.succeed("efibootmgr")
        machine.succeed("/run/current-system/bin/switch-to-configuration boot >&2")
        assert machine.succeed("efibootmgr") == before

    with subtest("an entry is asked for once"):
        ids = machine.succeed("bootctl list --json=short | tr '{' '\\n' | grep -o '\"id\":\"[^\"]*'")
        other = next(line.split('"')[-1] for line in ids.splitlines() if "other" in line)
        machine.succeed(f"bootctl set-oneshot '{other}'")
        machine.reboot()
        started_by_surtr(machine)
        machine.succeed("test -e /etc/other")
        machine.reboot()
        started_by_surtr(machine)
        machine.fail("test -e /etc/other")

    with subtest("without variables, surtr is where firmware looks by itself"):
        started_by_surtr(stick)
        stick.succeed("/run/current-system/bin/switch-to-configuration boot >&2")
        stick.succeed("grep -a 'LoaderInfo: surtr' /boot/EFI/BOOT/BOOTX64.EFI")
        stick.reboot()
        started_by_surtr(stick)
  '';
}
