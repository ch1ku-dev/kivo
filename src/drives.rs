#[derive(Debug, Clone, PartialEq)]
pub struct DriveInfo {
    pub root: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub used_bytes: u64,
    pub usage_ratio: f32,
}

impl DriveInfo {
    pub fn from_capacity(root: String, total_bytes: u64, free_bytes: u64) -> Self {
        let (used_bytes, usage_ratio) = compute_usage(total_bytes, free_bytes);
        Self {
            root,
            total_bytes,
            free_bytes,
            used_bytes,
            usage_ratio,
        }
    }
}

/// Computes `(used_bytes, usage_ratio)` safely without panicking or underflowing.
///
/// Edge cases:
/// - `total_bytes == 0` -> `(0, 0.0)`
/// - `free_bytes > total_bytes` -> `(0, 0.0)`
pub fn compute_usage(total_bytes: u64, free_bytes: u64) -> (u64, f32) {
    if total_bytes == 0 {
        return (0, 0.0);
    }
    let used_bytes = total_bytes.saturating_sub(free_bytes);
    let ratio = (used_bytes as f64 / total_bytes as f64).clamp(0.0, 1.0) as f32;
    (used_bytes, ratio)
}

/// Formats a byte count using binary IEC units (`B`, `KiB`, `MiB`, `GiB`, `TiB`, `PiB`).
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }

    let mut value = bytes as f64;
    let mut unit_index = 0usize;
    while value >= 1024.0 && unit_index < UNITS.len() - 1 {
        value /= 1024.0;
        unit_index += 1;
    }

    if value >= 10.0 {
        format!("{value:.1} {}", UNITS[unit_index])
    } else {
        format!("{value:.2} {}", UNITS[unit_index])
    }
}

/// Enumerates accessible logical drives on Windows using `GetLogicalDrives` and
/// `GetDiskFreeSpaceExW`. Drives that fail to report capacity (e.g. empty optical,
/// locked, or disconnected drives) are skipped gracefully.
#[cfg(windows)]
pub fn list_drives() -> Vec<DriveInfo> {
    use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetLogicalDrives};

    let mut drives = Vec::new();
    // SAFETY: `GetLogicalDrives` takes no arguments and returns a bitmask (0 on failure).
    let mask = unsafe { GetLogicalDrives() };
    if mask == 0 {
        return drives;
    }

    for bit in 0..26u8 {
        if (mask & (1u32 << bit)) == 0 {
            continue;
        }

        let letter = (b'A' + bit) as char;
        let root = format!("{letter}:\\");
        let wide_root: [u16; 4] = [u16::from(b'A' + bit), u16::from(b':'), u16::from(b'\\'), 0];

        let mut free_available: u64 = 0;
        let mut total_bytes: u64 = 0;
        let mut total_free_bytes: u64 = 0;

        // SAFETY: `wide_root` is a valid null-terminated UTF-16 string and all out-pointers
        // reference valid initialized stack `u64` values.
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide_root.as_ptr(),
                &mut free_available,
                &mut total_bytes,
                &mut total_free_bytes,
            )
        };

        if ok == 0 {
            continue;
        }

        drives.push(DriveInfo::from_capacity(
            root,
            total_bytes,
            total_free_bytes,
        ));
    }

    drives
}

#[cfg(not(windows))]
pub fn list_drives() -> Vec<DriveInfo> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_bytes_zero_and_small_values() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1), "1 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1023), "1023 B");
    }

    #[test]
    fn format_bytes_binary_units() {
        assert_eq!(format_bytes(1024), "1.00 KiB");
        assert_eq!(format_bytes(1536), "1.50 KiB");
        assert_eq!(format_bytes(10 * 1024), "10.0 KiB");
        assert_eq!(format_bytes(1024 * 1024), "1.00 MiB");
        assert_eq!(format_bytes(250 * 1024 * 1024), "250.0 MiB");
        assert_eq!(format_bytes(1024_u64.pow(3)), "1.00 GiB");
        assert_eq!(format_bytes(1024_u64.pow(4)), "1.00 TiB");
        assert_eq!(format_bytes(2 * 1024_u64.pow(5)), "2.00 PiB");
    }

    #[test]
    fn usage_ratio_handles_zero_total() {
        let (used, ratio) = compute_usage(0, 0);
        assert_eq!(used, 0);
        assert_eq!(ratio, 0.0);

        let (used, ratio) = compute_usage(0, 1024);
        assert_eq!(used, 0);
        assert_eq!(ratio, 0.0);
    }

    #[test]
    fn usage_ratio_handles_free_greater_than_total() {
        let (used, ratio) = compute_usage(1000, 1500);
        assert_eq!(used, 0);
        assert_eq!(ratio, 0.0);
    }

    #[test]
    fn usage_ratio_normal_and_boundary_cases() {
        let (used, ratio) = compute_usage(1000, 1000);
        assert_eq!(used, 0);
        assert_eq!(ratio, 0.0);

        let (used, ratio) = compute_usage(1000, 0);
        assert_eq!(used, 1000);
        assert_eq!(ratio, 1.0);

        let (used, ratio) = compute_usage(1000, 250);
        assert_eq!(used, 750);
        assert!((ratio - 0.75).abs() < 1e-6);
    }

    #[test]
    fn drive_info_from_capacity_populates_fields() {
        let info = DriveInfo::from_capacity("C:\\".to_owned(), 2000, 500);
        assert_eq!(info.root, "C:\\");
        assert_eq!(info.total_bytes, 2000);
        assert_eq!(info.free_bytes, 500);
        assert_eq!(info.used_bytes, 1500);
        assert!((info.usage_ratio - 0.75).abs() < 1e-6);
    }
}
