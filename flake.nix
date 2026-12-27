{
  description = "a small, fast uefi bootloader that's nice to look at";

  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";
    crane.url = "github:ipetkov/crane";
    flake-parts.url = "github:hercules-ci/flake-parts";
    devshell.url = "github:numtide/devshell";
    # nixpkgs' rust has no standard library for uefi targets, fenix has it prebuilt
    fenix = {
      url = "github:nix-community/fenix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    inputs@{
      flake-parts,
      crane,
      devshell,
      ...
    }:
    flake-parts.lib.mkFlake { inherit inputs; } {
      systems = [
        "aarch64-darwin"
        "aarch64-linux"
        "x86_64-linux"
      ];
      imports = [
        devshell.flakeModule
      ];

      perSystem =
        {
          pkgs,
          inputs',
          ...
        }:
        let
          fenix = inputs'.fenix.packages;
          toolchain = fenix.combine [
            fenix.stable.cargo
            fenix.stable.clippy
            fenix.stable.rustc
            fenix.stable.rustfmt
            fenix.stable.rust-src
            fenix.stable.rust-analyzer
            fenix.targets.x86_64-unknown-uefi.stable.rust-std
            fenix.targets.aarch64-unknown-uefi.stable.rust-std
          ];
        in
        {
          devshells.default = {
            packages = [
              toolchain
              pkgs.qemu
              pkgs.mtools
              pkgs.dosfstools
            ];
            motd = "";
          };
        };
    };
}
