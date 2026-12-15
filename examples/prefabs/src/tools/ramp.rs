use anyhow::{Result, ensure};
use glam::DVec2;
use insim::{
    core::{
        heading::ObjectHeading,
        object::{
            ObjectCoordinate,
            concrete::{
                ConcreteHeight, ConcretePitch, ConcreteRamp, ConcreteSlab, ConcreteWidthLength,
            },
        },
    },
    insim::ObjectInfo,
};

use super::spline;

const MAX_Z_BYTE: i32 = 240;
const MAX_RAMP_HEIGHT_STEPS: i32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LengthMode {
    /// Mix 2m / 4m / 8m / 16m ramps to fit the span cleanly and smooth transitions.
    #[default]
    Auto,
    /// Use only the prototype concrete piece's length.
    Fixed,
}

impl LengthMode {
    pub fn toggled(self) -> Self {
        match self {
            Self::Auto => Self::Fixed,
            Self::Fixed => Self::Auto,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct BuildConfig {
    pub length_mode: LengthMode,
    pub steps_per_segment: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Ok,
    Warn,
    Error,
}

#[derive(Debug, Clone)]
pub struct RampReport {
    pub severity: Severity,
    pub piece_count: usize,
    pub width_metres: u8,
    pub fixed_length_metres: u8,
    #[cfg(test)]
    pub overlap_metres: f64,
    #[cfg(test)]
    pub max_lip_metres: f64,
    #[cfg(test)]
    pub max_twist_metres: f64,
    pub summary: String,
    pub warning: Option<String>,
}

/// Build ramp pieces that fill cleanly between the first and last guide objects.
pub fn build(selection: &[ObjectInfo], config: BuildConfig) -> Result<Vec<ObjectInfo>> {
    plan(selection, config).map(|(objects, _)| objects)
}

/// Analyze the current guide selection without modifying anything.
pub fn analyze(selection: &[ObjectInfo], config: BuildConfig) -> RampReport {
    match plan(selection, config) {
        Ok((_, report)) => report,
        Err(err) => RampReport {
            severity: Severity::Error,
            piece_count: 0,
            width_metres: 4,
            fixed_length_metres: 4,
            #[cfg(test)]
            overlap_metres: 0.0,
            #[cfg(test)]
            max_lip_metres: 0.0,
            #[cfg(test)]
            max_twist_metres: 0.0,
            summary: err.to_string(),
            warning: None,
        },
    }
}

/// Plan the ramp pieces and produce a quality report in one pass.
pub fn plan(
    selection: &[ObjectInfo],
    config: BuildConfig,
) -> Result<(Vec<ObjectInfo>, RampReport)> {
    ensure!(selection.len() >= 2, "Select at least 2 guide objects");

    let fallback_heading = selection
        .iter()
        .find_map(ObjectInfo::heading)
        .unwrap_or(ObjectHeading::NORTH);
    let steps_per_segment = config.steps_per_segment.unwrap_or(100).max(1);
    let path = spline::SplinePath::from_selection(selection, steps_per_segment, fallback_heading)?;
    let raw_len = path.total_len();

    let first = &selection[0];
    let last = &selection[selection.len() - 1];

    let start_dir = (path.sample_pos(raw_len.min(0.25)) - path.sample_pos(0.0))
        .truncate()
        .normalize_or_zero();
    let end_dir = (path.sample_pos(raw_len) - path.sample_pos((raw_len - 0.25).max(0.0)))
        .truncate()
        .normalize_or_zero();

    let prototype = resolve_prototype(selection, start_dir, end_dir, fallback_heading);
    let width_m = concrete_width_length_metres(prototype.width);
    let fixed_len_m = concrete_width_length_metres(prototype.length);

    let (start_offset, z_start, start_slope_deg) = guide_edge(first, start_dir);
    let (end_offset, z_end, neg_end_slope_deg) = guide_edge(last, -end_dir);
    let end_slope_deg = -neg_end_slope_deg;

    let start_dist = start_offset;
    let end_dist = raw_len - end_offset;
    let span = end_dist - start_dist;

    ensure!(span > 0.25, "Guides are too close or overlapping");

    let delta_z = z_end - z_start;
    let lengths = choose_lengths(
        &path,
        start_dist,
        end_dist,
        delta_z,
        &prototype,
        config.length_mode,
    );
    let k = lengths.len();
    let total_piece_len: f64 = lengths.iter().sum();
    let overlap_metres = (total_piece_len - span).max(0.0);

    // Cumulative normalized positions along [0, 1] for each seam.
    let mut seam_u = Vec::with_capacity(k + 1);
    let mut acc = 0.0;
    seam_u.push(0.0);
    for &len in &lengths {
        acc += len;
        seam_u.push(acc / total_piece_len);
    }

    let heights = if selection.len() >= 3 {
        let slab_surface_bias = if matches!(first, ObjectInfo::ConcreteSlab(_))
            && matches!(last, ObjectInfo::ConcreteSlab(_))
        {
            1
        } else {
            0
        };
        solve_heights_spline(
            &path,
            start_dist,
            span,
            &seam_u,
            z_start,
            z_end,
            slab_surface_bias,
        )
    } else {
        solve_heights_two_point(&lengths, &seam_u, delta_z, start_slope_deg, end_slope_deg)
    };

    // Absorb any excess length (overlap) on flat/shallowest pieces first so steep
    // ascending ramps stay end-to-end (advance == L_i) with zero uphill lip.
    let seam_d = compute_seam_distances(start_dist, span, &lengths, &heights);

    let mut output = Vec::with_capacity(k);
    let mut headings = Vec::with_capacity(k);
    let mut z_cursor = z_start;
    let mut prev_heading = prototype.heading;
    let mut max_lip_metres = 0.0f64;

    for i in 0..k {
        let d0 = seam_d[i];
        let d1 = seam_d[i + 1];
        let p0 = path.sample_pos(d0);
        let p1 = path.sample_pos(d1);
        let chord = (p1 - p0).truncate();
        let chord_heading = spline::heading_from_vec2_or_fallback(chord, prev_heading);
        let center_xy = (p0.truncate() + p1.truncate()) * 0.5;
        let advance = chord.length();
        let len_m = lengths[i];
        let h = heights[i];

        if h != 0 && advance < len_m - 1e-3 {
            let lip = (h.abs() as f64 * 0.25) * (1.0 - (advance / len_m).clamp(0.0, 1.0));
            max_lip_metres = max_lip_metres.max(lip);
        }

        let len_enum = width_length_from_metres(len_m);
        if h == 0 {
            let slab_z = (z_cursor - 1).clamp(0, MAX_Z_BYTE) as u8;
            output.push(ObjectInfo::ConcreteSlab(ConcreteSlab {
                xyz: xy_z(center_xy, slab_z),
                width: prototype.width,
                length: len_enum,
                pitch: ConcretePitch::Deg0,
                heading: chord_heading,
            }));
        } else {
            let (low_z, block_heading) = if h > 0 {
                (z_cursor, chord_heading)
            } else {
                (z_cursor + h, chord_heading.opposite())
            };
            output.push(ObjectInfo::ConcreteRamp(ConcreteRamp {
                xyz: xy_z(center_xy, low_z.clamp(0, MAX_Z_BYTE) as u8),
                width: prototype.width,
                length: len_enum,
                height: height_from_step(h.unsigned_abs() as u8),
                heading: block_heading,
            }));
        }

        z_cursor += h;
        headings.push(chord_heading);
        prev_heading = chord_heading;
    }

    let z_shortfall_m = (z_end - z_cursor).abs() as f64 * 0.25;
    max_lip_metres = max_lip_metres.max(z_shortfall_m);

    let (max_slope_deg, max_kink_deg) =
        slope_and_kink(&lengths, &heights, start_slope_deg, end_slope_deg);

    let mut max_twist_metres = 0.0f64;
    for i in 1..k {
        let dtheta = heading_delta_radians(headings[i], headings[i - 1]);
        if dtheta > 1e-4 {
            let slope_prev = (heights[i - 1].abs() as f64 * 0.25) / lengths[i - 1];
            let slope_curr = (heights[i].abs() as f64 * 0.25) / lengths[i];
            let avg_tan = 0.5 * (slope_prev + slope_curr);
            let twist = (width_m * 0.5) * dtheta.sin() * avg_tan;
            max_twist_metres = max_twist_metres.max(twist);
        }
    }

    let (severity, warning) = if z_shortfall_m > 0.01 {
        (
            Severity::Error,
            Some(format!("Too steep: short by {z_shortfall_m:.2}m")),
        )
    } else if max_lip_metres >= 0.05 {
        (
            Severity::Warn,
            Some(format!(
                "Lip ~{max_lip_metres:.2}m (move end +{overlap_metres:.1}m)"
            )),
        )
    } else if max_twist_metres >= 0.08 {
        (
            Severity::Warn,
            Some(format!("Curved grade: ~{max_twist_metres:.2}m twist")),
        )
    } else if max_kink_deg > 12.0 {
        (
            Severity::Warn,
            Some(format!("Sharp kink {max_kink_deg:.1}\u{00b0} (add length)")),
        )
    } else if overlap_metres >= 0.25 {
        (
            Severity::Warn,
            Some(format!(
                "Overlap {overlap_metres:.1}m (move end +{overlap_metres:.1}m)"
            )),
        )
    } else {
        (Severity::Ok, None)
    };

    let summary =
        format!("{k} pcs | {max_slope_deg:.1}\u{00b0} max | {max_kink_deg:.1}\u{00b0} kink");

    let report = RampReport {
        severity,
        piece_count: k,
        width_metres: width_m.round() as u8,
        fixed_length_metres: fixed_len_m.round() as u8,
        #[cfg(test)]
        overlap_metres,
        #[cfg(test)]
        max_lip_metres,
        #[cfg(test)]
        max_twist_metres,
        summary,
        warning,
    };

    Ok((output, report))
}

/// Returns `(edge_offset_metres, surface_z_steps, edge_slope_deg)` when leaving `obj`
/// in unit 2D direction `leave_dir`.
fn guide_edge(obj: &ObjectInfo, leave_dir: DVec2) -> (f64, i32, f64) {
    match obj {
        ObjectInfo::ConcreteSlab(slab) => {
            let w = concrete_width_length_metres(slab.width);
            let l = concrete_width_length_metres(slab.length);
            let fwd = spline::heading_to_forward(slab.heading);
            let right = DVec2::new(fwd.y, -fwd.x);
            let offset = ray_box_half_extent(leave_dir, fwd, right, l * 0.5, w * 0.5);
            // Flat ConcreteSlab is 0.25m (1 Z-step) thick above xyz.z.
            (offset, i32::from(slab.xyz.z) + 1, 0.0)
        },
        ObjectInfo::ConcreteRamp(ramp) => {
            let w = concrete_width_length_metres(ramp.width);
            let l = concrete_width_length_metres(ramp.length);
            let fwd = spline::heading_to_forward(ramp.heading);
            let right = DVec2::new(fwd.y, -fwd.x);
            let offset = ray_box_half_extent(leave_dir, fwd, right, l * 0.5, w * 0.5);
            let h_steps = i32::from(ramp_height_steps(ramp.height));
            let slope_deg = (h_steps as f64 * 0.25).atan2(l).to_degrees();
            if leave_dir.dot(fwd) >= 0.0 {
                (offset, i32::from(ramp.xyz.z) + h_steps, slope_deg)
            } else {
                (offset, i32::from(ramp.xyz.z), -slope_deg)
            }
        },
        other => (0.0, i32::from(other.position().z), 0.0),
    }
}

/// Distance from a guide's centre to the nearest full-width-supported edge along `dir`.
/// When aligned (0° or 90°) this equals the exact half-extent; when angled it tucks inward
/// so neither corner of the ramp leaves a triangular gap.
fn ray_box_half_extent(dir: DVec2, fwd: DVec2, right: DVec2, half_l: f64, half_w: f64) -> f64 {
    let pf = dir.dot(fwd).abs();
    let pr = dir.dot(right).abs();
    if pf >= pr {
        (half_l * pf - half_w * pr).max(0.0)
    } else {
        (half_w * pr - half_l * pf).max(0.0)
    }
}

fn choose_lengths(
    path: &spline::SplinePath,
    start_dist: f64,
    end_dist: f64,
    delta_z: i32,
    prototype: &ConcreteSlab,
    mode: LengthMode,
) -> Vec<f64> {
    let span = end_dist - start_dist;
    let width_m = concrete_width_length_metres(prototype.width);

    // Measure total bend along the span so curves budget enough overlap to close
    // outer-corner V-gaps (W * tan(dθ / 2) at each turn seam).
    let samples = 24usize;
    let mut prev_h = None;
    let mut total_turn_rad = 0.0f64;
    let mut max_step_turn_deg = 0.0f64;
    for s in 0..samples {
        let d0 = start_dist + span * (s as f64 / samples as f64);
        let d1 = start_dist + span * ((s + 1) as f64 / samples as f64);
        let seg = (path.sample_pos(d1) - path.sample_pos(d0)).truncate();
        if seg.length_squared() > 1e-8 {
            let h = spline::heading_from_vec2_or_fallback(seg, prototype.heading);
            if let Some(ph) = prev_h {
                let dtheta = heading_delta_radians(h, ph);
                total_turn_rad += dtheta;
                max_step_turn_deg = max_step_turn_deg.max(dtheta.to_degrees());
            }
            prev_h = Some(h);
        }
    }

    let is_curved = total_turn_rad.to_degrees() > 2.0 || max_step_turn_deg > 1.0;
    // On flat curves (delta_z == 0), overlapping slabs has zero vertical lip and closes
    // outer-corner V-gaps (≈ W * θ / 2). On sloped curves, overlapping ascending ramps
    // creates upward lips, so keep sloped ramps end-to-end.
    let curve_overlap = if is_curved && delta_z == 0 {
        width_m * total_turn_rad * 0.55
    } else {
        0.0
    };
    let required_len = span + curve_overlap;
    // Flat bridges never tolerate a gap; sloped ramps allow a tiny 0.12m slack so
    // hand-placed guides slightly over an even metre don't jump +2m and cause uphill lips.
    let slack = if delta_z == 0 { 0.01 } else { 0.12 };

    if mode == LengthMode::Fixed {
        let len = concrete_width_length_metres(prototype.length);
        let n = ((required_len - slack).max(0.0) / len).ceil().max(1.0) as usize;
        return vec![len; n];
    }

    let target_even = ((required_len - slack).max(0.0) / 2.0).ceil().max(1.0) as usize * 2;

    if is_curved {
        return choose_lengths_curved(
            path,
            start_dist,
            span,
            target_even,
            width_m,
            prototype.heading,
        );
    }

    let avg_slope_deg = (delta_z.abs() as f64 * 0.25)
        .atan2(target_even as f64)
        .to_degrees();

    // For gentle grades or short spans, greedy largest-first gives shallowest slope & fewest objects.
    if avg_slope_deg <= 5.0 || target_even < 8 {
        return greedy_lengths(target_even, 16);
    }

    // For steeper straight ramps, reserve 4m transition pieces at both ends so the S-curve eases smoothly.
    let mut out = Vec::new();
    out.push(4.0);
    let mid = target_even - 8;
    if mid > 0 {
        let max_mid = if avg_slope_deg > 10.0 { 8 } else { 16 };
        out.extend(greedy_lengths(mid, max_mid));
    }
    out.push(4.0);
    out
}

fn greedy_lengths(mut remaining: usize, max_len: usize) -> Vec<f64> {
    let mut out = Vec::new();
    for &len in &[16usize, 8, 4, 2] {
        if len > max_len {
            continue;
        }
        while remaining >= len {
            out.push(len as f64);
            remaining -= len;
        }
    }
    out
}

fn choose_lengths_curved(
    path: &spline::SplinePath,
    start_dist: f64,
    span: f64,
    target_even: usize,
    width_m: f64,
    fallback: ObjectHeading,
) -> Vec<f64> {
    let mut out = Vec::new();
    let mut remaining = target_even;
    let mut walked = 0usize;
    let scale = (span / target_even as f64).min(1.0);

    while remaining >= 2 {
        let mut chosen = 2usize;
        for &cand in &[16usize, 8, 4, 2] {
            if cand > remaining {
                continue;
            }
            let d0 = start_dist + walked as f64 * scale;
            let dm = start_dist + (walked as f64 + cand as f64 * 0.5) * scale;
            let d1 = start_dist + (walked + cand) as f64 * scale;
            let h0 = spline::heading_from_vec2_or_fallback(
                (path.sample_pos(dm) - path.sample_pos(d0)).truncate(),
                fallback,
            );
            let h1 = spline::heading_from_vec2_or_fallback(
                (path.sample_pos(d1) - path.sample_pos(dm)).truncate(),
                h0,
            );
            let dtheta = heading_delta_radians(h1, h0);
            let outer_gap = width_m * (dtheta * 0.5).tan();
            if dtheta.to_degrees() <= 8.0 && outer_gap <= 0.5 {
                chosen = cand;
                break;
            }
        }
        out.push(chosen as f64);
        walked += chosen;
        remaining -= chosen;
    }

    out
}

/// Distribute `span` across piece seams so any overlap (`sum(lengths) > span`) is
/// absorbed by flat (`h == 0`) or shallowest pieces first, keeping steeper sloped ramps
/// end-to-end (`advance == L_i`) to avoid uphill lipping.
fn compute_seam_distances(
    start_dist: f64,
    span: f64,
    lengths: &[f64],
    heights: &[i32],
) -> Vec<f64> {
    let k = lengths.len();
    let total_len: f64 = lengths.iter().sum();
    let mut advances = lengths.to_vec();

    if total_len > span + 1e-6 {
        let mut excess = total_len - span;
        let mut order: Vec<usize> = (0..k).collect();
        order.sort_by(|&a, &b| {
            let sa = heights[a].abs() as f64 / lengths[a];
            let sb = heights[b].abs() as f64 / lengths[b];
            sa.total_cmp(&sb)
        });
        for idx in order {
            if excess <= 1e-6 {
                break;
            }
            let max_shrink = lengths[idx] * 0.5;
            let take = excess.min(max_shrink);
            advances[idx] -= take;
            excess -= take;
        }
        if excess > 1e-6 {
            let cur_sum: f64 = advances.iter().sum();
            let scale = span / cur_sum;
            for a in &mut advances {
                *a *= scale;
            }
        }
    } else if total_len < span - 1e-6 {
        let scale = span / total_len;
        for a in &mut advances {
            *a *= scale;
        }
    }

    let mut seam_d = Vec::with_capacity(k + 1);
    let mut acc = start_dist;
    seam_d.push(acc);
    for a in advances {
        acc += a;
        seam_d.push(acc);
    }
    seam_d
}

fn solve_heights_two_point(
    lengths: &[f64],
    seam_u: &[f64],
    delta_z: i32,
    start_slope_deg: f64,
    end_slope_deg: f64,
) -> Vec<i32> {
    let lin = heights_from_profile(seam_u, delta_z, |u| u);
    let smooth = heights_from_profile(seam_u, delta_z, |u| 3.0 * u * u - 2.0 * u * u * u);

    let (lin_slope, lin_kink) = slope_and_kink(lengths, &lin, start_slope_deg, end_slope_deg);
    let (sm_slope, sm_kink) = slope_and_kink(lengths, &smooth, start_slope_deg, end_slope_deg);

    if sm_kink + 1e-6 < lin_kink || ((sm_kink - lin_kink).abs() <= 1e-6 && sm_slope < lin_slope) {
        smooth
    } else {
        lin
    }
}

fn heights_from_profile(seam_u: &[f64], delta_z: i32, profile: impl Fn(f64) -> f64) -> Vec<i32> {
    let k = seam_u.len() - 1;
    let mut z = Vec::with_capacity(k + 1);
    for (idx, &u) in seam_u.iter().enumerate() {
        if idx == 0 {
            z.push(0);
        } else if idx == k {
            z.push(delta_z);
        } else {
            z.push((delta_z as f64 * profile(u)).round() as i32);
        }
    }
    let raw: Vec<i32> = z.windows(2).map(|w| w[1] - w[0]).collect();
    clamp_and_balance(raw, delta_z)
}

fn solve_heights_spline(
    path: &spline::SplinePath,
    start_dist: f64,
    span: f64,
    seam_u: &[f64],
    z_start: i32,
    z_end: i32,
    slab_surface_bias: i32,
) -> Vec<i32> {
    let k = seam_u.len() - 1;
    let mut z = Vec::with_capacity(k + 1);
    for (idx, &u) in seam_u.iter().enumerate() {
        if idx == 0 {
            z.push(z_start);
        } else if idx == k {
            z.push(z_end);
        } else {
            let pos = path.sample_pos(start_dist + u * span);
            z.push((pos.z * 4.0).round() as i32 + slab_surface_bias);
        }
    }
    let raw: Vec<i32> = z.windows(2).map(|w| w[1] - w[0]).collect();
    clamp_and_balance(raw, z_end - z_start)
}

/// Clamp each height step to `[-16, 16]` and redistribute any clamped remainder
/// across pieces that still have headroom so the total matches `target_sum` whenever possible.
fn clamp_and_balance(mut heights: Vec<i32>, target_sum: i32) -> Vec<i32> {
    for h in &mut heights {
        *h = (*h).clamp(-MAX_RAMP_HEIGHT_STEPS, MAX_RAMP_HEIGHT_STEPS);
    }

    let mut diff = target_sum - heights.iter().sum::<i32>();
    while diff != 0 {
        let step = diff.signum();
        let mut changed = false;
        for h in &mut heights {
            if diff == 0 {
                break;
            }
            let next = *h + step;
            if (-MAX_RAMP_HEIGHT_STEPS..=MAX_RAMP_HEIGHT_STEPS).contains(&next) {
                *h = next;
                diff -= step;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    heights
}

fn slope_and_kink(
    lengths: &[f64],
    heights: &[i32],
    start_slope_deg: f64,
    end_slope_deg: f64,
) -> (f64, f64) {
    let mut max_slope = 0.0f64;
    let mut max_kink = 0.0f64;
    let mut prev = start_slope_deg;

    for (&len, &h) in lengths.iter().zip(heights.iter()) {
        let slope = (h as f64 * 0.25).atan2(len).to_degrees();
        max_slope = max_slope.max(slope.abs());
        max_kink = max_kink.max((slope - prev).abs());
        prev = slope;
    }
    max_kink = max_kink.max((end_slope_deg - prev).abs());

    (max_slope, max_kink)
}

fn xy_z(xy: DVec2, z: u8) -> ObjectCoordinate {
    ObjectCoordinate::new(
        (xy.x * 16.0).round() as i16,
        (xy.y * 16.0).round() as i16,
        z,
    )
}

/// Resolve the ramp's cross-track width and fixed length from the first concrete guide,
/// accounting for guides that are rotated ~90° to the ramp direction (where the guide's
/// `length` actually spans across the track and its `width` runs along it).
fn resolve_prototype(
    selection: &[ObjectInfo],
    start_dir: DVec2,
    end_dir: DVec2,
    fallback_heading: ObjectHeading,
) -> ConcreteSlab {
    for (idx, obj) in selection.iter().enumerate() {
        let dir = if idx == selection.len() - 1 {
            end_dir
        } else {
            start_dir
        };
        let (width, length, heading) = match obj {
            ObjectInfo::ConcreteSlab(slab) => (slab.width, slab.length, slab.heading),
            ObjectInfo::ConcreteRamp(ramp) => (ramp.width, ramp.length, ramp.heading),
            _ => continue,
        };
        let fwd = spline::heading_to_forward(heading);
        let right = DVec2::new(fwd.y, -fwd.x);
        let (cross_w, along_l) = if dir.dot(fwd).abs() >= dir.dot(right).abs() {
            (width, length)
        } else {
            (length, width)
        };
        return ConcreteSlab {
            xyz: ObjectCoordinate::default(),
            width: cross_w,
            length: along_l,
            pitch: ConcretePitch::Deg0,
            heading,
        };
    }

    ConcreteSlab {
        xyz: ObjectCoordinate::default(),
        width: ConcreteWidthLength::Four,
        length: ConcreteWidthLength::Four,
        pitch: ConcretePitch::Deg0,
        heading: fallback_heading,
    }
}

fn concrete_width_length_metres(length: ConcreteWidthLength) -> f64 {
    match length {
        ConcreteWidthLength::Two => 2.0,
        ConcreteWidthLength::Four => 4.0,
        ConcreteWidthLength::Eight => 8.0,
        ConcreteWidthLength::Sixteen => 16.0,
        _ => 4.0,
    }
}

fn width_length_from_metres(metres: f64) -> ConcreteWidthLength {
    match metres.round() as u32 {
        2 => ConcreteWidthLength::Two,
        4 => ConcreteWidthLength::Four,
        8 => ConcreteWidthLength::Eight,
        16 => ConcreteWidthLength::Sixteen,
        _ => ConcreteWidthLength::Four,
    }
}

fn ramp_height_steps(height: ConcreteHeight) -> u8 {
    (height as u8) + 1
}

fn height_from_step(step: u8) -> ConcreteHeight {
    let wire = step.saturating_sub(1).min(15);
    ConcreteHeight::try_from(wire).unwrap_or(ConcreteHeight::M4_00)
}

/// Absolute angular difference between two headings, normalised to [0, π].
fn heading_delta_radians(a: ObjectHeading, b: ObjectHeading) -> f64 {
    let mut diff = a.to_radians() - b.to_radians();
    while diff > std::f64::consts::PI {
        diff -= 2.0 * std::f64::consts::PI;
    }
    while diff < -std::f64::consts::PI {
        diff += 2.0 * std::f64::consts::PI;
    }
    diff.abs()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat_slab(x: f64, y: f64, z: u8) -> ObjectInfo {
        ObjectInfo::ConcreteSlab(ConcreteSlab {
            xyz: ObjectCoordinate::new((x * 16.0).round() as i16, (y * 16.0).round() as i16, z),
            width: ConcreteWidthLength::Four,
            length: ConcreteWidthLength::Four,
            pitch: ConcretePitch::Deg0,
            heading: ObjectHeading::NORTH,
        })
    }

    #[test]
    fn straight_ramp_connects_slab_surfaces_flush_up_and_down() {
        // Two 4x4 slabs at y=0 (surface z=1) and y=12 (surface z=5) -> 8m clear span, +4 Z steps (7.1°).
        let up = [flat_slab(0.0, 0.0, 0), flat_slab(0.0, 12.0, 4)];
        let (pieces, report) = plan(&up, BuildConfig::default()).unwrap();
        assert_eq!(report.severity, Severity::Ok);
        assert_eq!(report.max_lip_metres, 0.0);

        let mut z = 1u8;
        for obj in &pieces {
            let ObjectInfo::ConcreteRamp(r) = obj else {
                panic!("expected ascending ConcreteRamp, got {obj:?}");
            };
            assert_eq!(r.xyz.z, z, "ramp low edge must meet previous seam");
            z += ramp_height_steps(r.height);
        }
        assert_eq!(z, 5, "top of ramp must land flush on end slab surface");

        // Reverse: descending from surface z=5 down to surface z=1.
        let down = [flat_slab(0.0, 0.0, 4), flat_slab(0.0, 12.0, 0)];
        let (pieces, report) = plan(&down, BuildConfig::default()).unwrap();
        assert_eq!(report.severity, Severity::Ok);
        let mut z = 5u8;
        for obj in &pieces {
            let ObjectInfo::ConcreteRamp(r) = obj else {
                panic!("expected descending ConcreteRamp, got {obj:?}");
            };
            let h = ramp_height_steps(r.height);
            assert_eq!(r.xyz.z, z - h, "descending ramp low edge must be at z_end");
            z -= h;
        }
        assert_eq!(z, 1);
    }

    #[test]
    fn auto_lengths_eliminate_fixed_length_overlap_lip() {
        // 4x4 slabs at y=0 and y=14 -> 10m clear span (not divisible by 4m, but divisible by 2m).
        let guides = [flat_slab(0.0, 0.0, 0), flat_slab(0.0, 14.0, 4)];

        let (_, auto_report) = plan(&guides, BuildConfig::default()).unwrap();
        assert_eq!(auto_report.severity, Severity::Ok);
        assert!(auto_report.overlap_metres < 1e-6);

        let (_, fixed_report) = plan(
            &guides,
            BuildConfig {
                length_mode: LengthMode::Fixed,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(fixed_report.severity, Severity::Warn);
        assert!(fixed_report.overlap_metres > 1.5);
        assert!(fixed_report.warning.is_some());
    }

    #[test]
    fn flat_curved_bridge_stays_level_and_climbing_curve_warns_twist() {
        // Flat 90° curve of 3 slabs at z=4 (surface z=5): must not dip to z=3 in the middle.
        let flat_curve = [
            flat_slab(0.0, 0.0, 4),
            flat_slab(0.0, 12.0, 4),
            flat_slab(12.0, 12.0, 4),
        ];
        let (pieces, _) = plan(&flat_curve, BuildConfig::default()).unwrap();
        assert!(pieces.iter().all(|obj| matches!(
            obj,
            ObjectInfo::ConcreteSlab(s) if s.xyz.z == 4
        )));

        // Climbing 90° curve: warns about edge twist.
        let climbing_curve = [
            flat_slab(0.0, 0.0, 0),
            flat_slab(0.0, 10.0, 12),
            flat_slab(10.0, 10.0, 24),
        ];
        let (_, report) = plan(&climbing_curve, BuildConfig::default()).unwrap();
        assert_eq!(report.severity, Severity::Warn);
        assert!(report.max_twist_metres >= 0.08);
    }

    #[test]
    fn too_steep_ramp_reports_error() {
        // 4m clear span trying to climb 24 Z-steps (6m > 4m max single ramp height).
        let guides = [flat_slab(0.0, 0.0, 0), flat_slab(0.0, 8.0, 24)];
        let (_, report) = plan(
            &guides,
            BuildConfig {
                length_mode: LengthMode::Fixed,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(report.severity, Severity::Error);
    }

    #[test]
    fn sideways_guide_slab_honours_cross_track_width() {
        // Two 2x8 slabs rotated East so their 8m side spans across the North-bound ramp.
        let sideways = |y: f64, z: u8| {
            ObjectInfo::ConcreteSlab(ConcreteSlab {
                xyz: ObjectCoordinate::new(0, (y * 16.0).round() as i16, z),
                width: ConcreteWidthLength::Two,
                length: ConcreteWidthLength::Eight,
                pitch: ConcretePitch::Deg0,
                heading: ObjectHeading::EAST,
            })
        };
        let guides = [sideways(0.0, 0), sideways(10.0, 4)];
        let (pieces, report) = plan(&guides, BuildConfig::default()).unwrap();
        assert_eq!(report.width_metres, 8);
        assert!(pieces.iter().all(|obj| match obj {
            ObjectInfo::ConcreteRamp(r) => r.width == ConcreteWidthLength::Eight,
            ObjectInfo::ConcreteSlab(s) => s.width == ConcreteWidthLength::Eight,
            _ => false,
        }));
    }
}
