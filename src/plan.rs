//! Guided partition-layout planning.
//!
//! Computes aligned partition layouts for a disk of a given size —
//! the planning half of partitioning (the editing half lives in
//! SigmaOS-gpart). Supports percentage, absolute-sector, and
//! "remaining space" sizing with 1 MiB alignment, like the guided
//! partitioning offered by Debian's installer.

use std::fmt;

/// Default alignment in 512-byte sectors (1 MiB).
pub const DEFAULT_ALIGN: u64 = 2048;
/// First usable LBA for an MBR layout (leave room for boot code).
pub const MBR_FIRST_USABLE: u64 = 2048;
/// First usable LBR for GPT (protective MBR + GPT header + entries).
pub const GPT_FIRST_USABLE: u64 = 2048;

/// How a partition's size is expressed in a recipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeSpec {
    /// Exact sector count.
    Sectors(u64),
    /// Percentage of usable disk space (0-100).
    Percent(u8),
    /// All remaining space after earlier partitions.
    Remaining,
}

/// One requested partition in a layout recipe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartSpec {
    /// Mount point or role name (e.g. `/`, `/boot`, `swap`).
    pub name: String,
    /// Filesystem type label (`ext4`, `vfat`, `swap`, …).
    pub fs: String,
    /// Size specification.
    pub size: SizeSpec,
    /// Whether the partition is bootable/active.
    pub bootable: bool,
}

/// A computed partition placement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedPart {
    pub name: String,
    pub fs: String,
    pub start_lba: u64,
    pub end_lba: u64,
    pub sectors: u64,
    pub size_bytes: u64,
    pub bootable: bool,
}

impl PlannedPart {
    /// Human-readable size at 512-byte sectors.
    pub fn size_human(&self) -> String {
        format_size(self.sectors * 512)
    }
}

/// Errors while planning a layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    /// Disk too small for the requested layout.
    DiskTooSmall,
    /// Percentages across partitions exceed 100%.
    PercentOverflow(u32),
    /// More than one `Remaining` partition in a recipe.
    MultipleRemaining,
    /// `Remaining` partition is not last.
    RemainingNotLast,
    /// Empty partition name.
    EmptyName,
    /// No partitions requested.
    EmptyRecipe,
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DiskTooSmall => write!(f, "disk too small for requested layout"),
            Self::PercentOverflow(t) => write!(f, "partition percentages total {t}% (>100)"),
            Self::MultipleRemaining => write!(f, "only one 'remaining' partition allowed"),
            Self::RemainingNotLast => write!(f, "'remaining' partition must be last"),
            Self::EmptyName => write!(f, "partition name must not be empty"),
            Self::EmptyRecipe => write!(f, "partition recipe is empty"),
        }
    }
}
impl std::error::Error for PlanError {}

fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    format!("{size:.1} {}", UNITS[unit])
}

fn align_up(lba: u64, align: u64) -> u64 {
    lba.div_ceil(align) * align
}

/// Compute a partition layout for a disk of `total_sectors` (512-byte
/// sectors), placing partitions consecutively from `first_usable` with
/// `align`-sector alignment.
pub fn plan_layout(
    total_sectors: u64,
    specs: &[PartSpec],
    first_usable: u64,
    align: u64,
) -> Result<Vec<PlannedPart>, PlanError> {
    if specs.is_empty() {
        return Err(PlanError::EmptyRecipe);
    }
    for s in specs {
        if s.name.trim().is_empty() {
            return Err(PlanError::EmptyName);
        }
    }
    let remaining_count = specs
        .iter()
        .filter(|s| s.size == SizeSpec::Remaining)
        .count();
    if remaining_count > 1 {
        return Err(PlanError::MultipleRemaining);
    }
    if remaining_count == 1 && specs.last().unwrap().size != SizeSpec::Remaining {
        return Err(PlanError::RemainingNotLast);
    }
    let percent_total: u32 = specs
        .iter()
        .map(|s| match s.size {
            SizeSpec::Percent(p) => p as u32,
            _ => 0,
        })
        .sum();
    if percent_total > 100 {
        return Err(PlanError::PercentOverflow(percent_total));
    }

    let usable = total_sectors.saturating_sub(first_usable);
    // Reserve space for fixed-size and percent partitions first.
    let fixed: u64 = specs
        .iter()
        .map(|s| match s.size {
            SizeSpec::Sectors(n) => n,
            SizeSpec::Percent(p) => usable * p as u64 / 100,
            SizeSpec::Remaining => 0,
        })
        .sum();
    let remaining_sectors = if remaining_count == 1 {
        usable.saturating_sub(fixed)
    } else {
        0
    };

    let mut out = Vec::with_capacity(specs.len());
    let mut cursor = align_up(first_usable, align);
    for (i, spec) in specs.iter().enumerate() {
        let sectors = match spec.size {
            SizeSpec::Sectors(n) => n,
            SizeSpec::Percent(p) => usable * p as u64 / 100,
            SizeSpec::Remaining => {
                if i != specs.len() - 1 {
                    return Err(PlanError::RemainingNotLast);
                }
                remaining_sectors
            }
        };
        let aligned_sectors = sectors / align * align;
        if sectors == 0 || cursor + aligned_sectors > total_sectors {
            return Err(PlanError::DiskTooSmall);
        }
        let start = cursor;
        let end = start + aligned_sectors - 1;
        out.push(PlannedPart {
            name: spec.name.clone(),
            fs: spec.fs.clone(),
            start_lba: start,
            end_lba: end,
            sectors: aligned_sectors,
            size_bytes: aligned_sectors * 512,
            bootable: spec.bootable,
        });
        cursor = align_up(end + 1, align);
    }
    Ok(out)
}

