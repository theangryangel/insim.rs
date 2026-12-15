use glam::DVec2;
use insim::{core::object::ObjectCoordinate, insim::ObjectInfo};

pub mod camera;
pub mod compass;
pub mod grid;
pub mod jiggle;
pub mod linear_array;
pub mod nudge;
pub mod prefabs;
pub mod radial_array;
pub mod ramp;
pub mod spline;
pub mod spline_distrib;
pub mod text;
pub mod transform;

pub fn centroid_xy(selection: &[ObjectInfo]) -> DVec2 {
    let sum: DVec2 = selection
        .iter()
        .map(|obj| obj.position().to_dvec3_metres().truncate())
        .sum();
    sum / selection.len() as f64
}

pub fn set_xy_metres(pos: &mut ObjectCoordinate, xy: DVec2) {
    pos.x = crate::clamp_i16((xy.x * 16.0).round() as i32);
    pos.y = crate::clamp_i16((xy.y * 16.0).round() as i32);
}

#[cfg(test)]
pub(crate) fn test_obj(
    x_m: f64,
    y_m: f64,
    z: u8,
    heading: insim::core::heading::ObjectHeading,
) -> ObjectInfo {
    ObjectInfo::PaintLetters(insim::core::object::painted::Letters {
        xyz: ObjectCoordinate {
            x: (x_m * 16.0) as i16,
            y: (y_m * 16.0) as i16,
            z,
        },
        heading,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use insim::core::heading::ObjectHeading;

    use super::*;

    #[test]
    fn rotate_mirror_and_prefab_roundtrip() {
        let sel = vec![
            test_obj(-2.0, 0.0, 0, ObjectHeading::NORTH),
            test_obj(2.0, 0.0, 0, ObjectHeading::NORTH),
        ];

        let rotated = transform::rotate(&sel, 90.0).unwrap();
        assert!(rotated[0].position().to_dvec3_metres().x.abs() < 0.1);
        assert!((rotated[0].position().to_dvec3_metres().y.abs() - 2.0).abs() < 0.1);

        let each = transform::rotate_each(&sel, 90.0).unwrap();
        assert_eq!(each[0].position(), sel[0].position());
        assert_ne!(each[0].heading(), sel[0].heading());

        let mirrored = transform::mirror(&sel, transform::MirrorAxis::Y).unwrap();
        assert_eq!(mirrored[0].position().x, sel[1].position().x);

        let prefab = prefabs::Prefab {
            objects: prefabs::to_relative(&sel),
        };
        // Centred on (0, 0): (-2, 0) and (2, 0) stay symmetric around anchor (0, 0)
        let placed = prefab.place_at_anchor(ObjectCoordinate { x: 0, y: 0, z: 0 });
        assert_eq!(placed[0].position().x, -32);
        assert_eq!(placed[1].position().x, 32);
    }

    #[test]
    fn spline_tools_follow_straight_path() {
        let guides = vec![
            test_obj(0.0, 0.0, 0, ObjectHeading::NORTH),
            test_obj(0.0, 16.0, 0, ObjectHeading::NORTH),
        ];
        assert_eq!(
            spline_distrib::build(&guides, 4.0, Some(20)).unwrap().len(),
            5
        );
        assert!(
            !grid::build(&guides, grid::BuildConfig::default())
                .unwrap()
                .is_empty()
        );
        assert!(
            !ramp::build(&guides, ramp::BuildConfig::default())
                .unwrap()
                .is_empty()
        );
    }
}
