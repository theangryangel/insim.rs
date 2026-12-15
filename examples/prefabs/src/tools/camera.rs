use std::time::Duration;

use insim::{
    core::{
        heading::{HeadingU16, ObjectHeading},
        object::ObjectCoordinate,
    },
    identifiers::{PlayerId, RequestId},
    insim::{Cpp, ObjectInfo, StaFlags},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraView {
    TopDown,
    SideView,
}

pub fn get_top_down_view(
    selection: &[ObjectInfo],
    last_cpp: &Cpp,
    rotation_steps: u8,
) -> Option<Cpp> {
    let target = get_target(selection)?;
    let pos_m = target.position().xyz_metres();

    let offset_deg = f64::from(rotation_steps % 4) * 90.0;
    let target_degrees = target.heading().map(|h| h.to_degrees()).unwrap_or(0.0) + offset_deg;

    let mut cpp = base_cpp(
        last_cpp,
        HeadingU16::from_degrees(target_degrees),
        16384, // Pitch 90 degrees down (65536 = 360 deg)
        Duration::from_millis(500),
    );

    cpp.pos.x = (pos_m.0 * 65536.0) as i32;
    cpp.pos.y = (pos_m.1 * 65536.0) as i32;
    cpp.pos.z = (100.0 * 65536.0) as i32;

    Some(cpp)
}

pub fn get_side_view(selection: &[ObjectInfo], last_cpp: &Cpp, rotation_steps: u8) -> Option<Cpp> {
    let target = get_target(selection)?;
    let pos_m = target.position().xyz_metres();
    let heading = target.heading().unwrap_or(ObjectHeading::NORTH);

    let offset_rad = f64::from(rotation_steps % 4) * std::f64::consts::FRAC_PI_2;
    let side_angle = heading.to_radians() + std::f64::consts::FRAC_PI_2 + offset_rad;

    let dist = 5.0;
    let cam_x = f64::from(pos_m.0) - side_angle.sin() * dist;
    let cam_y = f64::from(pos_m.1) + side_angle.cos() * dist;
    let cam_z = f64::from(pos_m.2);

    let cam_h =
        HeadingU16::from_radians(heading.to_radians() - std::f64::consts::FRAC_PI_2 + offset_rad);

    let mut cpp = base_cpp(last_cpp, cam_h, 0, Duration::from_millis(500));
    cpp.pos.x = (cam_x * 65536.0) as i32;
    cpp.pos.y = (cam_y * 65536.0) as i32;
    cpp.pos.z = (cam_z * 65536.0) as i32;

    Some(cpp)
}

pub fn rotate_heading_90(last_cpp: &Cpp) -> Cpp {
    let mut cpp = base_cpp(
        last_cpp,
        HeadingU16::from_degrees(last_cpp.h.to_degrees() + 90.0),
        last_cpp.p,
        Duration::from_millis(300),
    );
    cpp.pos = last_cpp.pos;
    cpp.r = last_cpp.r;
    cpp
}

/// Compute an `(x, y)` placement target in front of the current Shift+U camera
/// along with the camera's horizontal heading. `z` is set to `240` (LFS `GetZ`
/// sentinel for the highest surface at `(x, y)`).
pub fn ground_target_in_front(last_cpp: &Cpp) -> (ObjectCoordinate, ObjectHeading) {
    let cam_x = f64::from(last_cpp.pos.x) / 65536.0;
    let cam_y = f64::from(last_cpp.pos.y) / 65536.0;
    let cam_z = f64::from(last_cpp.pos.z) / 65536.0;

    let heading_rad = last_cpp.h.to_radians();
    let fwd_x = -heading_rad.sin();
    let fwd_y = heading_rad.cos();

    // LFS Cpp.p: 0 = level, 16384 = 90 deg straight down, negative (as i16) = looking up.
    let pitch_rad = f64::from(last_cpp.p as i16) * (std::f64::consts::PI / 32768.0);
    let dist = if pitch_rad > 0.08 && cam_z > 0.0 {
        (cam_z / pitch_rad.tan()).clamp(0.0, 25.0)
    } else {
        15.0
    };

    let target_x = cam_x + fwd_x * dist;
    let target_y = cam_y + fwd_y * dist;
    let coord = ObjectCoordinate {
        x: crate::clamp_i16((target_x * 16.0).round() as i32),
        y: crate::clamp_i16((target_y * 16.0).round() as i32),
        z: 240,
    };
    let heading = ObjectHeading::from_degrees(last_cpp.h.to_degrees());
    (coord, heading)
}

fn base_cpp(last_cpp: &Cpp, h: HeadingU16, p: u16, time: Duration) -> Cpp {
    Cpp {
        reqi: RequestId(0),
        h,
        p,
        r: 0,
        viewplid: PlayerId(0),
        ingamecam: last_cpp.ingamecam.clone(),
        fov: last_cpp.fov,
        time,
        flags: StaFlags::SHIFTU,
        ..Default::default()
    }
}

fn get_target(selection: &[ObjectInfo]) -> Option<&ObjectInfo> {
    if selection.len() <= 1 {
        return selection.first();
    }

    let centroid = super::centroid_xy(selection);

    selection.iter().min_by(|a, b| {
        let dist_a = a
            .position()
            .to_dvec3_metres()
            .truncate()
            .distance_squared(centroid);
        let dist_b = b
            .position()
            .to_dvec3_metres()
            .truncate()
            .distance_squared(centroid);

        dist_a
            .partial_cmp(&dist_b)
            .unwrap_or(std::cmp::Ordering::Equal)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::test_obj;

    #[test]
    fn views_rotate_and_orbit_in_90_degree_steps() {
        let sel = vec![test_obj(0.0, 0.0, 0, ObjectHeading::NORTH)];
        let last = Cpp::default();

        let h0 = get_top_down_view(&sel, &last, 0).unwrap().h.to_degrees();
        let h1 = get_top_down_view(&sel, &last, 1).unwrap().h.to_degrees();
        assert!((h1 - (h0 + 90.0).rem_euclid(360.0)).abs() < 0.1);

        let orbit: Vec<_> = (0..4)
            .map(|step| {
                let cpp = get_side_view(&sel, &last, step).unwrap();
                (
                    (f64::from(cpp.pos.x) / 65536.0).round() as i32,
                    (f64::from(cpp.pos.y) / 65536.0).round() as i32,
                )
            })
            .collect();
        assert_eq!(orbit, [(-5, 0), (0, -5), (5, 0), (0, 5)]);
    }

    #[test]
    fn ground_target_projects_ahead_or_below_top_down() {
        let (ahead, heading) = ground_target_in_front(&Cpp::default());
        assert_eq!((ahead.x, ahead.y, ahead.z), (0, 15 * 16, 240));
        assert_eq!(heading, ObjectHeading::NORTH);

        let mut top_down = Cpp {
            p: 16384,
            ..Default::default()
        };
        top_down.pos.x = 20 * 65536;
        top_down.pos.y = 30 * 65536;
        top_down.pos.z = 100 * 65536;
        let (below, _) = ground_target_in_front(&top_down);
        assert_eq!((below.x, below.y), (20 * 16, 30 * 16));
    }
}
