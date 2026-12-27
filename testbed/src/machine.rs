//! Virtual machines with UEFI, which QEMU runs.

use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};

use crate::disk::{self, Partition};

/// A processor architecture that UEFI runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Architecture {
    X64,
    Aa64,
}

impl Architecture {
    /// The one of this computer, which can run machines of it at full speed.
    pub fn native() -> Architecture {
        if cfg!(target_arch = "aarch64") { Architecture::Aa64 } else { Architecture::X64 }
    }

    /// Its name in the names of EFI files.
    pub fn name(self) -> &'static str {
        match self {
            Architecture::X64 => "x64",
            Architecture::Aa64 => "aa64",
        }
    }

    /// The file that firmware starts when nothing says otherwise.
    pub fn fallback(self) -> String {
        format!("EFI/BOOT/BOOT{}.EFI", self.name().to_uppercase())
    }

    fn machine(self) -> &'static str {
        match self {
            Architecture::X64 => "x86_64",
            Architecture::Aa64 => "aarch64",
        }
    }

    /// A program of this workspace, built for it. The directory in `SURTR_PROGRAMS` has them if
    /// it's set. Cargo builds them otherwise.
    pub fn program(self, name: &str) -> Vec<u8> {
        let target = format!("{}-unknown-uefi", self.machine());
        if let Some(directory) = std::env::var_os("SURTR_PROGRAMS") {
            let path = Path::new(&directory).join(format!("{name}{}.efi", self.name()));
            return fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        }
        // Tests ask for the same file at once, and Cargo replaces it.
        static CARGO: Mutex<()> = Mutex::new(());
        let _one_at_a_time = CARGO.lock();
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let built = Command::new(std::env::var_os("CARGO").unwrap_or("cargo".into()))
            .current_dir(workspace)
            .args(["build", "--quiet", "--release", "--target", &target, "--package", name])
            .args(["--target-dir", "target/firmware"])
            .status()
            .unwrap();
        assert!(built.success());
        let path = format!("target/firmware/{target}/release/{name}.efi");
        fs::read(workspace.join(path)).unwrap()
    }
}

/// A machine that is turned off.
pub struct Machine {
    architecture: Architecture,
    directory: PathBuf,
    /// Its disks. The firmware starts from the first.
    pub disks: Vec<PathBuf>,
    /// More arguments for QEMU.
    pub arguments: Vec<String>,
    /// Whether anything may be written to the disks.
    pub writable: bool,
    /// How many of the disks the firmware is told to start from. It doesn't look for any others
    /// then, as one that wants to be quick. If it's told of none, it looks for all disks, and
    /// keeps to its own boot order.
    pub told: usize,
    /// Whether there is a serial port, which the firmware shows its console on as well.
    pub serial: bool,
    /// The files with another firmware's code and with its first variables.
    pub firmware: Option<(PathBuf, PathBuf)>,
}

impl Machine {
    /// A machine with a disk that has these partitions. What it keeps is in a directory of its
    /// own, named after the test that runs.
    pub fn new(architecture: Architecture, partitions: &[Partition]) -> Machine {
        let name = thread::current().name().unwrap_or("main").replace("::", "-");
        Machine::named(&name, architecture, partitions)
    }