/// Standard desktop recipe: EFI system partition + swap + root
/// (root takes all remaining space, so it is listed last).
pub fn standard_specs(swap_sectors: u64) -> Vec<PartSpec> {
    vec![
        PartSpec {
            name: "/boot/efi".into(),
            fs: "vfat".into(),
            size: SizeSpec::Sectors(524288), // 256 MiB
            bootable: false,
        },
        PartSpec {
            name: "swap".into(),
            fs: "swap".into(),
            size: SizeSpec::Sectors(swap_sectors),
            bootable: false,
        },
        PartSpec {
            name: "/".into(),
            fs: "ext4".into(),
            size: SizeSpec::Remaining,
            bootable: false,
        },
    ]
}

/// Render a plan as an fstab-style table plus parted-style commands.
pub fn render_plan(parts: &[PlannedPart]) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "{:>4} {:>12} {:>12} {:>10} {:>10} {:<8} {}\n",
        "Num", "Start", "End", "Sectors", "Size", "FS", "Name"
    ));
    for (i, p) in parts.iter().enumerate() {
        out.push_str(&format!(
            "{:>4} {:>12} {:>12} {:>10} {:>10} {:<8} {}\n",
            i + 1,
            p.start_lba,
            p.end_lba,
            p.sectors,
            p.size_human(),
            p.fs,
            p.name
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_basic_layout_aaa() {
        // Arrange — 1 GiB disk, EFI + swap + root(remaining).
        let specs = vec![
            PartSpec {
                name: "efi".into(),
                fs: "vfat".into(),
                size: SizeSpec::Sectors(2048),
                bootable: false,
            },
            PartSpec {
                name: "swap".into(),
                fs: "swap".into(),
                size: SizeSpec::Sectors(4096),
                bootable: false,
            },
            PartSpec {
                name: "root".into(),
                fs: "ext4".into(),
                size: SizeSpec::Remaining,
                bootable: false,
            },
        ];
        // Act
        let parts = plan_layout(2 * 1024 * 1024, &specs, 2048, 2048).unwrap();
        // Assert — three contiguous aligned parts, root takes the tail.
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0].name, "efi");
        assert_eq!(parts[2].name, "root");
        assert_eq!(parts[0].start_lba, 2048);
        assert!(parts[2].end_lba < 2 * 1024 * 1024);
        assert_eq!(parts[2].start_lba, parts[1].end_lba + 1);
    }

    #[test]
    fn remaining_must_be_last_aaa() {
        // Arrange
        let specs = vec![
            PartSpec {
                name: "root".into(),
                fs: "ext4".into(),
                size: SizeSpec::Remaining,
                bootable: false,
            },
            PartSpec {
                name: "swap".into(),
                fs: "swap".into(),
                size: SizeSpec::Sectors(100),
                bootable: false,
            },
        ];
        // Act / Assert
        assert_eq!(
            plan_layout(1 << 20, &specs, 2048, 2048),
            Err(PlanError::RemainingNotLast)
        );
    }

    #[test]
    fn plans_aligned_layout_aaa() {
        // Arrange — efi, root(percent), swap(remaining not allowed twice)
        let specs = vec![
            PartSpec {
                name: "efi".into(),
                fs: "vfat".into(),
                size: SizeSpec::Sectors(2048),
                bootable: true,
            },
            PartSpec {
                name: "root".into(),
                fs: "ext4".into(),
                size: SizeSpec::Percent(50),
                bootable: false,
            },
            PartSpec {
                name: "data".into(),
                fs: "xfs".into(),
                size: SizeSpec::Remaining,
                bootable: false,
            },
        ];
        // Act
        let parts = plan_layout(1 << 22, &specs, 2048, 2048).unwrap();
        // Assert — contiguous, aligned, no overlap.
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0].start_lba, 2048);
        assert_eq!(parts[1].start_lba, parts[0].end_lba + 1);
        assert_eq!(parts[2].start_lba, parts[1].end_lba + 1);
        for p in &parts {
            assert_eq!(p.start_lba % 2048, 0);
            assert!(p.sectors % 2048 == 0 || p.fs == "swap");
        }
    }

    #[test]
    fn rejects_oversized_disk_request_aaa() {
        // Arrange
        let specs = vec![PartSpec {
            name: "root".into(),
            fs: "ext4".into(),
            size: SizeSpec::Sectors(1 << 30),
            bootable: false,
        }];
        // Act / Assert
        assert_eq!(
            plan_layout(1 << 20, &specs, 2048, 2048),
            Err(PlanError::DiskTooSmall)
        );
    }

    #[test]
    fn rejects_percent_overflow_aaa() {
        // Arrange
        let specs = vec![
            PartSpec {
                name: "a".into(),
                fs: "ext4".into(),
                size: SizeSpec::Percent(60),
                bootable: false,
            },
            PartSpec {
                name: "b".into(),
                fs: "ext4".into(),
                size: SizeSpec::Percent(60),
                bootable: false,
            },
        ];
        // Act / Assert
        assert_eq!(
            plan_layout(1 << 30, &specs, 2048, 2048),
            Err(PlanError::PercentOverflow(120))
        );
    }
}
