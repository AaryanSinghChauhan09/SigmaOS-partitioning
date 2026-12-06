//! SigmaOS-partitioning — guided partition-layout planner CLI.
//!
//! Commands:
//!   standard <disk-bytes> [swap-sectors]   Print the standard layout plan
//!   custom <disk-bytes> <name:fs:size>...  Plan a custom recipe
//!   gpt <disk-bytes> [swap-sectors]        Standard layout, GPT offsets
//!
//! `<size>` is sectors (`N`), percent (`N%`), or `rest` for remaining
//! space. All sizes are 512-byte sectors.

use std::process::ExitCode;

use sigmaos_partitioning as sp;

fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("sigmaos-partitioning: {msg}");
    ExitCode::FAILURE
}

fn usage() -> ! {
    eprintln!(
        "usage: sigmaos-partitioning <command> [args]\n\
         commands:\n\
         \x20 standard <disk-sectors> [swap-sectors]\n\
         \x20 gpt <disk-sectors> [swap-sectors]\n\
         \x20 custom <disk-sectors> <name:fs:size>..."
    );
    std::process::exit(2);
}

fn parse_size(s: &str) -> Result<sp::SizeSpec, String> {
    if s == "rest" || s == "remaining" {
        return Ok(sp::SizeSpec::Remaining);
    }
    if let Some(p) = s.strip_suffix('%') {
        let n: u8 = p.parse().map_err(|_| format!("bad percent: {s}"))?;
        if n > 100 {
            return Err(format!("percent >100: {s}"));
        }
        return Ok(sp::SizeSpec::Percent(n));
    }
    let n: u64 = s.parse().map_err(|_| format!("bad size: {s}"))?;
    Ok(sp::SizeSpec::Sectors(n))
}

fn parse_spec(s: &str) -> Result<sp::PartSpec, String> {
    // name:fs:size[:boot]
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() < 3 || parts.len() > 4 {
        return Err(format!("bad spec '{s}' (want name:fs:size[:boot])"));
    }
    Ok(sp::PartSpec {
        name: parts[0].to_string(),
        fs: parts[1].to_string(),
        size: parse_size(parts[2])?,
        bootable: parts.get(3) == Some(&"boot"),
    })
}

fn emit(parts: &[sp::PlannedPart]) -> ExitCode {
    print!("{}", sp::render_plan(parts));
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        usage();
    }
    match args[0].as_str() {
        "standard" | "gpt" => {
            if args.len() < 2 || args.len() > 3 {
                usage();
            }
            let total: u64 = match args[1].parse() {
                Ok(v) => v,
                Err(_) => return fail(format!("bad disk size: {}", args[1])),
            };
            let swap: u64 = match args.get(2) {
                Some(s) => match s.parse() {
                    Ok(v) => v,
                    Err(_) => return fail(format!("bad swap size: {s}")),
                },
                None => 8 * 1024 * 1024, // 4 GiB default
            };
            let first = if args[0] == "gpt" {
                sp::GPT_FIRST_USABLE
            } else {
                sp::MBR_FIRST_USABLE
            };
            let specs = sp::standard_specs(swap);
            match sp::plan_layout(total, &specs, first, sp::DEFAULT_ALIGN) {
                Ok(parts) => emit(&parts),
                Err(e) => fail(e),
            }
        }
        "custom" => {
            if args.len() < 3 {
                usage();
            }
            let total: u64 = match args[1].parse() {
                Ok(v) => v,
                Err(_) => return fail(format!("bad disk size: {}", args[1])),
            };
            let mut specs = Vec::new();
            for s in &args[2..] {
                match parse_spec(s) {
                    Ok(spec) => specs.push(spec),
                    Err(e) => return fail(e),
                }
            }
            match sp::plan_layout(total, &specs, sp::MBR_FIRST_USABLE, sp::DEFAULT_ALIGN) {
                Ok(parts) => emit(&parts),
                Err(e) => fail(e),
            }
        }
        _ => usage(),
    }
}
