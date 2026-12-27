<div align="center">

<img src="docs/img/menu.webp" width="880" alt="surtr's menu on a black screen. nixos, nixos on epitaph, and windows 11 on the left, and on the right a sword stuck in the ground, drawn in characters. fire climbs the blade while the last line counts down from 5">

# surtr

a uefi bootloader that's nice to look at.

[![check](https://github.com/GustavoWidman/surtr/actions/workflows/check.yml/badge.svg)](https://github.com/GustavoWidman/surtr/actions/workflows/check.yml)
[![crates.io](https://img.shields.io/crates/v/surtr?color=d9602a)](https://crates.io/crates/surtr)
[![docs.rs](https://img.shields.io/docsrs/surtr?color=5d6675)](https://docs.rs/surtr)
[![license: mit](https://img.shields.io/badge/license-mit-5d6675)](LICENSE)

</div>

surtr is the first thing your firmware starts. it looks at the efi system partition, finds the systems on it, and starts one of them. if you asked for a menu, it shows one, and the fire on the sword is the countdown. when it reaches the hilt, the first system starts.

it reads the same files as systemd-boot and leaves the same variables behind, so `bootctl`, `systemctl reboot --boot-loader-entry=` and boot counting work as they do there. that also makes it easy to try. it goes next to the bootloader you have, which stays as the firmware's second choice.

named after the giant who shows up at the end of the world with a burning sword and sets everything on fire. this one stops at the menu.

## why

i look at a bootloader every time i restart, and they all look like something went wrong. grub is a config language with a text mode attached. limine takes themes, but also its own config file, which every distribution has to learn to write. systemd-boot gets everything right under the hood, and then draws a list in whatever font the firmware came with.

so surtr is systemd-boot's idea with a menu i don't mind seeing. it's also the loader for [epitaph](https://github.com/GustavoWidman/epitaph-os), my kernel, which starts fast enough that the bootloader's share is worth counting.

## speed

this is the time from when the firmware loads the loader until linux's clock starts, with the same kernel (14 MB) and initrd (24 MB) for all:

| loader | what it adds | altogether |
|---|---:|---:|
| none, the firmware starts linux itself | | 95.0 ms |
| **surtr** | **5.8 ms** | **100.6 ms** |
| systemd-boot 262.2 | 13.0 ms | 109.1 ms |
| refind 0.14.2 | 27.2 ms | 122.1 ms |
| grub 2.14 | 87.7 ms | 183.6 ms |
| limine 12.12.0 | 232.7 ms | 328.3 ms |

each loader has ten entries and starts the first without a menu. the numbers are medians of 30 rounds in a virtual machine on one of github's runners (epyc 9v45, kvm, a release build of ovmf), and each round starts every loader once. what a loader adds is compared with the first row round by round. `nix run .#bench -- 30 times` does it again on yours.

most of the 95 ms goes into reading those two files and into linux unpacking itself, which happens with every loader. to add little to that, surtr opens each directory once and leaves a kernel's initrd on the disk until linux asks for it, so the firmware reads it straight to where linux wants it.

these entries start right away (`timeout menu-disabled`). with `timeout 0`, both surtr and systemd-boot give the keyboard 100 ms to report a key that's held down. surtr counts them from its own start and reads the files meanwhile, so it takes 192.1 ms and systemd-boot 202.7 ms. a real machine has a slower disk and a slower firmware, so expect other numbers there.

## the menu

the menu is on every screen that's connected, on each in its own size. once something starts, they all go black until the system draws on them.

versions of the same system share a row, so forty generations of nixos don't push windows off the screen. `→` opens them. one that never managed to boot says so.

<div align="center"><img src="docs/img/versions.webp" width="720" alt="the generations of nixos in a list, newest first. the last one, generation 141, is marked as failed"></div>

| key | what it does |
|---|---|
| `↑` `↓` | choose. `j` and `k` too, and `1` to `9` |
| `enter` | start |
| `→` `←` | open the versions of a system, and go back |
| `e` | edit the command line, for one boot |
| `d` | start this one by itself from now on, or not any more. the firmware remembers it |
| `+` `-` | wait longer, or not as long |
| `i` | show what an entry is made of |
| `l` `w` `a` `s` | go to linux, windows, macos or the efi shell |
| `f` | restart into the firmware's setup |
| `B` `O` `Q` | restart, turn off, go back to the firmware |

with `timeout 0` there is no menu, unless you hold a key while the machine starts. if you hold `l`, `w`, `a` or `s`, that system starts directly.

while the menu waits, surtr reads the kernel and initrd of the selected row into memory. by the time you press enter, they're usually there.

## what it starts

everything that systemd-boot does, from the efi system partition and from an extended boot partition (`XBOOTLDR`) if there is one:

- the entry files in `loader/entries/`, with `linux`, `uki` or `efi`. any efi program works, so this is also how you'd start another bootloader.
- unified kernel images in `EFI/Linux/`, with their profiles.
- windows, macos and an efi shell, which it finds by itself. windows may be on another disk, and there may be several. each has the name it gives itself, like windows 11, and the size of its disk if two have the same name.

what starts by itself is at the top of the menu. the systems you started last come next, and those you never started are behind them, in the order of the [boot loader specification](https://uapi-group.org/specifications/specs/boot_loader_specification/) and then of the firmware's own boot list. `default` and `preferred` in `loader.conf` change what starts by itself, and so does `d`. surtr remembers the order in the variable `SurtrRecent`, which it only writes when you start another system than last time.

tools go below the systems in small letters: memtest86, the efi shell and netboot.xyz. they only start by themselves if you name them there.

many firmwares save time by looking for no disk but the one they start from. surtr has them look for the rest before it shows the menu, so windows doesn't come and go between restarts.

an entry whose name ends in `+3` has three tries. surtr takes one off each time it starts the entry, before the kernel runs, and the system removes the counter once it's up. at zero, the entry moves to the end of the list and the next one takes over. so a kernel that hangs costs you a few restarts and not a trip to the machine.

if an entry can't be started at all, surtr goes on with the next one and writes down what happened in the variable `SurtrReport`. systemd-boot would give up there and leave it to the firmware.

## settings

`loader/loader.conf` works as it does for systemd-boot. how the menu looks is in `loader/surtr.conf`, on the same partition:

```conf
# any color. on a light one the text turns dark and the sword goes away
background #000000
# no sword puts the menu in the middle of the screen
sword yes
# no animation keeps the fire still
animation yes
```

<div align="center"><img src="docs/img/plain.webp" width="720" alt="the same menu without the sword, in the middle of the screen"></div>

## install

on nixos, it's a module:

```nix
# flake.nix
inputs.surtr.url = "github:GustavoWidman/surtr/stable";

# the machine's configuration
imports = [ inputs.surtr.nixosModules.default ];
boot.loader.surtr.enable = true;
boot.loader.efi.canTouchEfiVariables = true;
```

nixos writes its entries through its systemd-boot module, so `boot.loader.timeout` and the options of `boot.loader.systemd-boot` keep working, `configurationLimit` and `bootCounting` for example. `boot.loader.surtr` adds `background`, `sword`, `animation` and [`secureBoot.enable`](#secure-boot).

anywhere else that uses the boot loader specification, take the two `.efi` files and `surtr-install` from the [newest release](https://github.com/GustavoWidman/surtr/releases/latest), put them in one directory, and run it. it needs `efibootmgr`:

```bash
# copy surtr to the efi system partition and make it the firmware's first choice
sudo sh surtr-install

# or put it where firmware looks by itself, for a usb stick or a virtual machine
sudo sh surtr-install --esp /mnt/boot --removable
```

to go back, delete surtr from the firmware's list. what was first before is first again.

```bash
# the number is in the output of efibootmgr
sudo efibootmgr --bootnum 0004 --delete-bootnum
sudo rm -r /boot/EFI/surtr
```

## secure boot

with secure boot on, the firmware starts only programs that are signed with a key it knows. surtr has the firmware load every program, so that covers surtr itself, the kernels, windows and any other bootloader. it doesn't cover initrds and command lines, which have no signature. whoever can write to the partition could put `init=/bin/sh` in an entry file, and the firmware wouldn't mind.

so `surtr-install --sign` also makes a list with a hash of every entry file, initrd and device tree. the hash of that list goes into surtr, and then surtr gets signed. the firmware checks surtr, surtr checks the list, and the list covers the rest. change one of the files and its entry doesn't start. the next one does, and `SurtrReport` says why. the menu has no editor then.

the keys come from [sbctl](https://github.com/Foxboron/sbctl). put the firmware's secure boot in setup mode first:

```bash
sudo sbctl create-keys
# --microsoft keeps windows and the firmware of graphics cards working
sudo sbctl enroll-keys --microsoft
```

and on nixos:

```nix
boot.loader.surtr.secureBoot.enable = true;
```

every rebuild compares the kernels and initrds on the partition with `/nix/store` before it signs, so a file that someone changed is replaced and not signed. entry files that nixos didn't write stay out of the list.

anywhere else it's `sudo sh surtr-install --sign`, again after each new kernel or initrd. it signs what it finds on the partition.

hashing takes time: 0.7 to 1 ms for each MB of initrd.

## as a library

the crate is the bootloader and also everything in it that doesn't need firmware: how entries are parsed and sorted, which one starts, how tries are counted. it has no dependencies and no `std`. a program on the running system can use it to find out what the next boot is going to start:

```rust
use surtr::{Config, Entry, Variables, choose, order};

let config = Config::parse("default nixos-*\ntimeout 3\n");
let mut entries = vec![
    Entry::parse("nixos-41.conf", "title NixOS\nversion 41\nsort-key nixos\nlinux /41.efi", "x64")?,
    Entry::parse("nixos-42.conf", "title NixOS\nversion 42\nsort-key nixos\nlinux /42.efi", "x64")?,
];
entries.sort_by(order);

let choice = choose(&entries, &config, &Variables::default()).unwrap();
assert_eq!(entries[choice.index].id, "nixos-42.conf");
```

## sharp edges

- **secure boot needs your own keys.** no release of surtr is signed by microsoft, so without your key in the firmware it doesn't start.
- **a signed systemd-boot undoes the list.** it starts any initrd with any command line. `surtr-install --sign` leaves it without a signature, but if you signed one yourself, delete it.
- **uefi only.** x86_64 and aarch64. a machine that boots through a bios needs something older.
- **linux 5.8 or newer.** surtr hands the initrd over in memory, and older kernels don't know to ask for it. they start without one.
- **whoever has the keyboard has the machine.** `e` can add `init=/bin/sh` to a command line. put `editor no` in `loader.conf` if that's a problem. a signed surtr has no editor.
- **grub's own entries stay grub's.** surtr doesn't read `grub.cfg`. it needs a distribution that writes entry files or unified kernel images.

## file structure

```text
.
├── src/
│   ├── main.rs        # the efi program
│   ├── loader/        # the half that talks to the firmware
│   ├── draw/          # the sword, the fire and the letters
│   ├── menu.rs        # what the keys do
│   ├── entry.rs       # entry files
│   ├── uki.rs         # unified kernel images
│   ├── bcd.rs         # what windows calls itself
│   ├── choose.rs      # the order, and what starts by itself
│   ├── tries.rs       # boot counting
│   └── config.rs      # loader.conf
├── art/sword.txt      # the sword
├── fonts/             # onest and commit mono, baked into bitmaps
├── install/           # surtr-install
├── nix/               # the package, the nixos module and its test
└── testbed/           # machines to boot, the benchmark, and tools that draw the menu
```

## releases

every pull request runs the tests on x86_64-linux, aarch64-linux and aarch64-darwin. on x86_64-linux, ci also boots surtr in virtual machines, both architectures of it, and installs a nixos that has to come up, restart into another entry and come back. another one does it with secure boot on, and has to refuse what was changed.

a new version in `Cargo.toml` becomes a release once it's on `main`. ci publishes it to crates.io and to my cache, and `stable` moves to it. to download it instead of compiling it:

```nix
nix.settings = {
  substituters = [ "https://cache.r3dlust.com" ];
  trusted-public-keys = [
    "cache.r3dlust.com-1:Wdkf9mes2ued0P7C7CL3Jax1b4KPuJwQpM3h4G/Z+yI="
  ];
};
```

leave out `inputs.nixpkgs.follows`, or your build isn't the one in the cache.

## hacking on it

```bash
nix develop

# the tests, and surtr in virtual machines
cargo test --workspace

# what the menu looks like, without a machine
cargo run --release -p testbed --bin preview -- pictures

# a machine with a menu. it presses the keys and saves a picture after each
cargo run --release -p testbed --bin boot -- x64 pictures down right

# the table under speed, on x86_64 linux with kvm
nix run .#bench -- 30 times
```

---

test your backup before you replace your bootloader. it's a good idea anyway, and this is a good reason to finally do it.
