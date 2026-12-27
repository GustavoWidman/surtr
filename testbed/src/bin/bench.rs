//! Compares how long boot loaders take to start the same Linux, in virtual machines.
//!
//! `bench <rounds> <directory> [loader]...` starts every loader, or only the ones named, once in
//! each round, so that all of them see the same noise. It writes every time to `samples.csv` and
//! the medians to `table.md`, with what each loader takes over the firmware starting Linux itself.
//!
//! The time begins when a stopwatch asks the firmware to load the loader, and ends when the
//! kernel's clock starts. Each loader has ten entries, shows no menu, and starts the first
//! one, which has an initrd. What differs is how it finds, reads and hands over these files.

use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use testbed::{
    disk::{ESP, Partition},
    machine::{Architecture, Machine},
};

/// The firmware starts Linux itself, which is the least that a start can take.
const NO_LOADER: &str = "no loader";
const ENTRIES: usize = 10;
const OPTIONS: &str = "quiet panic=-1";
/// What an initrd of a distribution weighs.
const INITRD: usize = 24 << 20;

struct Contender {
    name: &'static str,
    machine: Machine,
    said: PathBuf,
}

fn main() {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [rounds, directory, only @ ..] = arguments.as_slice() else {
        eprintln!("usage: bench <rounds> <directory> [loader]...");
        std::process::exit(2);
    };
    let rounds: usize = rounds.parse().expect("the rounds are a number");
    let directory = Path::new(directory);
    fs::create_dir_all(directory).unwrap();

    let loaders = [
        (NO_LOADER, kernel_itself()),
        ("surtr", entries("surtr", "timeout menu-disabled")),
        ("surtr, menu on a key", entries("surtr", "timeout 0")),
        ("systemd-boot", entries("systemd-boot", "timeout menu-disabled")),
        ("systemd-boot, menu on a key", entries("systemd-boot", "timeout 0")),
        ("GRUB", grub()),
        ("Limine", limine()),
        ("rEFInd", refind()),
    ];
    let contenders: Vec<Contender> = loaders
        .into_iter()
        .filter(|(name, _)| only.is_empty() || only.iter().any(|picked| picked == name))
        .enumerate()
        .map(|(index, (name, esp))| {
            let said = env::temp_dir().join(format!("surtr-bench-{}-{index}", std::process::id()));
            Contender { name, machine: machine(index, esp, &said), said }
        })
        .collect();

    let mut samples: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
    let mut lines = String::from("round,loader,milliseconds\n");
    // The first start isn't counted: the firmware writes its variables then.
    for round in 0..=rounds {
        // Each round begins with another loader, so none is always behind the same one.
        for index in 0..contenders.len() {
            let contender = &contenders[(index + round) % contenders.len()];
            let time = start(contender);
            println!("round {round}: {:28} {time:7.1} ms", contender.name);
            if round > 0 {
                samples.entry(contender.name).or_default().push(time);
                lines += &format!("{round},\"{}\",{time:.3}\n", contender.name);
            }
        }
    }
    fs::write(directory.join("samples.csv"), lines).unwrap();

    let mut table = String::from(
        "| loader | median | over no loader | fastest | slowest |\n|---|---:|---:|---:|---:|\n",
    );
    for Contender { name, .. } in &contenders {
        let times = &samples[name];
        // Compared within each round, as a computer that slows down slows all of them.
        let over = match samples.get(NO_LOADER) {
            Some(least) if *name != NO_LOADER => {
                let over: Vec<f64> =
                    times.iter().zip(least).map(|(time, least)| time - least).collect();
                format!("{:.1} ms", median(&over))
            }
            _ => String::new(),
        };
        let fastest = times.iter().copied().fold(f64::INFINITY, f64::min);
        let slowest = times.iter().copied().fold(0.0, f64::max);
        table += &format!(
            "| {name} | {:.1} ms | {over} | {fastest:.1} ms | {slowest:.1} ms |\n",
            median(times)
        );
    }
    fs::write(directory.join("table.md"), &table).unwrap();
    println!("\n{table}");
}

fn median(times: &[f64]) -> f64 {
    let mut times = times.to_vec();
    times.sort_by(f64::total_cmp);
    f64::midpoint(times[(times.len() - 1) / 2], times[times.len() / 2])
}

/// Turns the machine on, and gives back the milliseconds that its loader took.
fn start(contender: &Contender) -> f64 {
    fs::write(&contender.said, "").unwrap();
    let began = Instant::now();
    let mut running = contender.machine.start();
    while !running.ended() {
        if began.elapsed() > Duration::from_secs(60) {
            let picture = env::temp_dir().join("surtr-bench.ppm");
            fs::write(&picture, running.screenshot()).unwrap();
            let said = fs::read_to_string(&contender.said).unwrap();
            panic!("{} hangs, see {}. It said:\n{said}", contender.name, picture.display());
        }
        thread::sleep(Duration::from_millis(5));
    }
    let said = fs::read_to_string(&contender.said).unwrap();
    let value = |name: &str| -> f64 {
        let line = said.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix('='));
        line.unwrap_or_else(|| panic!("{} never said its {name}:\n{said}", contender.name))
            .parse()
            .unwrap()
    };
    (value("kernel") - value("start")) / value("rate") * 1e3
}

