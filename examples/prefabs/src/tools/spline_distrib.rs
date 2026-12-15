use anyhow::{Result, ensure};
use insim::{
    core::{heading::ObjectHeading, object::ObjectCoordinate},
    insim::ObjectInfo,
};

use super::spline;

pub fn build(
    selection: &[ObjectInfo],
    spacing_meters: f64,
    step_per_segment: Option<usize>,
) -> Result<Vec<ObjectInfo>> {
    ensure!(
        spacing_meters.is_finite() && spacing_meters > 0.0 && selection.len() >= 2,
        "Invalid spacing or selection length"
    );

    let prototype = &selection[0];
    let proto_heading = prototype.heading().unwrap_or(ObjectHeading::NORTH);
    let path = spline::SplinePath::from_selection(
        selection,
        step_per_segment.unwrap_or(100),
        proto_heading,
    )?;
    let total_len = path.total_len();

    // generate spaced-out objects
    let num_objects = (total_len / spacing_meters).floor() as usize + 1;
    let mut output = Vec::with_capacity(num_objects);

    for i in 0..num_objects {
        // force the last object to land exactly on total_len to avoid rounding misses
        let d_target = (i as f64 * spacing_meters).min(total_len);
        let (pos, tangent) = path.sample(d_target);
        let final_heading =
            spline::heading_from_vec2_or_fallback(tangent.truncate(), proto_heading);

        let mut obj = prototype.clone();
        *obj.position_mut() = ObjectCoordinate::from_dvec3_metres(pos);
        if let Some(heading) = obj.heading_mut() {
            *heading = final_heading;
        }
        output.push(obj);
    }

    Ok(output)
}
