// SPDX-License-Identifier: MIT OR Apache-2.0
//! How much memory a graphics card has. wgpu doesn't say, so the system is
//! asked: what it says of the card decides no more than a default.

/// The memory of the card wgpu calls `name`, in bytes, where the system
/// tells: the driver's registry key on Windows, and amdgpu's file on Linux.
/// It may start a program, so don't call it where a frame is drawn.
#[must_use]
pub fn card_memory(name: &str) -> Option<u64> {
    system(name).filter(|b| *b > 0)
}

#[cfg(windows)]
fn system(name: &str) -> Option<u64> {
    use std::os::windows::process::CommandExt as _;
    // The display adapters' class.
    const KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let root = std::env::var_os("SystemRoot")?;
    let reg = std::path::Path::new(&root).join("System32").join("reg.exe");
    // The two values alone: all that a driver keeps there takes seconds.
    let ask = |value: &str| -> Option<String> {
        let mut c = std::process::Command::new(&reg);
        // No console window of its own.
        c.args(["query", KEY, "/s", "/v", value]).creation_flags(0x0800_0000);
        let out = c.stdin(std::process::Stdio::null()).output().ok()?;
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    };
    of_registry(&(ask(NAME)? + &ask(SIZE)?), name)
}

#[cfg(target_os = "linux")]
fn system(_: &str) -> Option<u64> {
    let cards = std::fs::read_dir("/sys/class/drm").ok()?;
    let read = |e: std::fs::DirEntry| {
        std::fs::read_to_string(e.path().join("device/mem_info_vram_total")).ok()?.trim().parse().ok()
    };
    cards.flatten().filter_map(read).max()
}

#[cfg(not(any(windows, target_os = "linux")))]
fn system(_: &str) -> Option<u64> {
    None
}

/// The values that hold a card's name and its memory.
#[cfg_attr(not(windows), allow(dead_code))]
const NAME: &str = "DriverDesc";
#[cfg_attr(not(windows), allow(dead_code))]
const SIZE: &str = "HardwareInformation.qwMemorySize";

/// The memory of the card called `name` in what `reg query` prints: each
/// adapter's key, then the value asked for.
#[cfg_attr(not(windows), allow(dead_code))]
fn of_registry(text: &str, name: &str) -> Option<u64> {
    let (mut key, mut ours, mut sizes) = ("", Vec::new(), Vec::new());
    for line in text.lines().map(str::trim) {
        if line.starts_with("HKEY") {
            key = line;
            continue;
        }
        let mut parts = line.splitn(3, "    ");
        let (Some(value), Some(_), Some(data)) = (parts.next(), parts.next(), parts.next()) else { continue };
        if value == NAME && data == name {
            ours.push(key);
        } else if value == SIZE
            && let Ok(b) = u64::from_str_radix(data.trim_start_matches("0x"), 16)
        {
            sizes.push((key, b));
        }
    }
    sizes.iter().filter(|(k, _)| ours.contains(k)).map(|(_, b)| *b).max()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_registry_gives_the_named_cards_memory() {
        let text = [
            "",
            "HKEY_LOCAL_MACHINE\\SYSTEM\\x\\0000",
            "    DriverDesc    REG_SZ    Small Graphics",
            "",
            "HKEY_LOCAL_MACHINE\\SYSTEM\\x\\0001",
            "    DriverDesc    REG_SZ    Big Card 24 GB",
            "",
            "End of search: 2 match(es) found.",
            "",
            "HKEY_LOCAL_MACHINE\\SYSTEM\\x\\0001",
            "    HardwareInformation.qwMemorySize    REG_QWORD    0x5f8f00000",
        ]
        .join("\r\n");
        assert_eq!(of_registry(&text, "Big Card 24 GB"), Some(0x5_f8f0_0000));
        assert_eq!(of_registry(&text, "Small Graphics"), None);
        assert_eq!(of_registry(&text, "Another"), None);
        assert_eq!(of_registry("", "Another"), None);
    }

    /// What this machine says, for a look: not every one tells.
    #[test]
    fn this_machines_card() {
        if let Ok(g) = crate::Gpu::open() {
            println!("{} ({}): {:?}", g.name, g.backend, card_memory(&g.name));
        }
    }
}
