use anyhow::{Result, ensure};
use glam::{DMat2, DVec2};
use insim::{core::heading::ObjectHeading, insim::ObjectInfo};

#[derive(Debug, Clone, Copy)]
pub struct BuildConfig {
    pub count: usize,
    pub radius_metres: f64,
    pub arc_degrees: f64,
}

impl Default for BuildConfig {
    fn default() -> Self {
        Self {
            count: 6,
            radius_metres: 10.0,
            arc_degrees: 360.0,
        }
    }
}

/// Arrange `config.count` copies of `selection` evenly around a circle.
///
/// The selection's centroid is the centre of the circle. Each copy is placed
/// `config.radius_metres` away from the centroid, with the first copy offset in the
/// +Y direction. Copies are spaced `config.arc_degrees / config.count` apart, with
/// object headings updated to match.
pub fn build(selection: &[ObjectInfo], config: BuildConfig) -> Result<Vec<ObjectInfo>> {
    ensure!(
        !selection.is_empty(),
        "radial array skipped: selection is empty"
    );
    ensure!(
        config.count >= 2,
        "radial array skipped: count must be at least 2"
    );
    ensure!(
        config.radius_metres.is_finite() && config.radius_metres > 0.0,
        "radial array skipped: radius must be a positive finite number"
    );
    ensure!(
        config.arc_degrees.is_finite() && config.arc_degrees != 0.0,
        "radial array skipped: arc must be a non-zero finite number"
    );

    let centroid = super::centroid_xy(selection);
    let angle_step_rad = config.arc_degrees.to_radians() / config.count as f64;

    let mut result = Vec::with_capacity(config.count * selection.len());

    for k in 0..config.count {
        let angle = k as f64 * angle_step_rad;
        let rot = DMat2::from_angle(angle);
        let radial_offset = rot * DVec2::new(0.0, config.radius_metres);

        for obj in selection {
            let mut new_obj = obj.clone();

            let world_pos = obj.position().to_dvec3_metres().truncate();
            let local = world_pos - centroid;
            let placed = centroid + radial_offset + rot * local;

            super::set_xy_metres(new_obj.position_mut(), placed);

            if let Some(heading) = new_obj.heading_mut() {
                *heading = ObjectHeading::from_radians(heading.to_radians() + angle);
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
    fn places_copies_around_circle() {
        let sel = [test_obj(0.0, 0.0, 0, ObjectHeading::NORTH)];
        let out = build(
            &sel,
            BuildConfig {
                count: 4,
                radius_metres: 10.0,
                arc_degrees: 360.0,
            },
        )
        .unwrap();
        assert_eq!(out.len(), 4);
        assert!((out[0].position().to_dvec3_metres().y - 10.0).abs() < 0.1);
        assert!((out[2].position().to_dvec3_metres().y + 10.0).abs() < 0.1);
        assert!(build(&[], BuildConfig::default()).is_err());
    }
}
