{
  lib,
  runCommand,
  makeWrapper,
  coreutils,
  diffutils,
  efibootmgr,
  findutils,
  gnugrep,
  gnused,
  sbctl,
  util-linux,
  surtr,
  secureBoot,
}:
runCommand "surtr-install-${surtr.version}"
  {
    nativeBuildInputs = [ makeWrapper ];
    meta = {
      description = "Installs surtr on the EFI system partition";
      inherit (surtr.meta) homepage license;
      mainProgram = "surtr-install";
      platforms = lib.platforms.linux;
    };
  }
  ''
    install -D ${../install/surtr-install} $out/bin/surtr-install
    patchShebangs $out/bin
    wrapProgram $out/bin/surtr-install \
      --set PATH ${
        lib.makeBinPath (
          [
            coreutils
            diffutils
            efibootmgr
            findutils
            gnugrep
            gnused
            util-linux
          ]
          ++ lib.optional secureBoot sbctl
        )
      } \
      --add-flags "--programs ${surtr}/share/surtr"
  ''
