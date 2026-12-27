{
  lib,
  runCommand,
  makeWrapper,
  shellcheck-minimal,
  coreutils,
  diffutils,
  efibootmgr,
  findutils,
  gnugrep,
  gnused,
  sbctl,
  util-linux,
  surtr,
}:
runCommand "surtr-install-${surtr.version}"
  {
    nativeBuildInputs = [
      makeWrapper
      shellcheck-minimal
    ];
    meta = {
      description = "Installs surtr on the EFI system partition";
      inherit (surtr.meta) homepage license;
      mainProgram = "surtr-install";
      platforms = lib.platforms.linux;
    };
  }
  ''
    shellcheck ${../install/surtr-install}
    install -D ${../install/surtr-install} $out/bin/surtr-install
    patchShebangs $out/bin
    wrapProgram $out/bin/surtr-install \
      --set PATH ${
        lib.makeBinPath [
          coreutils
          diffutils
          efibootmgr
          findutils
          gnugrep
          gnused
          sbctl
          util-linux
        ]
      } \
      --add-flags "--programs ${surtr}/share/surtr"
  ''
