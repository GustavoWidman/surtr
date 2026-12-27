# NixOS on a machine that surtr starts, as someone who installs it gets it.
{ self }:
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

  helpers = ''
    import threading

    def variable(node, name, guid="4a67b082-0a4c-41cf-b6c7-440b29bb8c4f"):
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
  '';
in
{
  nixos = {
    name = "surtr";

    nodes = {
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

    testScript = helpers + ''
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
  };

  nixos-secure-boot = {
    name = "surtr-secure-boot";

    nodes.machine =
      { config, pkgs, ... }:
      {
        imports = [ common ];
        boot.loader.efi.canTouchEfiVariables = true;
        environment.systemPackages = [ pkgs.sbctl ];
        # the keys are made on the machine, so the first system can't be a signed one
        specialisation.signed.configuration.boot.loader = {
          surtr.secureBoot.enable = true;
          systemd-boot = {
            extraFiles."EFI/extra.efi" =
              "${config.system.build.kernel}/${config.system.boot.loader.kernelFile}";
            extraEntries."extra.conf" = "title extra\nlinux /EFI/extra.efi\n";
          };
        };
      };

    testScript =
      { nodes, ... }:
      let
        inherit (nodes.machine.system) build boot;
        store = name: file: "/boot/EFI/nixos/$(basename ${name})-${file}.efi";
        initrd = store build.initialRamdisk nodes.machine.system.boot.loader.initrdFile;
      in
      helpers
      + ''
        def install():
            return machine.succeed(f"{signed}/bin/switch-to-configuration boot 2>&1")

        # which entry started, and those that surtr had to pass over with the reasons
        def report():
            text = variable(machine, "SurtrReport", "29643a5a-0699-403d-9462-1faa6d78862d")
            print(text)
            return text

        machine.start(allow_reboot=True)
        started_by_surtr(machine)
        signed = machine.succeed("readlink -f /run/current-system/specialisation/signed").strip()

        with subtest("NixOS starts with Secure Boot"):
            machine.succeed("sbctl create-keys")
            machine.succeed("sbctl enroll-keys --yes-this-might-brick-my-machine")
            print(install())
            restarted(machine)
            machine.succeed("bootctl status | grep 'Secure Boot: enabled (user)'")
            assert machine.succeed("readlink -f /run/current-system").strip() == signed
            assert "skipped" not in report()

        with subtest("installing once more changes nothing"):
            # NixOS copies the files of extraFiles anew, so they get a new signature
            names = "-type f ! -name random-seed ! -name extra.efi"
            sums = f"find /boot {names} -exec sha256sum {{}} + | sort"
            before = machine.succeed(sums)
            print(install())
            assert machine.succeed(sums) == before

        with subtest("the firmware falls back to surtr as well"):
            # a signature has the time in it, so the two files can differ in that
            copies = ["/boot/EFI/BOOT/BOOTX64.EFI", "/boot/EFI/surtr/surtrx64.efi"]
            for copy in copies:
                machine.succeed(f"sbctl verify --json {copy} | grep '\"is_signed\": 1'")
            seals = [machine.succeed(f"grep -ao 'surtr seal: [0-9a-f]*' {copy}") for copy in copies]
            assert seals[0] == seals[1], seals

        with subtest("a kernel without a signature doesn't start"):
            machine.succeed("cp ${build.kernel}/${boot.loader.kernelFile} /boot/EFI/extra.efi")
            machine.succeed("bootctl set-oneshot extra.conf")
            restarted(machine)
            assert "skipped=extra.conf Secure Boot knows no signature of" in report()

        with subtest("an entry with another command line doesn't start"):
            entry = variable(machine, "LoaderEntrySelected")
            machine.succeed(f"sed -i 's/^options /&evil /' /boot/loader/entries/{entry}")
            restarted(machine)
            machine.fail("grep evil /proc/cmdline")
            assert f"skipped={entry} " in report()

        with subtest("an installation signs nothing that isn't from NixOS"):
            machine.succeed("echo evil >> ${initrd}")
            machine.succeed("cp /boot/EFI/extra.efi /boot/evil.efi")
            machine.succeed("echo linux /evil.efi > /boot/loader/entries/evil.conf")
            assert "evil.conf is not from NixOS" in install()
            machine.succeed("cmp ${initrd} ${build.initialRamdisk}/${boot.loader.initrdFile}")
            machine.fail("grep -r evil /boot/EFI/surtr")
            machine.fail("sbctl verify --json /boot/evil.efi | grep '\"is_signed\": 1'")
            restarted(machine)
            assert machine.succeed("readlink -f /run/current-system").strip() == signed
      '';
  };
}
