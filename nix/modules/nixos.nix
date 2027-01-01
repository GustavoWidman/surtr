{ self }:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.boot.loader.surtr;
  inherit (config.boot.loader) efi;
  inherit (pkgs.stdenv.hostPlatform) system;
  # made of the machine's own packages, which the system has already
  install = pkgs.callPackage ../install.nix {
    surtr = cfg.package;
    secureBoot = cfg.secureBoot.enable;
  };
  yes = value: if value then "yes" else "no";
  settings = pkgs.writeText "surtr.conf" ''
    background ${cfg.background}
    sword ${yes cfg.sword}
    animation ${yes cfg.animation}
  '';
in
{
  options.boot.loader.surtr = {
    enable = lib.mkEnableOption ''
      surtr, a UEFI bootloader. NixOS writes its entries as it does for systemd-boot, whose
      options also set the timeout, the editor and everything else that both have. systemd-boot
      stays installed, and the firmware starts it if surtr is gone'';

    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${system}.default;
      defaultText = lib.literalExpression "surtr.packages.\${system}.default";
      description = "The package with surtr's EFI programs in `share/surtr`.";
    };

    background = lib.mkOption {
      type = lib.types.strMatching "#[0-9a-fA-F]{6}";
      default = "#000000";
      example = "#1e1e2e";
      description = ''
        The color behind the menu. On a light one the text is dark, and there is no sword.
      '';
    };

    sword = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = ''
        Whether there is a burning sword beside the menu. The menu is in the middle of the
        screen without it.
      '';
    };

    animation = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Whether the fire moves.";
    };

    secureBoot.enable = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = ''
        Whether to sign surtr and the kernels, for a machine with Secure Boot. The keys are
        those of sbctl in `/var/lib/sbctl`. {command}`sbctl create-keys` makes them, which has to
        be done first, and {command}`sbctl enroll-keys --microsoft` gives them to the firmware.

        The firmware checks what is signed: surtr, the kernels and the programs of
        {option}`boot.loader.systemd-boot.extraEntries`. surtr checks everything else that a
        kernel gets: the initrd, the command line and the device tree. It starts them only as
        they were when NixOS installed them, and the menu has no editor. Entry files that NixOS
        didn't write don't start.

        systemd-boot has no signature then, since it checks none of that. surtr takes its
        place as the program that the firmware falls back to.
      '';
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = cfg.secureBoot.enable -> config.boot.loader.systemd-boot.xbootldrMountPoint == null;
        message = "boot.loader.surtr.secureBoot needs the kernels on the EFI system partition, so boot.loader.systemd-boot.xbootldrMountPoint can't be set";
      }
    ];
    boot.loader.systemd-boot = {
      enable = true;
      # after systemd-boot has put itself first or at the path for removable disks
      extraInstallCommands = lib.mkAfter ''
        ${lib.getExe install} \
          --esp ${lib.escapeShellArg efi.efiSysMountPoint} --config ${settings} \
          ${lib.optionalString cfg.secureBoot.enable "--sign --nixos"} \
          ${lib.optionalString (!efi.canTouchEfiVariables) "--removable"} \
          ''${NIXOS_INSTALL_BOOTLOADER:+--first}
      '';
    };
  };
}
