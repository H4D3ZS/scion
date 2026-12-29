//! Process memory and CPU time, for the DevTools HUD and the motion acceptance report.

/// Physical memory footprint of this process (`task_vm_info.phys_footprint`), `0` if unavailable.
#[must_use]
pub fn phys_footprint_bytes() -> u64 {
    const TASK_VM_INFO: i32 = 22;
    // Large enough for every revision of `task_vm_info`; the kernel fills what it knows.
    let mut info = [0u64; 64];
    let mut count: u32 = (std::mem::size_of_val(&info) / 4) as u32;
    unsafe extern "C" {
        static mach_task_self_: u32;
        fn task_info(task: u32, flavor: i32, info: *mut i32, count: *mut u32) -> i32;
    }
    // SAFETY: `info` is a writable buffer of `count` natural_t words; `mach_task_self_` is the
    // process's task port, initialized by libSystem before `main`.
    let kr = unsafe { task_info(mach_task_self_, TASK_VM_INFO, info.as_mut_ptr().cast(), &mut count) };
    // `phys_footprint` sits at byte offset 144 (word 18) in every revision that has it.
    if kr == 0 && count as usize * 4 >= 152 { info[18] } else { 0 }
}

/// CPU time this process has used, in microseconds, across every thread
/// (`clock_gettime(CLOCK_PROCESS_CPUTIME_ID)`); `0` if unavailable.
#[must_use]
pub fn cpu_time_us() -> u64 {
    /// Apple's `_CLOCK_PROCESS_CPUTIME_ID`.
    const PROCESS_CPUTIME: i32 = 12;
    #[repr(C)]
    struct Timespec {
        secs: i64,
        nanos: i64,
    }
    unsafe extern "C" {
        fn clock_gettime(clock: i32, out: *mut Timespec) -> i32;
    }
    let mut ts = Timespec { secs: 0, nanos: 0 };
    // SAFETY: `ts` is a live, writable `timespec` the call only writes through.
    if unsafe { clock_gettime(PROCESS_CPUTIME, &raw mut ts) } != 0 {
        return 0;
    }
    (ts.secs.max(0) as u64) * 1_000_000 + (ts.nanos.max(0) as u64) / 1_000
}

/// Turns two CPU-time readings and the wall time between them into thousandths of one core
/// (`1000` = one core fully busy); `0` when no time passed or a reading failed.
#[must_use]
pub fn cpu_permille(previous_us: u64, now_us: u64, wall_us: u64) -> u16 {
    if wall_us == 0 || previous_us == 0 || now_us < previous_us {
        return 0;
    }
    u16::try_from((now_us - previous_us) * 1_000 / wall_us).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use super::cpu_permille;

    #[test]
    fn cpu_use_is_thousandths_of_one_core() {
        // Half a millisecond of CPU over a 120Hz frame: 8.333ms, so 6% of one core.
        assert_eq!(cpu_permille(1_000, 1_500, 8_333), 60);
        // Two threads both busy for the whole interval.
        assert_eq!(cpu_permille(1, 16_668, 8_334), 1_999);
        assert_eq!(cpu_permille(1_000, 1_500, 0), 0, "no wall time, no rate");
        assert_eq!(cpu_permille(0, 500, 8_333), 0, "no earlier reading to measure from");
        assert_eq!(cpu_permille(900, 500, 8_333), 0, "a clock that went backwards");
    }
}
