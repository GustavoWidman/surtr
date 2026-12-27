//! The time since the processor started to count, which the running system compares its own to.

use core::{
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use uefi::boot;

/// The steps that the processor counts in a second.
static RATE: AtomicU64 = AtomicU64::new(0);

/// The microseconds since the processor started to count.
pub fn now() -> u64 {
    let rate = match RATE.load(Ordering::Relaxed) {
        0 => {
            let rate = rate().max(1);
            RATE.store(rate, Ordering::Relaxed);
            rate
        }
        rate => rate,
    };
    (u128::from(count()) * 1_000_000 / u128::from(rate)) as u64
}

/// Does nothing for so many microseconds.
pub fn wait(microseconds: u64) {
    boot::stall(Duration::from_micros(microseconds));
}

#[cfg(target_arch = "x86_64")]
fn count() -> u64 {
    // SAFETY: Every x86_64 processor has this instruction.
    unsafe { core::arch::x86_64::_rdtsc() }
}

#[cfg(target_arch = "x86_64")]
fn rate() -> u64 {
    use core::arch::x86_64::__cpuid;

    // Intel processors say how their counter relates to a crystal, and most say how fast that is.
    if __cpuid(0).eax >= 0x15 {
        let ratio = __cpuid(0x15);
        if ratio.eax != 0 && ratio.ebx != 0 && ratio.ecx != 0 {
            return u64::from(ratio.ecx) * u64::from(ratio.ebx) / u64::from(ratio.eax);
        }
    }
    // The firmware can wait for a while by a clock of its own, at a precision of about 1 µs.
    const WAIT: u64 = 500;
    let start = count();
    wait(WAIT);
    (count() - start) * (1_000_000 / WAIT)
}

#[cfg(target_arch = "aarch64")]
fn count() -> u64 {
    let count: u64;
    // SAFETY: Reading the counter has no effect. EFI programs may read it.
    unsafe {
        core::arch::asm!("isb", "mrs {}, cntvct_el0", out(reg) count, options(nomem, nostack))
    };
    count
}

#[cfg(target_arch = "aarch64")]
fn rate() -> u64 {
    let rate: u64;
    // SAFETY: As above.
    unsafe { core::arch::asm!("mrs {}, cntfrq_el0", out(reg) rate, options(nomem, nostack)) };
    rate
}
