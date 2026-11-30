//! The title's hang watchdog, turned off.
//!
//! The title's build 1.0.2.1 runs a watchdog thread (+0x2215a60) that wakes
//! once a second and looks at 64 slots of check-in times. When a slot's
//! thread has not checked in for 300 s (the float at +0x6159e20, loaded once
//! into xmm7 at +0x2215ae2) it calls the crash handler registered last (the
//! one at +0x23cf620 writes the reason "GPU Loc Sig") and then writes to
//! address 0 itself (+0x2215c35). Both addresses are the title's most common
//! end on the macOS host: at about one frame a second, with the Mac
//! swapping, a thread can stay out for five minutes without being stuck.
//!
//! The same thread also counts down from 30 each second the main loop's
//! heartbeat (+0x71b6338) has not moved, and ends the title the same way at
//! zero (+0x2215c6e in one of its two loops, +0x2215d82 in the other): one
//! frame of more than 30 s is enough, which a swapping Mac gives.
//!
//! `VICTORY_HANG_WATCHDOG=off` points the 300 s load at the largest float
//! (+0x615a614 in the title's read-only data), so no wait reaches it, and
//! drops the jump taken at zero after each countdown's `dec ebp`, so the
//! count goes on below zero. The 300 itself is read by more than ninety
//! other instructions and is left alone. A real deadlock then hangs instead
//! of ending.
//!
//! Only offsets and short byte patterns of the build are stored here
//! (docs/asset-policy.md).

/// The switch.
pub const SWITCH: &str = "VICTORY_HANG_WATCHDOG";

/// `vmovss xmm7, [rip + 0x3f44336]`, whose displacement counts from its end.
const SITE: (u32, [u8; 8]) = (0x0221_5ae2, [0xc5, 0xfa, 0x10, 0x3d, 0x36, 0x43, 0xf4, 0x03]);
/// The 300 s the load reads, as the file holds it.
const STOCK: (u32, [u8; 4]) = (0x0615_9e20, 300f32.to_le_bytes());
/// `f32::MAX` in the title's read-only data.
const NEVER: (u32, [u8; 4]) = (0x0615_a614, f32::MAX.to_le_bytes());

/// The jumps to the end taken when a heartbeat countdown reaches zero
/// (`dec ebp; je +4`), and the `nop`s that replace them.
const COUNTDOWNS: [(u32, [u8; 2]); 2] = [(0x0221_5c70, [0x74, 0x04]), (0x0221_5d84, [0x74, 0x04])];
const NOPS: [u8; 2] = [0x90, 0x90];

/// Whether the switch's value asks for the watchdog to be off.
pub fn wanted(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim().eq_ignore_ascii_case("off"))
}

/// The load's bytes pointed at [`NEVER`], given the bytes now at the load
/// and at both constants; says why if any is not what this was written for.
fn retargeted(site: [u8; 8], stock: [u8; 4], never: [u8; 4]) -> Result<[u8; 8], &'static str> {
    if site != SITE.1 || stock != STOCK.1 || never != NEVER.1 {
        return Err("not the build it was written for");
    }
    let mut out = SITE.1;
    out[4..].copy_from_slice(&NEVER.0.wrapping_sub(SITE.0 + 8).to_le_bytes());
    Ok(out)
}

/// Turns the watchdog of the image mapped at `base` off. Before any title
/// thread runs.
pub fn patch(base: u64) -> Result<(), &'static str> {
    use victory_platform::mem::{self, Protect};
    let at = |rva: u32| (base + u64::from(rva)) as *mut u8;
    // SAFETY: the image is mapped; the site is in its code, the constants in
    // its read-only data.
    let bytes = unsafe {
        retargeted(*(at(SITE.0) as *const [u8; 8]), *(at(STOCK.0) as *const [u8; 4]), *(at(NEVER.0) as *const [u8; 4]))?
    };
    for (rva, stock) in COUNTDOWNS {
        // SAFETY: as above.
        if unsafe { *(at(rva) as *const [u8; 2]) } != stock {
            return Err("not the build it was written for (a countdown's jump differs)");
        }
    }
    let page = mem::page_size() as u64;
    let writes = [(SITE.0, &bytes[..]), (COUNTDOWNS[0].0, &NOPS[..]), (COUNTDOWNS[1].0, &NOPS[..])];
    // SAFETY: the title's code, before any title thread runs; each page is
    // opened, written, and given its protection back.
    unsafe {
        for (rva, b) in writes {
            let start = (at(rva) as u64) & !(page - 1);
            let len = ((at(rva) as u64 + b.len() as u64).div_ceil(page) * page - start) as usize;
            let old = mem::protect(start as *mut u8, len, Protect::READ_WRITE_EXECUTE)
                .map_err(|_| "the title's code could not be made writable")?;
            std::ptr::copy_nonoverlapping(b.as_ptr(), at(rva), b.len());
            let _ = mem::protect(start as *mut u8, len, old);
            mem::flush_icache(at(rva), b.len());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_off_turns_it_off() {
        assert!(wanted(Some("off")) && wanted(Some(" OFF ")));
        for v in [None, Some(""), Some("0"), Some("on"), Some("300")] {
            assert!(!wanted(v), "{v:?}");
        }
    }

    /// The stock load reads the 300 s; the patched one reads `f32::MAX`.
    #[test]
    fn the_load_moves_from_the_stock_wait_to_the_largest_float() {
        let disp = |b: [u8; 8]| u32::from_le_bytes(b[4..].try_into().unwrap());
        assert_eq!(SITE.0 + 8 + disp(SITE.1), STOCK.0);
        let out = retargeted(SITE.1, STOCK.1, NEVER.1).unwrap();
        assert_eq!(out[..4], SITE.1[..4]);
        assert_eq!(SITE.0 + 8 + disp(out), NEVER.0);
        assert!(retargeted([0; 8], STOCK.1, NEVER.1).is_err());
        assert!(retargeted(SITE.1, [0; 4], NEVER.1).is_err());
        assert!(retargeted(SITE.1, STOCK.1, [0; 4]).is_err());
    }
}
