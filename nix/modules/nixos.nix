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
  };

  config = lib.mkIf cfg.enable {
    boot.loader.systemd-boot = {
      enable = true;
      # after systemd-boot has put itself first or at the path for removable disks
      extraInstallCommands = lib.mkAfter ''
        ${lib.getExe (self.packages.${system}.surtr-install.override { surtr = cfg.package; })} \
          --esp ${lib.escapeShellArg efi.efiSysMountPoint} --config ${settings} \
          ${lib.optionalString (!efi.canTouchEfiVariables) "--removable"} \
          ''${NIXOS_INSTALL_BOOTLOADER:+--first}
      '';
    };
  };
}
