use glam::DVec3;
use insim::{
    core::{heading::ObjectHeading, object::ObjectCoordinate},
    insim::{GetZEntry, ObjectInfo},
};

pub fn nudge(
    selection: &[ObjectInfo],
    heading: ObjectHeading,
    distance_metres: f64,
) -> Vec<ObjectInfo> {
    let mut output = Vec::with_capacity(selection.len());
    let rads = heading.to_radians();
    let translation = DVec3::new(rads.sin(), -rads.cos(), 0.0) * distance_metres;
    for obj in selection {
        let mut new_obj = obj.clone();
        let current_pos = obj.position().to_dvec3_metres();
        let new_pos = current_pos + translation;
        *new_obj.position_mut() = ObjectCoordinate::from_dvec3_metres(new_pos);
        output.push(new_obj);
    }
    output
}

/// Nudge every selected object vertically by `delta_metres` (in 0.25m Z-byte steps).
pub fn nudge_z(selection: &[ObjectInfo], delta_metres: f64) -> Vec<ObjectInfo> {
    let delta_raw = (delta_metres * 4.0).round() as i32;
    selection
        .iter()
        .cloned()
        .map(|mut obj| {
            let new_z = crate::clamp_u8(i32::from(obj.position().z) + delta_raw);
            obj.position_mut().z = new_z;
            if let Some(floating) = obj.floating_mut() {
                *floating = new_z > 0;
            }
            obj
        })
        .collect()
}

/// Level all selected objects to match the first selected object's Z height.
pub fn level_z(selection: &[ObjectInfo]) -> Vec<ObjectInfo> {
    let Some(first) = selection.first() else {
        return Vec::new();
    };
    let target_z = first.position().z;
    let target_floating = first.floating();

    selection
        .iter()
        .cloned()
        .map(|mut obj| {
            obj.position_mut().z = target_z;
            if let Some(floating) = obj.floating_mut() {
                *floating = target_floating.unwrap_or(target_z > 0);
            }
            obj
        })
        .collect()
}

/// Apply resolved `GetZ` entries to a selection, dropping each object onto the ground surface.
pub fn apply_ground_z(selection: &[ObjectInfo], entries: &[GetZEntry]) -> Vec<ObjectInfo> {
    selection
        .iter()
        .zip(entries.iter())
        .map(|(obj, entry)| {
            let mut new_obj = obj.clone();
            if entry.adjusted {
                new_obj.position_mut().z = entry.xyz.z;
            }
            if let Some(floating) = new_obj.floating_mut() {
                *floating = false;
            }
            new_obj
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::test_obj;

    #[test]
    fn nudge_level_and_ground_z() {
        let up = nudge_z(&[test_obj(0.0, 0.0, 0, ObjectHeading::NORTH)], 1.0);
        assert_eq!((up[0].position().z, up[0].floating()), (4, Some(true)));

        let leveled = level_z(&[up[0].clone(), test_obj(0.0, 0.0, 40, ObjectHeading::NORTH)]);
        assert_eq!(leveled[1].position().z, 4);

        let entries = vec![
            GetZEntry {
                xyz: ObjectCoordinate { x: 0, y: 0, z: 8 },
                adjusted: true,
            },
            GetZEntry {
                xyz: ObjectCoordinate { x: 0, y: 0, z: 16 },
                adjusted: false,
            },
        ];
        let dropped = apply_ground_z(&leveled, &entries);
        assert_eq!(
            (dropped[0].position().z, dropped[0].floating()),
            (8, Some(false))
        );
        assert_eq!(
            (dropped[1].position().z, dropped[1].floating()),
            (4, Some(false))
        );
    }
}
