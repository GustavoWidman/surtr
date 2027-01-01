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
    flake-parts.lib.mkFlake { inherit inputs; } (
      { self, flake-parts-lib, ... }: {
        systems = [
          "aarch64-darwin"
          "aarch64-linux"
          "x86_64-linux"
        ];
        imports = [
          devshell.flakeModule
        ];

        flake.nixosModules.default = flake-parts-lib.importApply ./nix/modules/nixos.nix { inherit self; };

        perSystem =
          {
            pkgs,
            lib,
            inputs',
            ...
          }:
          let
            fenix = inputs'.fenix.packages;
            compiler = [
              fenix.stable.cargo
              fenix.stable.clippy
              fenix.stable.rustc
              fenix.stable.rustfmt
              fenix.targets.x86_64-unknown-uefi.stable.rust-std
              fenix.targets.aarch64-unknown-uefi.stable.rust-std
            ];
            craneLib = (crane.mkLib pkgs).overrideToolchain (fenix.combine compiler);
            # raising rust-version in Cargo.toml needs the new channel's hash here
            msrv =
              (fenix.toolchainOf {
                channel = "${(lib.importTOML ./Cargo.toml).package.rust-version}.0";
                sha256 = "sha256-gh/xTkxKHL4eiRXzWv8KP7vfjSk61Iq48x47BEDFgfk=";
              }).minimalToolchain;
            surtr = pkgs.callPackage ./nix/package.nix {
              inherit craneLib;
              craneLibMsrv = craneLib.overrideToolchain msrv;
            };
            inherit (pkgs.stdenv.hostPlatform) isLinux isx86_64;
          in
          {
            packages = {
              inherit surtr;
              default = surtr;
            }
            // lib.optionalAttrs (isLinux && isx86_64) {
              bench = pkgs.callPackage ./nix/bench.nix { inherit surtr; };
            };

            checks = {
              inherit surtr;
              shellcheck = pkgs.runCommand "surtr-shellcheck" { } ''
                ${lib.getExe pkgs.shellcheck-minimal} ${./install/surtr-install}
                touch $out
              '';
            }
            // surtr.passthru.checks
            // lib.optionalAttrs isLinux (
              let
                # insmod needs zlib, which the machine that writes disk images does not have.
                # Unneeded once nixos-unstable has nixpkgs commit 252b151d.
                fixed = pkgs.extend (
                  _: prev: {
                    vmTools = prev.vmTools.override {
                      kmod = prev.kmod.overrideAttrs (old: {
                        mesonFlags = old.mesonFlags ++ [ "-Dzlib=disabled" ];
                      });
                    };
                  }
                );
              in
              lib.mapAttrs (_: fixed.testers.runNixOSTest) (import ./nix/test.nix { inherit self; })
            );

            devshells.default = {
              packages = [
                (fenix.combine (
                  compiler
                  ++ [
                    fenix.stable.rust-src
                    fenix.stable.rust-analyzer
                  ]
                ))
                pkgs.qemu
              ];
              motd = "";
            };
          };
      }
    );
}
