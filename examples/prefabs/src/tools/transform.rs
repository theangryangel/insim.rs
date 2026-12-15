use anyhow::{Result, ensure};
use glam::{DMat2, DVec2};
use insim::{core::heading::ObjectHeading, insim::ObjectInfo};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirrorAxis {
    /// Flip across the X axis (left/right swap). New heading h' = π − h.
    X,
    /// Flip across the Y axis (front/back swap). New heading h' = −h.
    Y,
}

/// Rotates `selection` around its XY centroid by `degrees`, updating headings.
pub fn rotate(selection: &[ObjectInfo], degrees: f64) -> Result<Vec<ObjectInfo>> {
    ensure!(
        !selection.is_empty(),
        "rotation skipped: selection is empty"
    );
    ensure!(
        degrees.is_finite(),
        "rotation skipped: degrees must be finite"
    );

    let pivot = super::centroid_xy(selection);
    let radians = degrees.to_radians();
    let rot = DMat2::from_angle(radians);

    Ok(selection
        .iter()
        .cloned()
        .map(|mut obj| {
            let pos = obj.position().to_dvec3_metres().truncate();
            super::set_xy_metres(obj.position_mut(), pivot + rot * (pos - pivot));
            if let Some(heading) = obj.heading_mut() {
                *heading = ObjectHeading::from_radians(heading.to_radians() + radians);
            }
            obj
        })
        .collect())
}

/// Rotates each object's heading in place by `degrees`, without moving positions.
pub fn rotate_each(selection: &[ObjectInfo], degrees: f64) -> Result<Vec<ObjectInfo>> {
    ensure!(
        !selection.is_empty(),
        "rotate each skipped: selection is empty"
    );
    ensure!(
        degrees.is_finite(),
        "rotate each skipped: degrees must be finite"
    );

    let radians = degrees.to_radians();
    Ok(selection
        .iter()
        .cloned()
        .map(|mut obj| {
            if let Some(heading) = obj.heading_mut() {
                *heading = ObjectHeading::from_radians(heading.to_radians() + radians);
            }
            obj
        })
        .collect())
}

/// Mirrors `selection` across `axis` around its XY centroid, flipping headings.
pub fn mirror(selection: &[ObjectInfo], axis: MirrorAxis) -> Result<Vec<ObjectInfo>> {
    ensure!(!selection.is_empty(), "mirror skipped: selection is empty");

    let centroid = super::centroid_xy(selection);
    Ok(selection
        .iter()
        .cloned()
        .map(|mut obj| {
            let rel = obj.position().to_dvec3_metres().truncate() - centroid;
            let flipped = match axis {
                MirrorAxis::X => DVec2::new(rel.x, -rel.y),
                MirrorAxis::Y => DVec2::new(-rel.x, rel.y),
            };
            super::set_xy_metres(obj.position_mut(), centroid + flipped);

            if let Some(heading) = obj.heading_mut() {
                let h = heading.to_radians();
                let new_h = match axis {
                    MirrorAxis::X => std::f64::consts::PI - h,
                    MirrorAxis::Y => -h,
                };
                *heading = ObjectHeading::from_radians(new_h);
            }
            obj
        })
        .collect())
}

/// Duplicates `selection` offset laterally by `offset_metres` (+ right, - left of each object's heading).
pub fn offset_parallel(selection: &[ObjectInfo], offset_metres: f64) -> Result<Vec<ObjectInfo>> {
    ensure!(
        !selection.is_empty(),
        "parallel offset skipped: selection is empty"
    );
    ensure!(
        offset_metres.is_finite() && offset_metres != 0.0,
        "parallel offset skipped: offset must be a non-zero finite number"
    );

    Ok(selection
        .iter()
        .cloned()
        .map(|mut obj| {
            let heading = obj.heading().unwrap_or(ObjectHeading::NORTH);
            let fwd = super::spline::heading_to_forward(heading);
            let right = DVec2::new(fwd.y, -fwd.x);
            let pos = obj.position().to_dvec3_metres().truncate();
            super::set_xy_metres(obj.position_mut(), pos + right * offset_metres);
            obj
        })
        .collect())
}

/// Replaces every object's type/style with `selection[0]`, preserving each object's position and heading.
pub fn replace_with_first(selection: &[ObjectInfo]) -> Result<Vec<ObjectInfo>> {
    ensure!(
        selection.len() >= 2,
        "replace skipped: select at least two objects"
    );
    let proto = &selection[0];

    Ok(selection
        .iter()
        .map(|target| {
            let mut replaced = proto.clone();
            *replaced.position_mut() = *target.position();
            if let (Some(dst), Some(src)) = (replaced.heading_mut(), target.heading()) {
                *dst = src;
            }
            replaced
        })
        .collect())
}

/// Rounds every object's heading to the nearest multiple of `step_degrees`.
pub fn snap_headings(selection: &[ObjectInfo], step_degrees: f64) -> Result<Vec<ObjectInfo>> {
    ensure!(!selection.is_empty(), "snap skipped: selection is empty");
    ensure!(
        step_degrees.is_finite() && step_degrees > 0.0 && step_degrees <= 180.0,
        "snap skipped: step must be between 0 and 180 degrees"
    );

    Ok(selection
        .iter()
        .cloned()
        .map(|mut obj| {
            if let Some(heading) = obj.heading_mut() {
                let snapped = (heading.to_degrees() / step_degrees).round() * step_degrees;
                *heading = ObjectHeading::from_degrees(snapped);
            }
            obj
        })
        .collect())
}

