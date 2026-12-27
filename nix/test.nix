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
      machine = {
        imports = [ common ];
        boot.loader = {
          efi.canTouchEfiVariables = true;
          systemd-boot.bootCounting.enable = true;
          systemd-boot.bootCounting.tries = 2;
        };
        specialisation.other.configuration.environment.etc.other.text = "yes";
      };

      # firmware whose variables nothing may write
      stick = {
        imports = [ common ];
        boot.loader.efi.canTouchEfiVariables = false;
      };
    };

  testScript = ''
    import threading

    def variable(node, name):
        guid = "4a67b082-0a4c-41cf-b6c7-440b29bb8c4f"
        path = f"/sys/firmware/efi/efivars/{name}-{guid}"
        return node.succeed(f"tail -c +5 {path} | tr -d '\\0'").strip()

    # after a restart, QEMU 11.1 can leave a processor of KVM asleep until something asks for
    # its state
    def restarted(node):
        up = threading.Event()

        def wake():
            while not up.wait(2):
                node.send_monitor_command("info registers")

        node.reboot()
        waking = threading.Thread(target=wake)
        waking.start()
        try:
            started_by_surtr(node)
        finally:
            up.set()
            waking.join()

    def started_by_surtr(node):
        node.wait_for_unit("multi-user.target")
        assert variable(node, "LoaderInfo").startswith("surtr ")
        print(node.succeed("bootctl status"))

    for node in (machine, stick):
        node.start(allow_reboot=True)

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
        path = machine.succeed("grep -l '^title.*other' /boot/loader/entries/*.conf").strip()
        # its name without the tries that are left
        other = path.split("/")[-1].removesuffix(".conf").split("+")[0] + ".conf"
        machine.succeed(f"bootctl set-oneshot {other}")
        restarted(machine)
        machine.succeed("test -e /etc/other")
        restarted(machine)
        machine.fail("test -e /etc/other")

    with subtest("without variables, surtr is where firmware looks by itself"):
        started_by_surtr(stick)
        stick.succeed("/run/current-system/bin/switch-to-configuration boot >&2")
        stick.succeed("grep -a 'LoaderInfo: surtr' /boot/EFI/BOOT/BOOTX64.EFI")
        restarted(stick)
  '';
}
