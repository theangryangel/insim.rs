use anyhow::{Result, ensure};
use glam::{DVec2, DVec3};
use insim::{
    core::{
        heading::ObjectHeading,
        object::{
            ObjectCoordinate, pit::PitStopBox, pit_start_point::PitStartPoint,
            start_position::StartPosition,
        },
    },
    insim::ObjectInfo,
};

use super::spline;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GridMode {
    #[default]
    StartGrid, // -> StartPosition
    Pit,    // -> PitStartPoint
    PitBox, // -> PitStopBox
}

impl GridMode {
    pub fn cycled(self) -> Self {
        match self {
            Self::StartGrid => Self::Pit,
            Self::Pit => Self::PitBox,
            Self::PitBox => Self::StartGrid,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BuildConfig {
    pub mode: GridMode,
    // flat grid (1 guide object)
    pub width: usize,
    pub rows: usize,
    pub col_spacing: f64,
    pub row_spacing: f64,
    // spline (2+ guide objects)
    pub lateral_offset: f64,
}

impl Default for BuildConfig {
    fn default() -> Self {
        Self {
            mode: GridMode::default(),
            width: 2,
            rows: 24,
            col_spacing: 4.0,
            row_spacing: 8.0,
            lateral_offset: 3.0,
        }
    }
}

pub fn build(selection: &[ObjectInfo], config: BuildConfig) -> Result<Vec<ObjectInfo>> {
    ensure!(
        !selection.is_empty(),
        "select at least one guide object to build a grid"
    );

    if selection.len() == 1 {
        build_flat(selection, config)
    } else {
        build_spline(selection, config)
    }
}

fn mode_max_index(mode: GridMode) -> usize {
    match mode {
        GridMode::StartGrid | GridMode::Pit => 47,
        GridMode::PitBox => 15,
    }
}

fn make_object(
    mode: GridMode,
    pos: DVec3,
    heading: ObjectHeading,
    floating: bool,
    index: u8,
) -> ObjectInfo {
    let heading = heading.opposite();
    match mode {
        GridMode::StartGrid => ObjectInfo::StartPosition(StartPosition {
            xyz: ObjectCoordinate::from_dvec3_metres(pos),
            heading,
            index,
            floating,
        }),
        GridMode::Pit => ObjectInfo::PitStartPoint(PitStartPoint {
            xyz: ObjectCoordinate::from_dvec3_metres(pos),
            heading,
            index,
            floating,
        }),
        GridMode::PitBox => ObjectInfo::PitStopBox(PitStopBox {
            xyz: ObjectCoordinate::from_dvec3_metres(pos),
            heading,
            colour: 0,
            mapping: index,
            floating,
        }),
    }
}

fn build_flat(selection: &[ObjectInfo], config: BuildConfig) -> Result<Vec<ObjectInfo>> {
    ensure!(config.width > 0, "width must be at least 1");
    ensure!(config.rows > 0, "rows must be at least 1");
    ensure!(
        config.col_spacing.is_finite() && config.col_spacing > 0.0,
        "col_spacing must be a positive number"
    );
    ensure!(
        config.row_spacing.is_finite() && config.row_spacing > 0.0,
        "row_spacing must be a positive number"
    );

    let prototype = selection.first().unwrap();
    let origin = prototype.position().to_dvec3_metres();
    let heading = prototype.heading().unwrap_or(ObjectHeading::NORTH);
    let floating = prototype.floating().unwrap_or(false);
    let z = origin.z;

    let forward = spline::heading_to_forward(heading);
    let right = DVec2::new(forward.y, -forward.x); // 90° clockwise

    let max_idx = mode_max_index(config.mode);
    let mut output = Vec::new();
    let mut seq = 0usize;

    for row in 0..config.rows {
        for col in 0..config.width {
            let col_offset = (col as f64 - (config.width as f64 - 1.0) / 2.0) * config.col_spacing;
            let row_offset = row as f64 * config.row_spacing;

            let pos = DVec3::new(
                origin.x + forward.x * row_offset + right.x * col_offset,
                origin.y + forward.y * row_offset + right.y * col_offset,
                z,
            );

            let clamped = seq.min(max_idx) as u8;
            output.push(make_object(config.mode, pos, heading, floating, clamped));
            seq += 1;
        }
    }

    Ok(output)
}

fn build_spline(selection: &[ObjectInfo], config: BuildConfig) -> Result<Vec<ObjectInfo>> {
    ensure!(
        config.row_spacing.is_finite() && config.row_spacing > 0.0,
        "row_spacing must be a positive number"
    );
    ensure!(
        config.lateral_offset.is_finite(),
        "lateral_offset must be a finite number"
    );

    let prototype = &selection[0];
    let proto_heading = prototype.heading().unwrap_or(ObjectHeading::NORTH);
    let floating = prototype.floating().unwrap_or(false);

    let path = spline::SplinePath::from_selection(selection, 100, proto_heading)?;
    let total_len = path.total_len();

    let max_idx = mode_max_index(config.mode);
    let mut output = Vec::new();
    let mut current_distance = 0.0f64;
    let mut seq = 0usize;

    while current_distance <= total_len + f64::EPSILON {
        let (pos, tangent) = path.sample(current_distance);

        let heading = spline::heading_from_vec2_or_fallback(tangent.truncate(), proto_heading);

        let fwd = spline::heading_to_forward(heading);
        let right = DVec2::new(fwd.y, -fwd.x); // 90° clockwise

        let lateral = if seq.is_multiple_of(2) {
            config.lateral_offset
        } else {
            -config.lateral_offset
        };

        let offset_pos = DVec3::new(pos.x + right.x * lateral, pos.y + right.y * lateral, pos.z);

        let clamped = seq.min(max_idx) as u8;
        output.push(make_object(
            config.mode,
            offset_pos,
            heading,
            floating,
            clamped,
        ));

        seq += 1;
        current_distance += config.row_spacing;
    }

    Ok(output)
}