fn machine(index: usize, esp: Partition, said: &Path) -> Machine {
    let mut machine = Machine::named(&format!("bench-{index}"), Architecture::X64, &[esp]);
    machine.serial = false;
    // Built as for real computers, unlike the one that comes with QEMU.
    machine.firmware = env::var_os("SURTR_FIRMWARE").map(|directory| {
        let directory = Path::new(&directory);
        (directory.join("OVMF_CODE.fd"), directory.join("OVMF_VARS.fd"))
    });
    machine.arguments = [
        "-m",
        "2048",
        "-chardev",
        &format!("file,id=said,path={}", said.display()),
        "-device",
        "isa-debugcon,iobase=0xe9,chardev=said",
    ]
    .map(String::from)
    .to_vec();
    machine
}

fn file(name: &str) -> Vec<u8> {
    let directory = env::var_os("SURTR_RIVALS").expect("SURTR_RIVALS is set");
    let path = Path::new(&directory).join(name);
    fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The partition that they all have: the stopwatch, the loader, Linux and its initrd.
fn esp(loader: Vec<u8>, options: &str) -> Partition {
    Partition::new(ESP)
        .file(&Architecture::X64.fallback(), Architecture::X64.program("probe"))
        .file("EFI/loader/loader.efi", loader)
        .file("loader.txt", options)
        .file("linux", file("kernel"))
        .file("initrd", initrd())
}

/// Linux, which the firmware starts and which reads its initrd by itself.
fn kernel_itself() -> Partition {
    esp(file("kernel"), &format!("{OPTIONS} initrd=\\initrd"))
}

fn entries(loader: &str, settings: &str) -> Partition {
    let program = match loader {
        "surtr" => Architecture::X64.program("surtr"),
        _ => file("systemd-boot.efi"),
    };
    let esp = esp(program, "").file("loader/loader.conf", settings);
    (1..=ENTRIES).fold(esp, |esp, version| {
        let text = format!(
            "title Linux\nversion {version}\nsort-key linux\nlinux /linux\ninitrd /initrd\n\
             options {OPTIONS}\n"
        );
        esp.file(&format!("loader/entries/linux-{version}.conf"), text)
    })
}

fn grub() -> Partition {
    let entry = format!("menuentry Linux {{\nlinux /linux {OPTIONS}\ninitrd /initrd\n}}\n");
    let settings = format!("set timeout_style=hidden\nset timeout=0\n{}", entry.repeat(ENTRIES));
    esp(file("grub.efi"), "").file("grub/grub.cfg", settings)
}

fn limine() -> Partition {
    let entry = format!(
        "/Linux\nprotocol: linux\npath: boot():/linux\nmodule_path: boot():/initrd\n\
         cmdline: {OPTIONS}\n\n"
    );
    let settings = format!("timeout: 0\nquiet: yes\n\n{}", entry.repeat(ENTRIES));
    esp(file("limine.efi"), "").file("limine.conf", settings)
}

fn refind() -> Partition {
    let entry =
        format!("menuentry Linux {{\nloader /linux\ninitrd /initrd\noptions \"{OPTIONS}\"\n}}\n");
    let settings = format!(
        "timeout -1\nuse_nvram false\ntextonly true\nscanfor manual\n{}",
        entry.repeat(ENTRIES)
    );
    esp(file("refind.efi"), "").file("EFI/loader/refind.conf", settings)
}

/// An archive with a program that Linux starts, a console, and bytes that nothing can compress.
fn initrd() -> Vec<u8> {
    let mut state = 1u64;
    let payload = (0..INITRD / 8).flat_map(|_| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state.to_le_bytes()
    });
    let mut archive = Vec::new();
    let mut add = |name: &str, mode: u32, device: (u32, u32), bytes: &[u8]| {
        let size = bytes.len() as u32;
        let length = name.len() as u32 + 1;
        archive.extend_from_slice(b"070701");
        for number in [0, mode, 0, 0, 1, 0, size, 0, 0, device.0, device.1, length, 0] {
            archive.extend_from_slice(format!("{number:08x}").as_bytes());
        }
        archive.extend_from_slice(name.as_bytes());
        archive.push(0);
        archive.resize(archive.len().next_multiple_of(4), 0);
        archive.extend_from_slice(bytes);
        archive.resize(archive.len().next_multiple_of(4), 0);
    };
    add("dev", 0o040_755, (0, 0), &[]);
    add("dev/console", 0o020_600, (5, 1), &[]);
    add("init", 0o100_755, (0, 0), &file("init"));
    add("payload", 0o100_644, (0, 0), &payload.collect::<Vec<u8>>());
    add("TRAILER!!!", 0, (0, 0), &[]);
    archive
}
