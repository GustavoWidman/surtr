//! Boots surtr in virtual machines, and checks what a program that it starts gets to see.
//!
//! The machines are of this computer's architecture. `SURTR_ARCH=x64` or `aa64` picks one.

use surtr::{Blake2b, Counted, Report, Why};
use testbed::{
    disk::{self, ESP, Partition, XBOOTLDR},
    machine::{Architecture, Machine, Running, Said},
};

fn architecture() -> Architecture {
    match std::env::var("SURTR_ARCH").as_deref() {
        Ok("x64") => Architecture::X64,
        Ok("aa64") => Architecture::Aa64,
        _ => Architecture::native(),
    }
}

/// A partition with surtr on it, a kernel that is a probe, and these settings.
fn esp(settings: &str) -> Partition {
    Partition::new(ESP)
        .file(&architecture().fallback(), architecture().program("surtr"))
        .file("kernel.efi", architecture().program("probe"))
        .file("loader/loader.conf", settings)
}

fn entry(partition: Partition, file: &str, rest: &str) -> Partition {
    partition.file(&format!("loader/entries/{file}"), format!("linux /kernel.efi\n{rest}\n"))
}

fn report(said: &Said, probe: usize) -> Report {
    Report::parse(&said.get(probe, "SurtrReport").unwrap().replace(';', "\n"))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn hash(bytes: &[u8]) -> String {
    hex(&Blake2b::hash(bytes))
}

/// What `surtr-install --sign` does but for the signature: a list with the hashes of `files`, and
/// the hash of that in surtr.
fn sealed(mut esp: Partition, files: &[&str]) -> Partition {
    let list: String = files
        .iter()
        .map(|name| {
            let (path, bytes) = esp.files.iter().find(|(path, _)| path == name).unwrap();
            format!("{}  {path}\n", hash(bytes))
        })
        .collect();
    let seal = hash(list.as_bytes());
    let fallback = architecture().fallback();
    let (_, surtr) = esp.files.iter_mut().find(|(path, _)| *path == fallback).unwrap();
    let mark = b"#### surtr seal: ";
    let mut marks = (0..surtr.len()).filter(|&at| surtr[at..].starts_with(mark));
    let (Some(at), None) = (marks.next(), marks.next()) else { panic!("not one seal in surtr") };
    surtr[at + mark.len()..][..seal.len()].copy_from_slice(seal.as_bytes());
    esp.file(&format!("EFI/surtr/{seal}.sums"), list)
}

/// Another content for a file that's there.
fn change(esp: &mut Partition, name: &str, content: &str) {
    let (_, bytes) = esp.files.iter_mut().find(|(path, _)| path == name).unwrap();
    *bytes = content.into();
}

#[test]
fn starts_the_newest_entry_with_all_it_needs() {
    let esp = esp("timeout 0")
        .file("first.img", "one")
        .file("second.img", vec![2; 3 << 20])
        .file("loader/random-seed", [1; 32]);
    let esp = entry(esp, "old.conf", "title Old\nversion 1\nsort-key os");
    let esp = entry(
        esp,
        "new.conf",
        "title New\nversion 2\nsort-key os\noptions quiet\noptions init=/sbin/init\n\
         initrd /first.img\ninitrd /second.img",
    );
    let machine = Machine::new(architecture(), &[esp]);
    let said = machine.start().finish();

    assert_eq!(said.started(), ["\\kernel.efi"]);
    let get = |name| said.get(0, name);
    assert_eq!(get("device"), Some("true"));
    assert_eq!(get("options"), Some("quiet init=/sbin/init"));
    // Each part starts at a multiple of four.
    let initrd = [&b"one\0"[..], &[2; 3 << 20]].concat();
    assert_eq!(get("initrd"), Some(&*format!("{} {}", initrd.len(), hash(&initrd))));

    assert!(get("LoaderInfo").unwrap().starts_with("surtr "));
    assert_eq!(get("LoaderEntrySelected"), Some("new.conf"));
    let entries = get("LoaderEntries").unwrap();
    assert!(entries.starts_with("new.conf|old.conf"), "{entries}");
    assert_eq!(get("LoaderDevicePartUUID"), Some("01010101-0101-0101-0101-010101010101"));
    let own = format!("\\{}", architecture().fallback().replace('/', "\\"));
    assert_eq!(get("LoaderImageIdentifier"), Some(&*own));
    let time = |name| get(name).unwrap().parse::<u64>().unwrap();
    assert!(time("LoaderTimeInitUSec") < time("LoaderTimeExecUSec"));
    assert_eq!(get("LoaderTimeMenuUSec"), None);
    assert_eq!(get("LoaderBootCountPath"), None);
    let report = report(&said, 0);
    assert_eq!(report.entry, "new.conf");
    assert_eq!((report.why, report.counted), (Some(Why::First), Counted::No));
    assert_eq!(report.skipped, []);

    // The kernel's half of the seed is not what's left for the next boot.
    let seed = get("seed").unwrap();
    let left = hex(&disk::read(&machine.disks[0], 0, "loader/random-seed"));
    assert_eq!((seed.len(), left.len()), (64, 64));
    assert_ne!(seed, left);
    assert_ne!(left, hex(&[1; 32]));
    assert_eq!(get("seed freed"), Some("true"));
}

#[test]
fn counts_the_tries_until_there_are_none() {
    let esp = entry(esp("timeout 0"), "old.conf", "sort-key os\nversion 1");
    let esp = entry(esp, "new+2.conf", "sort-key os\nversion 2\noptions then:reset");
    let machine = Machine::new(architecture(), &[esp]);
    let said = machine.start().finish();

    let started: Vec<_> = (0..3).map(|probe| said.get(probe, "LoaderEntrySelected")).collect();
    assert_eq!(started, [Some("new.conf"), Some("new.conf"), Some("old.conf")]);
    let counts: Vec<_> = (0..3).map(|probe| said.get(probe, "LoaderBootCountPath")).collect();
    let path = |file: &str| format!("\\loader\\entries\\{file}");
    let (first, second) = (path("new+1-1.conf"), path("new+0-2.conf"));
    assert_eq!(counts, [Some(&*first), Some(&*second), None]);
    assert_eq!(report(&said, 0).counted, Counted::Yes);
    let files = disk::list(&machine.disks[0], 0, "loader/entries");
    assert_eq!(files, ["new+0-2.conf", "old.conf"]);
}

#[test]
fn passes_over_an_entry_whose_try_it_cannot_count() {
    let esp = entry(esp("timeout 0"), "old.conf", "sort-key os\nversion 1");
    let esp = entry(esp, "new+3.conf", "sort-key os\nversion 2");
    let mut machine = Machine::new(architecture(), &[esp]);
    machine.writable = false;
    let said = machine.start().finish();

    assert_eq!(said.started().len(), 1);
    let report = report(&said, 0);
    assert_eq!(report.entry, "old.conf");
    let [(skipped, reason)] = report.skipped.as_slice() else { panic!("{report:?}") };
    assert_eq!(skipped, "new.conf");
    assert!(reason.contains("could not be counted"), "{reason}");
}

#[test]
fn starts_an_entry_without_counting_if_there_is_no_other() {
    let esp = entry(esp("timeout 0"), "only+3.conf", "");
    let mut machine = Machine::new(architecture(), &[esp]);
    machine.writable = false;
    let said = machine.start().finish();

    let report = report(&said, 0);
    assert_eq!((&*report.entry, report.counted), ("only.conf", Counted::Failed));
    assert_eq!(report.skipped, []);
}

#[test]
fn leaves_an_entry_uncounted_whose_file_is_read_only() {
    let mut esp = entry(esp("timeout 0"), "new+3.conf", "");
    esp.read_only.push("loader/entries/new+3.conf".into());
    let machine = Machine::new(architecture(), &[esp]);
    let said = machine.start().finish();

    assert_eq!(said.get(0, "LoaderEntrySelected"), Some("new.conf"));
    assert_eq!(report(&said, 0).counted, Counted::No);
    assert_eq!(disk::list(&machine.disks[0], 0, "loader/entries"), ["new+3.conf"]);
}

#[test]
fn goes_on_with_the_next_entry_if_one_is_broken() {
    let esp = esp("timeout 0").file("broken.efi", "MZ, but nothing else");
    let esp = entry(esp, "a.conf", "sort-key a\ninitrd /missing.img")
        .file("loader/entries/b.conf", "sort-key b\nlinux /broken.efi");
    let esp = entry(esp, "c+2.conf", "sort-key c\noptions then:fail");
    let esp = entry(esp, "d.conf", "sort-key d");
    let machine = Machine::new(architecture(), &[esp]);
    let said = machine.start().finish();

    assert_eq!(said.get(0, "LoaderEntrySelected"), Some("c.conf"));
    assert_eq!(said.get(1, "LoaderEntrySelected"), Some("d.conf"));
    let report = report(&said, 1);
    let skipped: Vec<_> = report.skipped.iter().map(|(entry, _)| entry.as_str()).collect();
    assert_eq!(skipped, ["a.conf", "b.conf", "c.conf"]);
    assert!(report.skipped[0].1.contains("missing.img"), "{report:?}");
    // By this the system marks an entry as one that works, and it isn't the one that failed.
    let counted = "\\loader\\entries\\c+1-1.conf";
    assert_eq!(said.get(0, "LoaderBootCountPath"), Some(counted));
    assert_eq!(said.get(1, "LoaderBootCountPath"), None);
}

#[test]
fn does_what_the_system_asked_for() {
    let system = "options set:LoaderEntryOneShot=other.conf set:LoaderEntryLastBooted=x then:reset";
    let esp =
        entry(esp("timeout 0\ndefault @saved"), "main.conf", &format!("sort-key a\n{system}"));
    let esp =
        entry(esp, "other.conf", "sort-key b\noptions set:LoaderEntryDefault=third* then:reset");
    let esp = entry(esp, "third.conf", "sort-key c");
    let machine = Machine::new(architecture(), &[esp]);
    let said = machine.start().finish();

    let started: Vec<_> = (0..3).map(|probe| said.get(probe, "LoaderEntrySelected")).collect();
    assert_eq!(started, [Some("main.conf"), Some("other.conf"), Some("third.conf")]);
    let why: Vec<_> = (0..3).map(|probe| report(&said, probe).why).collect();
    assert_eq!(why, [Some(Why::First), Some(Why::OneShot), Some(Why::DefaultVariable)]);
    // It counts once, and what is asked for once isn't what the machine remembers.
    assert_eq!(said.get(1, "LoaderEntryOneShot"), None);
    assert_eq!(said.get(0, "LoaderEntryLastBooted"), Some("main.conf"));
    assert_eq!(said.get(1, "LoaderEntryLastBooted"), Some("x"));
    assert_eq!(said.get(2, "LoaderEntryLastBooted"), Some("third.conf"));
}

#[test]
fn finds_entries_on_the_partition_that_extends_its_own() {
    let xbootldr = Partition::new(XBOOTLDR).file("kernel.efi", architecture().program("probe"));
    let xbootldr = entry(xbootldr, "far.conf", "sort-key a\noptions far");
    let esp = entry(esp("timeout 0"), "near.conf", "sort-key b");
    let machine = Machine::new(architecture(), &[esp, xbootldr]);
    let said = machine.start().finish();

    assert_eq!(said.get(0, "options"), Some("far"));
    let entries = said.get(0, "LoaderEntries").unwrap();
    assert!(entries.starts_with("far.conf|near.conf"), "{entries}");
}

#[test]
fn starts_unified_kernel_images_and_their_profiles() {
    let release = "ID=os\nPRETTY_NAME=Unified\nVERSION_ID=7\n";
    let image = testbed::unified(
        &architecture().program("probe"),
        &[
            (".osrel", release),
            (".cmdline", "then:reset"),
            (".profile", "ID=main"),
            (".profile", "ID=reset\nTITLE=Reset"),
        ],
    );
    let esp = esp("timeout 0\ndefault os-7.efi@reset").file("EFI/Linux/os-7+3.efi", image);
    let machine = Machine::new(architecture(), &[esp]);
    let said = machine.start().finish();

    assert_eq!(said.started(), ["\\EFI\\Linux\\os-7+2-1.efi"]);
    assert_eq!(said.get(0, "options"), Some("@1"));
    assert_eq!(said.get(0, "LoaderBootCountPath"), Some("\\EFI\\Linux\\os-7+2-1.efi"));
    let entries = said.get(0, "LoaderEntries").unwrap();
    assert!(entries.starts_with("os-7.efi|os-7.efi@reset"), "{entries}");
}

#[test]
fn takes_what_the_host_of_the_machine_says() {
    let esp = entry(esp("timeout 0"), "os.conf", "options quiet");
    let mut machine = Machine::new(architecture(), &[esp]);
    machine.arguments.extend(
        ["-smbios", "type=11,value=io.systemd.boot.kernel-cmdline-extra=from.host=1"]
            .map(String::from),
    );
    let said = machine.start().finish();
    assert_eq!(said.get(0, "options"), Some("quiet from.host=1"));
}

#[test]
fn starts_what_is_picked_in_the_menu() {
    let esp = entry(esp("timeout menu-force"), "a.conf", "title Alpha\nsort-key a");
    let esp = entry(esp, "b-1.conf", "title Beta\nsort-key b\nversion 1\noptions old");
    let esp = entry(esp, "b-2.conf", "title Beta\nsort-key b\nversion 2\noptions new");
    let machine = Machine::new(architecture(), &[esp]);
    let mut running = machine.start();
    running.wait_for("> Alpha");
    running.press("down");
    running.wait_for("> Beta");
    running.press("right");
    running.wait_for("> 2");
    running.press("down");
    running.wait_for("> 1");
    running.press("ret");
    let said = running.finish();

    assert_eq!(said.get(0, "options"), Some("old"));
    assert_eq!(report(&said, 0).why, Some(Why::Picked));
    assert!(said.get(0, "LoaderTimeMenuUSec").is_some());
}

#[test]
fn starts_by_itself_once_the_wait_is_over() {
    let esp = entry(esp("timeout 2"), "a.conf", "title Alpha\noptions waited");
    let machine = Machine::new(architecture(), &[esp]);
    let mut running = machine.start();
    running.wait_for("starts in 2");
    running.wait_for("starts in 1");
    let said = running.finish();
    assert_eq!(said.get(0, "options"), Some("waited"));
    assert_eq!(report(&said, 0).why, Some(Why::First));
}

#[test]
fn starts_with_a_command_line_that_was_edited() {
    let esp = entry(esp("timeout menu-force"), "a.conf", "title Alpha\noptions quiet");
    let machine = Machine::new(architecture(), &[esp]);
    let mut running = machine.start();
    running.wait_for("> Alpha");
    running.press("e");
    running.wait_for("quiet|");
    running.type_text(" single");
    running.wait_for("single|");
    running.press("ret");
    assert_eq!(running.finish().get(0, "options"), Some("quiet single"));
}

#[test]
fn comes_back_to_the_menu_when_a_program_ends() {
    let esp = entry(esp("timeout 0"), "a.conf", "title Alpha\nsort-key a\noptions then:exit");
    let esp = entry(esp, "b.conf", "title Beta\nsort-key b\noptions beta");
    let machine = Machine::new(architecture(), &[esp]);
    let mut running = machine.start();
    running.wait_for("probe: done");
    running.wait_for("> Alpha");
    running.press("down");
    running.wait_for("> Beta");
    running.press("ret");
    let said = running.finish();
    assert_eq!(said.get(1, "options"), Some("beta"));
}

#[test]
fn finds_windows_on_another_disk() {
    let esp = entry(esp("timeout menu-force"), "a.conf", "title Alpha");
    let mut machine = Machine::new(architecture(), &[esp]);
    machine.add_disk(&[windows(0)]);
    let mut running = machine.start();
    running.wait_for("Windows");
    running.press("w");
    running.wait_for("> Windows");
    running.press("ret");
    let said = running.finish();
    assert_eq!(said.started(), ["\\EFI\\Microsoft\\Boot\\bootmgfw.efi"]);
    assert_eq!(said.get(0, "seed"), None);
}

#[test]
fn keeps_one_of_two_windows_as_what_starts_by_itself() {
    let esp = entry(esp("timeout menu-force\ndefault a.conf"), "a.conf", "title Alpha");
    let mut machine = Machine::new(architecture(), &[esp]);
    machine.add_disk(&[windows(0)]);
    // The id of a partition is its place on the disk, and these two have to be different.
    machine.add_disk(&[Partition::new([7; 16]), windows(100 << 20)]);
    let mut running = machine.start();
    running.wait_for("> Alpha");
    running.press("down");
    running.wait_for("> Windows  20 MB disk");
    running.press("down");
    running.wait_for("> Windows  1");
    running.press("d");
    running.wait_for("starts by itself");
    running.press("ret");
    let said = running.finish();
    assert_eq!(said.get(0, "LoaderEntrySelected"), Some("auto-windows-2"));

    let mut running = machine.start();
    running.wait_for("> Windows  1");
    running.press("d");
    running.wait_for("loader.conf says what starts");
    running.press("ret");
    running.finish();

    // Behind the default comes what was started last.
    let mut running = machine.start();
    running.wait_for("> Alpha");
    running.wait_for("Windows  1");
    running.wait_for("Windows  20 MB disk");
    running.press("ret");
    running.finish();
}

/// A partition with Windows that is so much larger than an empty one.
fn windows(size: usize) -> Partition {
    Partition::new(ESP)
        .file("EFI/Microsoft/Boot/bootmgfw.efi", architecture().program("probe"))
        .file("size", vec![1; size])
}

#[test]
fn wakes_the_disks_that_the_firmware_left_alone() {
    let esp = entry(esp("timeout menu-force"), "a.conf", "title Alpha");
    let mut machine = Machine::new(architecture(), &[esp]);
    machine.add_disk(&[windows(0)]);
    machine.told = 1;
    let mut running = machine.start();
    running.wait_for("> Alpha");
    running.press("w");
    running.wait_for("> Windows");
    running.press("ret");
    assert_eq!(running.finish().started(), ["\\EFI\\Microsoft\\Boot\\bootmgfw.efi"]);
}

#[test]
fn lists_windows_in_the_order_of_the_firmware_and_tools_last() {
    let second = "02020202-0202-0202-0202-020202020202";
    let esp = entry(
        esp("timeout menu-force"),
        "a.conf",
        &format!("title Alpha\noptions boots:{second} then:reset"),
    );
    let esp = esp
        .file("EFI/memtest86/memtest86.efi", architecture().program("probe"))
        .file("loader/entries/memtest86.conf", "title memtest86\nefi /EFI/memtest86/memtest86.efi");
    let mut machine = Machine::new(architecture(), &[esp]);
    machine.add_disk(&[windows(0)]);
    // The id of a partition is its place on the disk.
    machine.add_disk(&[Partition::new([7; 16]), windows(100 << 20)]);
    machine.told = 0;

    let rows = |running: &mut Running, sizes: [&str; 2]| {
        running.wait_for("> Alpha");
        for size in sizes {
            running.wait_for(&format!("Windows  {size}"));
        }
        running.wait_for("memtest86");
        running.wait_for("firmware setup");
    };
    let mut running = machine.start();
    rows(&mut running, ["20 MB disk", "1"]);
    running.press("ret");
    rows(&mut running, ["1", "20 MB disk"]);
    running.press("down");
    running.wait_for("> Windows  1");
    running.press("ret");
    let said = running.finish();
    assert_eq!(said.get(1, "LoaderEntrySelected"), Some("auto-windows-2"), "the ids stay");
}

#[test]
fn shows_the_menu_on_every_screen_and_leaves_them_black() {
    // A fire that moves can look different by the time of the second screenshot.
    let esp = esp("timeout menu-force").file("loader/surtr.conf", "animation no");
    let esp = entry(esp, "a.conf", "title Alpha\noptions then:hang");
    let mut machine = Machine::new(architecture(), &[esp]);
    let card = "virtio-gpu-pci,id=other,xres=1920,yres=1080";
    machine.arguments.extend(["-device", card].map(String::from));
    let mut running = machine.start();
    running.wait_for("> Alpha");
    let shown = [running.screenshot(), running.screenshot_of("other")];
    assert!(!shown[0].is_black());
    assert_eq!(shown[0], shown[1]);
    running.press("ret");
    running.wait_for("probe: done");
    assert!(running.screenshot().is_black() && running.screenshot_of("other").is_black());
}

/// A machine with an entry, an efi shell that starts by itself, and Windows on another disk.
fn machine_with_windows(settings: &str) -> Machine {
    let shell = format!("shell{}.efi", architecture().name());
    let esp =
        entry(esp(settings), "a.conf", "title Alpha").file(&shell, architecture().program("probe"));
    let mut machine = Machine::new(architecture(), &[esp]);
    machine.add_disk(&[windows(0)]);
    machine
}

#[test]
fn starts_a_system_whose_letter_is_held_down() {
    let machine = machine_with_windows("timeout 0");
    let mut running = machine.start();
    running.hold("w", "probe: started");
    let said = running.finish();
    assert_eq!(said.started(), ["\\EFI\\Microsoft\\Boot\\bootmgfw.efi"]);
    assert_eq!(said.get(0, "LoaderTimeMenuUSec"), None);
}

#[test]
fn shows_the_menu_if_another_key_is_held_down() {
    let machine = machine_with_windows("timeout 0\ndefault auto-efi-shell");
    let mut running = machine.start();
    running.hold("z", "> efi shell");
    running.press("ret");
    let shell = format!("\\shell{}.efi", architecture().name());
    assert_eq!(running.finish().started(), [shell]);
}

#[test]
fn remembers_what_is_set_in_the_menu() {
    let esp = entry(esp("timeout menu-force"), "a.conf", "title Alpha\nsort-key a");
    let esp = entry(esp, "b.conf", "title Beta\nsort-key b\noptions beta then:reset");
    let machine = Machine::new(architecture(), &[esp]);
    let mut running = machine.start();
    running.wait_for("> Alpha");
    running.press("down");
    running.wait_for("> Beta");
    running.press("d");
    running.wait_for("starts by itself");
    running.press("ret");
    running.wait_for("probe: done");
    // The next boot begins on it, and lists it first.
    running.wait_for("> Beta");
    running.press("down");
    running.wait_for("> Alpha");
    running.press("ret");
    let said = running.finish();
    assert_eq!(said.get(1, "LoaderEntryPreferred"), Some("b.conf"));
}

#[test]
fn starts_only_what_was_there_when_it_was_signed() {
    let esp = esp("timeout 0")
        .file("bad.img", "initrd")
        .file("bad.dtb", "a device tree")
        .file("good.img", vec![3; (1 << 20) + 5])
        .file("good.dtb", "another device tree");
    let esp = entry(esp, "a+3.conf", "sort-key a\noptions quiet");
    let esp = entry(esp, "b.conf", "sort-key b\ninitrd /good.img\ninitrd /bad.img");
    let esp = entry(esp, "c.conf", "sort-key c\ndevicetree /bad.dtb");
    let good = "sort-key d\noptions quiet\ninitrd /good.img\ndevicetree /good.dtb";
    let esp = entry(esp, "d+3.conf", good);
    let files = ["bad.img", "bad.dtb", "good.img", "good.dtb"];
    let entries =
        ["a+3.conf", "b.conf", "c.conf", "d+3.conf"].map(|file| format!("loader/entries/{file}"));
    let files: Vec<&str> = files.into_iter().chain(entries.iter().map(String::as_str)).collect();
    let mut esp = sealed(esp, &files);
    change(&mut esp, "loader/entries/a+3.conf", "linux /kernel.efi\nsort-key a\noptions evil");
    change(&mut esp, "bad.img", "INITRD");
    change(&mut esp, "bad.dtb", "a changed one");
    let esp = entry(esp, "0.conf", "sort-key 0\noptions new");
    let mut machine = Machine::new(architecture(), &[esp]);
    machine.arguments.extend(
        ["-smbios", "type=11,value=io.systemd.boot.kernel-cmdline-extra=from.host=1"]
            .map(String::from),
    );
    let said = machine.start().finish();

    assert_eq!(said.started(), ["\\kernel.efi"]);
    assert_eq!(said.get(0, "options"), Some("quiet"));
    let initrd = [&[3; (1 << 20) + 5][..], &[0; 3]].concat();
    assert_eq!(said.get(0, "initrd"), Some(&*format!("{} {}", initrd.len(), hash(&initrd))));
    assert_eq!(said.get(0, "devicetree"), Some(&*hex(b"another ")));
    let report = report(&said, 0);
    assert_eq!((&*report.entry, report.counted), ("d.conf", Counted::Yes));
    let skipped: Vec<_> = report.skipped.iter().map(|(entry, _)| entry.as_str()).collect();
    assert_eq!(skipped, ["0.conf", "a.conf", "b.conf", "c.conf"]);
    assert!(report.skipped.iter().all(|(_, why)| why.contains("not one of the signed files")));
    // Nothing of an entry that is refused is changed.
    let left = disk::list(&machine.disks[0], 0, "loader/entries");
    assert_eq!(left, ["0.conf", "a+3.conf", "b.conf", "c.conf", "d+2-1.conf"]);
}

#[test]
fn starts_nothing_with_a_list_that_was_changed() {
    let esp = entry(esp("timeout 0"), "a.conf", "title Alpha\noptions quiet");
    let mut esp = sealed(esp, &["loader/entries/a.conf"]);
    let list = esp.files.iter().find(|(path, _)| path.ends_with(".sums")).unwrap().0.clone();
    change(&mut esp, &list, &format!("{}  loader/entries/a.conf\n", hash(b"else")));
    let machine = Machine::new(architecture(), &[esp]);
    let mut running = machine.start();
    running.wait_for("The list of signed files was changed");
    // There is no way around it by hand.
    running.press("e");
    running.press("ret");
    running.wait_for("The list of signed files was changed");
    let output = running.output();
    assert!(!output.contains("probe: ") && !output.contains("quiet|"), "{output}");
}