    /// A machine whose directory has this name, for a thread that has more than one.
    pub fn named(name: &str, architecture: Architecture, partitions: &[Partition]) -> Machine {
        let directory = std::env::temp_dir().join(format!("surtr-{}-{name}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let mut machine = Machine {
            architecture,
            directory,
            disks: Vec::new(),
            arguments: Vec::new(),
            writable: true,
            told: usize::MAX,
            serial: true,
            firmware: None,
        };
        machine.add_disk(partitions);
        machine
    }

    /// Adds one more disk.
    pub fn add_disk(&mut self, partitions: &[Partition]) {
        let path = self.directory.join(format!("disk{}", self.disks.len()));
        disk::write(&path, partitions).unwrap();
        self.disks.push(path);
    }

    /// Turns the machine on.
    pub fn start(&self) -> Running {
        let name = format!("qemu-system-{}", self.architecture.machine());
        let program = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .map(|directory| directory.join(&name))
            .find(|path| path.exists())
            .unwrap_or_else(|| panic!("{name} is not installed"));
        // The firmware that comes with QEMU checks itself, and stops at what a real one may let
        // pass.
        let firmware = fs::canonicalize(&program).unwrap();
        let firmware = firmware.ancestors().nth(2).unwrap().join("share/qemu");
        let (code, variables, machine) = match self.architecture {
            Architecture::X64 => ("edk2-x86_64-code.fd", "edk2-i386-vars.fd", "q35"),
            Architecture::Aa64 => ("edk2-aarch64-code.fd", "edk2-arm-vars.fd", "virt"),
        };
        let (code, variables) = match &self.firmware {
            Some((code, variables)) => (code.clone(), variables.clone()),
            None => (firmware.join(code), firmware.join(variables)),
        };
        // It remembers the EFI variables from one start to the next.
        let kept = self.directory.join("variables");
        if !kept.exists() {
            let empty = fs::read(variables).unwrap();
            fs::write(&kept, empty).unwrap();
        }
        let serial = self.directory.join("serial");
        File::create(&serial).unwrap();

        let mut command = Command::new(program);
        let native = self.architecture == Architecture::native();
        let accelerator = match () {
            () if native && cfg!(target_os = "macos") => "hvf",
            () if native && Path::new("/dev/kvm").exists() => "kvm",
            () => "tcg",
        };
        command
            .args(["-accel", accelerator, "-cpu", "max", "-machine", machine, "-m", "512"])
            .args(["-display", "none", "-no-user-config", "-nodefaults", "-qmp", "stdio"])
            .args(["-run-with", "exit-with-parent=on"])
            .arg("-drive")
            .arg(format!("if=pflash,format=raw,readonly=on,file={}", code.display()))
            .arg("-drive")
            .arg(format!("if=pflash,format=raw,file={}", kept.display()))
            .args(["-device", "qemu-xhci", "-device", "usb-kbd"])
            .args(match self.architecture {
                Architecture::X64 => ["-device", "VGA,xres=1920,yres=1080"],
                Architecture::Aa64 => ["-device", "virtio-gpu-pci,xres=1920,yres=1080"],
            });
        if self.serial {
            command.arg("-serial").arg(format!("file:{}", serial.display()));
        }
        for (index, path) in self.disks.iter().enumerate() {
            let read_only = if self.writable { "off" } else { "on" };
            command
                .arg("-drive")
                .arg(format!(
                    "if=none,format=raw,id=disk{index},readonly={read_only},file={}",
                    path.display()
                ))
                .arg("-device")
                .arg(if index < self.told {
                    format!("virtio-blk-pci,drive=disk{index},bootindex={index}")
                } else {
                    format!("virtio-blk-pci,drive=disk{index}")
                });
        }
        command.args(&self.arguments);
        let mut child =
            command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("QEMU starts");
        let commands = child.stdin.take().unwrap();
        let answers = BufReader::new(child.stdout.take().unwrap());
        let directory = self.directory.clone();
        let kvm = accelerator == "kvm";
        let mut running = Running { child, commands, answers, serial, directory, kvm, seen: 0 };
        running.answer();
        running.ask("qmp_capabilities", "{}");
        running
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        // What's left of a test that failed helps to find out why.
        if !thread::panicking() {
            let _ = fs::remove_dir_all(&self.directory);
        }
    }
}

/// A machine that is turned on.
pub struct Running {
    child: Child,
    commands: ChildStdin,
    answers: BufReader<std::process::ChildStdout>,
    serial: PathBuf,
    directory: PathBuf,
    /// Whether KVM runs its processor.
    kvm: bool,
    /// How much of what it said was waited for.
    seen: usize,
}

/// Emulated machines on a busy computer take a while.
const PATIENCE: Duration = Duration::from_secs(120);

/// How long a machine may say nothing before it is woken.
const QUIET: Duration = Duration::from_secs(2);

impl Running {
    /// The next answer of QEMU, or nothing if it ended.
    fn next_answer(&mut self) -> Option<String> {
        loop {
            let mut line = String::new();
            if self.answers.read_line(&mut line).unwrap() == 0 {
                return None;
            }
            // Events come in between.
            if !line.contains("\"event\"") {
                return Some(line);
            }
        }
    }

    fn answer(&mut self) -> String {
        match self.next_answer() {
            Some(answer) => answer,
            None => panic!("QEMU ended. The machine said:\n{}", self.output()),
        }
    }

    fn ask(&mut self, command: &str, arguments: &str) {
        let line = format!("{{\"execute\":\"{command}\",\"arguments\":{arguments}}}\n");
        self.commands.write_all(line.as_bytes()).unwrap();
        let answer = self.answer();
        assert!(answer.contains("\"return\""), "{answer}");
    }

    /// Presses keys at once, by the names that QEMU has for them.
    pub fn press(&mut self, keys: &str) {
        let keys: Vec<String> = keys
            .split('-')
            .map(|key| format!("{{\"type\":\"qcode\",\"data\":\"{key}\"}}"))
            .collect();
        self.ask("send-key", &format!("{{\"keys\":[{}],\"hold-time\":20}}", keys.join(",")));
        thread::sleep(Duration::from_millis(60));
    }

    /// Presses a key again and again until `text` is on the serial port.
    pub fn hold(&mut self, key: &str, text: &str) {
        let start = Instant::now();
        while !self.output().contains(text) {
            assert!(
                start.elapsed() < PATIENCE,
                "The machine never said {text:?}. It said:\n{}",
                self.output()
            );
            self.press(key);
        }
    }

    /// Types a text of small letters, digits and a few signs.
    pub fn type_text(&mut self, text: &str) {
        for character in text.chars() {
            match character {
                ' ' => self.press("spc"),
                '=' => self.press("equal"),
                ':' => self.press("shift-semicolon"),
                '-' => self.press("minus"),
                'A'..='Z' => self.press(&format!("shift-{}", character.to_ascii_lowercase())),
                _ => self.press(&character.to_string()),
            }
        }
    }

