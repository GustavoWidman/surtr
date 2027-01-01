{
  lib,
  stdenv,
  craneLib,
  craneLibMsrv,
  qemu,
  symlinkJoin,
}:
let
  root = ../.;

  # the crate, and what its tests and the testbed read
  sources = lib.fileset.unions [
    (craneLib.fileset.commonCargoSources root)
    ../art
    ../fonts
    ../rustfmt.toml
  ];

  args = {
    src = lib.fileset.toSource {
      inherit root;
      fileset = sources;
    };
    strictDeps = true;
    # the few dependencies build in seconds, so there's no build of them to keep apart
    cargoArtifacts = null;
    doInstallCargoArtifacts = false;
  };

  targets = {
    x64 = "x86_64-unknown-uefi";
    aa64 = "aarch64-unknown-uefi";
  };
  each = command: lib.concatStrings (lib.mapAttrsToList command targets);

  # `program`, a crate of the workspace, for both architectures
  programs =
    program: extra:
    craneLib.mkCargoDerivation (
      args
      // {
        pname = program;
        buildPhaseCargoCommand = each (
          _: target: "cargo build --release --locked --package ${program} --target ${target}\n"
        );
        installPhaseCommand = each (
          name: target:
          "install -Dm644 target/${target}/release/${program}.efi $out/share/${program}/${program}${name}.efi\n"
        );
        # the messages of a panic have the paths of the crates' sources, which the package would
        # otherwise bring along
        nativeBuildInputs = [ craneLib.removeReferencesToVendoredSourcesHook ];
        allowedReferences = [ ];
        # these are not programs of the machine that builds them
        dontStrip = true;
        dontPatchELF = true;
      }
      // extra
    );

  # one machine after the other starts in here, so their firmware gets a processor each
  boots =
    architecture:
    craneLib.mkCargoDerivation (
      args
      // {
        pname = "surtr-boots-${architecture}";
        nativeBuildInputs = [ qemu ];
        # another architecture is emulated, which any builder can do
        requiredSystemFeatures = lib.optional (stdenv.hostPlatform.efiArch == architecture) "kvm";
        SURTR_ARCH = architecture;
        buildPhaseCargoCommand = ''
          export SURTR_PROGRAMS=${testbed.programs}
          cargo test --release --locked --package testbed --test boot
        '';
        installPhaseCommand = "touch $out";
      }
    );

  # the programs that `nix/bench.nix` runs machines with
  testbed = craneLib.buildPackage (
    args
    // {
      pname = "testbed";
      cargoExtraArgs = "--locked --package testbed";
      doCheck = false;
      passthru.programs = symlinkJoin {
        name = "surtr-programs";
        paths = [
          "${surtr}/share/surtr"
          "${programs "probe" { }}/share/probe"
        ];
      };
    }
  );

  # what `cargo package` may put in the crate. anything else fails the check
  packaged = ''^(\.cargo_vcs_info\.json|Cargo\.(toml|toml\.orig|lock)|LICENSE|readme\.md|src/.*\.rs|art/sword\.txt|fonts/[a-z-]+\.(font|license\.txt)|fonts/bake\.py)$'';

  surtr = programs "surtr" {
    passthru.testbed = testbed;
    passthru.checks = {
      test = craneLib.cargoTest (args // { cargoTestExtraArgs = "--package surtr"; });
      # the oldest compiler that Cargo.toml's rust-version names
      test-msrv = craneLibMsrv.cargoTest (
        args
        // {
          pname = "surtr-msrv";
          cargoTestExtraArgs = "--package surtr";
        }
      );
      clippy = craneLib.mkCargoDerivation (
        args
        // {
          pname = "surtr-clippy";
          buildPhaseCargoCommand = ''
            cargo clippy --locked --workspace --all-targets -- --deny warnings
          ''
          + each (
            _: target: "cargo clippy --locked -p surtr -p probe --target ${target} -- --deny warnings\n"
          );
          installPhaseCommand = "touch $out";
        }
      );
      doc = craneLib.cargoDoc (
        args
        // {
          cargoDocExtraArgs = "--no-deps --package surtr";
          RUSTDOCFLAGS = "--deny warnings";
        }
      );
      fmt = craneLib.cargoFmt { inherit (args) src; };
      package = craneLib.mkCargoDerivation (
        args
        // {
          pname = "surtr-package";
          src = lib.fileset.toSource {
            inherit root;
            fileset = lib.fileset.unions [
              sources
              ../LICENSE
              ../readme.md
            ];
          };
          buildPhaseCargoCommand = ''
            cargo package --locked --offline --package surtr --list > files
            if grep -Ev '${packaged}' files; then
              echo "cargo package includes files outside the crate" >&2
              exit 1
            fi
            cargo package --locked --offline --package surtr
          '';
          installPhaseCommand = "install -D files $out/files";
        }
      );
    }
    // lib.optionalAttrs stdenv.hostPlatform.isLinux {
      boots-x64 = boots "x64";
      boots-aa64 = boots "aa64";
    };

    meta = {
      description = "A small, fast UEFI bootloader with a menu that's nice to look at";
      homepage = "https://github.com/GustavoWidman/surtr";
      license = lib.licenses.mit;
    };
  };
in
surtr
