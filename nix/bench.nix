# How long surtr and other boot loaders take, in virtual machines with KVM. `nix run .#bench`.
{
  fetchzip,
  glibc,
  grub2_efi,
  limine,
  linux,
  OVMF,
  qemu,
  runCommandCC,
  runCommand,
  systemd,
  writeShellApplication,
  surtr,
}:
let
  inherit (surtr.passthru) testbed;

  refind = fetchzip {
    url = "https://downloads.sourceforge.net/project/refind/0.14.2/refind-bin-0.14.2.zip";
    hash = "sha256-K1EtFXdUinq9q1S1oFEI6RPVFbn3s7E2f7s85ozL2t8=";
  };

  init = runCommandCC "init" { buildInputs = [ glibc.static ]; } ''
    $CC -O2 -Wall -Werror -static ${../testbed/bench/init.c} -o $out
  '';

  # What a menu and a Linux on FAT need, and no more. Distributions put more in theirs.
  grub = runCommand "grub.efi" { } ''
    ${grub2_efi}/bin/grub-mkimage --format x86_64-efi --prefix /grub --output $out \
      part_gpt fat normal linux
  '';

  # every loader, and the Linux that all of them start
  rivals = runCommand "rivals" { } ''
    mkdir $out
    cp ${systemd}/lib/systemd/boot/efi/systemd-bootx64.efi $out/systemd-boot.efi
    cp ${grub} $out/grub.efi
    cp ${limine}/share/limine/BOOTX64.EFI $out/limine.efi
    cp ${refind}/refind/refind_x64.efi $out/refind.efi
    cp ${linux}/bzImage $out/kernel
    cp ${init} $out/init
    cat > $out/versions <<END
    surtr ${surtr.version}
    systemd-boot ${systemd.version}
    GRUB ${grub2_efi.version}
    Limine ${limine.version}
    rEFInd 0.14.2
    Linux ${linux.version}
    END
  '';
in
writeShellApplication {
  name = "bench";
  runtimeInputs = [ qemu ];
  text = ''
    export SURTR_PROGRAMS=${testbed.programs} SURTR_RIVALS=${rivals} \
      SURTR_FIRMWARE=${OVMF.fd}/FV
    exec ${testbed}/bin/bench "$@"
  '';
}