/// Sets every selected object's heading to match `selection[0]`.
pub fn match_first_heading(selection: &[ObjectInfo]) -> Result<Vec<ObjectInfo>> {
    ensure!(
        selection.len() >= 2,
        "match heading skipped: select at least two objects"
    );
    let target = selection[0]
        .heading()
        .ok_or_else(|| anyhow::anyhow!("first selected object has no heading"))?;

    Ok(selection
        .iter()
        .cloned()
        .map(|mut obj| {
            if let Some(heading) = obj.heading_mut() {
                *heading = target;
            }
            obj
        })
        .collect())
}

/// Straightens and evenly spaces `selection` in XY between its two farthest-apart objects,
/// independent of LFS selection order.
pub fn straighten(selection: &[ObjectInfo]) -> Result<Vec<ObjectInfo>> {
    ensure!(
        selection.len() >= 3,
        "straighten skipped: select at least three objects"
    );

    let pts: Vec<DVec2> = selection
        .iter()
        .map(|o| o.position().to_dvec3_metres().truncate())
        .collect();

    // Find the diameter pair (two farthest-apart points) so selection order doesn't matter.
    let (mut idx_a, mut idx_b, mut max_d2) = (0, 1, -1.0_f64);
    for i in 0..pts.len() {
        for j in (i + 1)..pts.len() {
            let d2 = pts[i].distance_squared(pts[j]);
            if d2 > max_d2 {
                max_d2 = d2;
                idx_a = i;
                idx_b = j;
            }
        }
    }
    ensure!(
        max_d2 > f64::EPSILON,
        "straighten skipped: objects share the same XY position"
    );

    let a = pts[idx_a];
    let b = pts[idx_b];
    let dir = (b - a).normalize();

    let mut order: Vec<usize> = (0..selection.len()).collect();
    order.sort_by(|&i, &j| {
        let ti = (pts[i] - a).dot(dir);
        let tj = (pts[j] - a).dot(dir);
        ti.partial_cmp(&tj).unwrap_or(std::cmp::Ordering::Equal)
    });

    let denom = (order.len() - 1) as f64;
    let mut output = selection.to_vec();
    for (rank, &idx) in order.iter().enumerate() {
        let target = a.lerp(b, rank as f64 / denom);
        super::set_xy_metres(output[idx].position_mut(), target);
    }

    Ok(output)
}

#[cfg(test)]
mod tests {
    use insim::core::object::{ObjectCoordinate, letterboard_wy};

    use super::*;
    use crate::tools::test_obj;

    #[test]
    fn parallel_offset_and_replace_with_first() {
        let wall = vec![
            test_obj(0.0, 0.0, 0, ObjectHeading::NORTH),
            test_obj(0.0, 10.0, 0, ObjectHeading::NORTH),
        ];
        // +5m right of NORTH is +5m East (+X)
        let copy = offset_parallel(&wall, 5.0).unwrap();
        assert!((copy[0].position().to_dvec3_metres().x - 5.0).abs() < 0.1);
        assert!((copy[1].position().to_dvec3_metres().y - 10.0).abs() < 0.1);

        let proto = ObjectInfo::LetterboardWY(letterboard_wy::LetterboardWY {
            xyz: ObjectCoordinate::default(),
            heading: ObjectHeading::EAST,
            ..Default::default()
        });
        let replaced = replace_with_first(&[proto, wall[1].clone()]).unwrap();
        assert!(matches!(replaced[1], ObjectInfo::LetterboardWY(_)));
        assert_eq!(replaced[1].position(), wall[1].position());
        assert_eq!(replaced[1].heading(), wall[1].heading());
    }

    #[test]
    fn snap_and_match_headings() {
        let sel = vec![
            test_obj(0.0, 0.0, 0, ObjectHeading::from_degrees(12.0)),
            test_obj(2.0, 0.0, 0, ObjectHeading::from_degrees(82.0)),
        ];
        let snapped = snap_headings(&sel, 45.0).unwrap();
        assert!(snapped[0].heading().unwrap().to_degrees().abs() < 2.0);
        assert!((snapped[1].heading().unwrap().to_degrees() - 90.0).abs() < 2.0);

        let matched = match_first_heading(&sel).unwrap();
        assert_eq!(matched[0].heading(), matched[1].heading());
    }

    #[test]
    fn straighten_ignores_selection_order() {
        // Scrambled order: middle (off-line), far end, near end, another off-line middle
        let sel = vec![
            test_obj(3.0, 6.0, 0, ObjectHeading::NORTH),
            test_obj(0.0, 12.0, 0, ObjectHeading::NORTH),
            test_obj(0.0, 0.0, 0, ObjectHeading::NORTH),
            test_obj(-2.0, 3.0, 0, ObjectHeading::NORTH),
        ];
        let out = straighten(&sel).unwrap();
        let mut ys: Vec<i32> = out
            .iter()
            .map(|o| {
                let p = o.position().to_dvec3_metres();
                assert!(p.x.abs() < 0.1, "expected x≈0, got {}", p.x);
                p.y.round() as i32
            })
            .collect();
        ys.sort();
        assert_eq!(ys, [0, 4, 8, 12]);
    }
}