    /// What the screen shows.
    pub fn screenshot(&mut self) -> Picture {
        self.screendump("")
    }

    /// What the screen of the graphics card with this id shows.
    pub fn screenshot_of(&mut self, card: &str) -> Picture {
        self.screendump(&format!(",\"device\":\"{card}\""))
    }

    fn screendump(&mut self, which: &str) -> Picture {
        let path = self.directory.join("screen.ppm");
        self.ask("screendump", &format!("{{\"filename\":\"{}\"{which}}}", path.display()));
        Picture::parse(&fs::read(path).unwrap())
    }

    /// Everything that was written to the serial port.
    pub fn output(&self) -> String {
        String::from_utf8_lossy(&fs::read(&self.serial).unwrap()).into_owned()
    }

    /// Looks again and again until there is something to see, or patience ends.
    fn look<T>(&mut self, mut see: impl FnMut(&mut Running) -> Option<T>) -> Option<T> {
        let start = Instant::now();
        let mut said = (start, 0);
        while start.elapsed() < PATIENCE {
            if let Some(seen) = see(self) {
                return Some(seen);
            }
            let length = fs::metadata(&self.serial).unwrap().len();
            if length != said.1 {
                said = (Instant::now(), length);
            } else if self.kvm && said.0.elapsed() > QUIET {
                self.wake();
                said.0 = Instant::now();
            }
            thread::sleep(Duration::from_millis(20));
        }
        None
    }

    /// Asks for the state of the processor. After a restart, QEMU 11.1 can leave a processor of
    /// KVM asleep until something does.
    fn wake(&mut self) {
        let ask =
            r#"{"execute":"human-monitor-command","arguments":{"command-line":"info registers"}}"#;
        // The machine may turn itself off meanwhile.
        if writeln!(self.commands, "{ask}").is_ok() {
            self.next_answer();
        }
    }

    /// Waits until `text` is on the serial port, after what it waited for before.
    pub fn wait_for(&mut self, text: &str) {
        let found = self.look(|machine| {
            // In this order, so that what it says last counts.
            let ended = machine.ended();
            let output = machine.output();
            let rest = output.get(machine.seen..).unwrap_or_default();
            match rest.find(text) {
                Some(at) => Some(Some(machine.seen + at + text.len())),
                None => ended.then_some(None),
            }
        });
        match found.flatten() {
            Some(end) => self.seen = end,
            None => panic!("The machine never said {text:?}. It said:\n{}", self.output()),
        }
    }

    /// Whether the machine has turned itself off.
    pub fn ended(&mut self) -> bool {
        self.child.try_wait().unwrap().is_some()
    }

    /// Waits until the machine turns itself off, and gives back what the probes said.
    pub fn finish(mut self) -> Said {
        if self.look(|machine| machine.ended().then_some(())).is_none() {
            panic!("The machine didn't turn itself off. It said:\n{}", self.output());
        }
        let mut rest = String::new();
        let _ = self.answers.read_to_string(&mut rest);
        Said::parse(&self.output())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What a screen shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Three bytes for each pixel.
    pub pixels: Vec<u8>,
}

impl Picture {
    /// Reads a PPM file: the kind, the size and the brightest value in front of the pixels.
    fn parse(file: &[u8]) -> Picture {
        let mut words = file.splitn(5, |byte| byte.is_ascii_whitespace());
        let mut word = || std::str::from_utf8(words.next().unwrap()).unwrap();
        assert_eq!(word(), "P6");
        let (width, height) = (word().parse().unwrap(), word().parse().unwrap());
        assert_eq!(word(), "255");
        Picture { width, height, pixels: words.next().unwrap().to_vec() }
    }

    /// Writes it as a PNG file.
    pub fn save(&self, path: &Path) {
        let file = File::create(path).unwrap();
        let mut encoder = png::Encoder::new(file, self.width, self.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.write_header().unwrap().write_image_data(&self.pixels).unwrap();
    }

    /// Whether there is nothing on it.
    pub fn is_black(&self) -> bool {
        self.pixels.iter().all(|&value| value == 0)
    }
}

/// What the probes said, one after the other.
#[derive(Clone, Debug)]
pub struct Said(pub Vec<Vec<String>>);

impl Said {
    fn parse(output: &str) -> Said {
        let mut probes: Vec<Vec<String>> = Vec::new();
        for line in output.lines().filter_map(|line| line.strip_prefix("probe: ")) {
            if line.starts_with("started ") {
                probes.push(Vec::new());
            }
            if let Some(probe) = probes.last_mut() {
                probe.push(line.trim_end().to_string());
            }
        }
        Said(probes)
    }

    /// The value that the probe of this place gave for `name`.
    pub fn get(&self, probe: usize, name: &str) -> Option<&str> {
        self.0.get(probe)?.iter().find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
    }

    /// The programs that ran.
    pub fn started(&self) -> Vec<&str> {
        self.0.iter().filter_map(|probe| probe.first()?.strip_prefix("started ")).collect()
    }
}
