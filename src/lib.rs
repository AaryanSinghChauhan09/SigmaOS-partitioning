// SPDX-License-Identifier: GPL-3.0-or-later
//! SigmaOS-partitioning — guided partition-layout planner.
//!
//! Computes aligned partition layouts for a disk of a given size —
//! the planning half of partitioning; SigmaOS-gpart performs the
//! actual table edits.

#![forbid(unsafe_code)]

pub mod plan;

pub use plan::{
    plan_layout, render_plan, standard_specs, PartSpec, PlanError, PlannedPart, SizeSpec,
    DEFAULT_ALIGN, GPT_FIRST_USABLE, MBR_FIRST_USABLE,
};
