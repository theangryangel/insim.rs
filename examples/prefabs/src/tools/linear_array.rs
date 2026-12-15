use anyhow::{Result, ensure};
use glam::DVec3;
use insim::{
    core::{heading::ObjectHeading, object::ObjectCoordinate},
    insim::ObjectInfo,
};

use super::spline;

#[derive(Debug, Clone, Copy)]
pub struct BuildConfig {
    pub count: usize,
    pub spacing_metres: f64,
    pub step_z_metres: f64,
}

impl Default for BuildConfig {
    fn default() -> Self {
        Self {
            count: 5,
            spacing_metres: 4.0,
            step_z_metres: 0.0,
        }
    }
}

/// Repeat `selection` `config.count` times in a straight line along the first
/// selected object's heading, stepping `config.spacing_metres` forward and
/// `config.step_z_metres` vertically per copy.
pub fn build(selection: &[ObjectInfo], config: BuildConfig) -> Result<Vec<ObjectInfo>> {
    ensure!(
        !selection.is_empty(),
        "linear array skipped: selection is empty"
    );
    ensure!(
        config.count >= 2,
        "linear array skipped: count must be at least 2"
    );
    ensure!(
        config.spacing_metres.is_finite() && config.spacing_metres != 0.0,
        "linear array skipped: spacing must be a non-zero finite number"
    );
    ensure!(
        config.step_z_metres.is_finite(),
        "linear array skipped: step Z must be finite"
    );

    let heading = selection[0].heading().unwrap_or(ObjectHeading::NORTH);
    let forward = spline::heading_to_forward(heading);
    let step = DVec3::new(
        forward.x * config.spacing_metres,
        forward.y * config.spacing_metres,
        config.step_z_metres,
    );

    let mut result = Vec::with_capacity(config.count * selection.len());

    for k in 0..config.count {
        let offset = step * k as f64;
        for obj in selection {
            let mut new_obj = obj.clone();
            let pos = obj.position().to_dvec3_metres() + offset;
            let coord = ObjectCoordinate::from_dvec3_metres(pos);
            *new_obj.position_mut() = coord;
            if config.step_z_metres != 0.0
                && k > 0
                && coord.z > 0
                && let Some(floating) = new_obj.floating_mut()
            {
                *floating = true;
            }
            result.push(new_obj);
        }
    }

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::test_obj;

    #[test]
    fn steps_along_heading_and_z() {
        let sel = [test_obj(0.0, 0.0, 0, ObjectHeading::NORTH)];
        let out = build(
            &sel,
            BuildConfig {
                count: 4,
                spacing_metres: 3.0,
                step_z_metres: 0.5,
            },
        )
        .unwrap();
        assert_eq!(out.len(), 4);
        let last = out[3].position().to_dvec3_metres();
        assert!((last.y - 9.0).abs() < 0.1);
        assert!((last.z - 1.5).abs() < 0.01);
        assert_eq!(out[3].floating(), Some(true));
        assert!(build(&[], BuildConfig::default()).is_err());
    }
}
