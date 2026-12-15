use insim::{core::heading::ObjectHeading, insim::ObjectInfo};
use noise::{NoiseFn, Perlin};
use rand_distr::{Distribution, Normal};

// scale determines how "large" the spatial patches are.
// 0.1 means the wobble changes slowly over 10 meters.
const SPATIAL_SCALE: f64 = 0.1;

/// Randomly jiggles each object's heading using Perlin spatial noise + Gaussian noise.
/// Returns the jiggled objects and the exact per-object heading deltas (in radians)
/// so [`reverse`] can undo or invert the jiggle.
pub fn jiggle(
    selection: &[ObjectInfo],
    spatial_intensity: f64,    // e.g., 5.0 degrees
    individual_intensity: f64, // e.g., 1.5 degrees
) -> (Vec<ObjectInfo>, Vec<f64>) {
    let mut output = Vec::with_capacity(selection.len());
    let mut deltas = Vec::with_capacity(selection.len());

    let seed = rand::random();
    let perlin = Perlin::new(seed);
    let normal = Normal::new(0.0, individual_intensity).unwrap();
    let mut rng = rand::rng();

    for obj in selection {
        let mut new_obj = obj.clone();

        let pos = new_obj.position().to_dvec3_metres();
        let current_rads = new_obj.heading().map(|h| h.to_radians()).unwrap_or(0.0);

        // 1. Get the Spatial "Trend" (Perlin)
        let trend = perlin.get([pos.x * SPATIAL_SCALE, pos.y * SPATIAL_SCALE]);
        let spatial_jiggle = trend * spatial_intensity.to_radians();

        // 2. Get the Individual "Bump" (Gaussian)
        let individual_jiggle = normal.sample(&mut rng).to_radians();

        // 3. Combine and Apply, recording the quantized delta so reverse is exact
        let final_rads = current_rads + spatial_jiggle + individual_jiggle;
        let applied_delta = if let Some(heading) = new_obj.heading_mut() {
            let next = ObjectHeading::from_radians(final_rads);
            let delta = next.to_radians() - current_rads;
            *heading = next;
            delta
        } else {
            0.0
        };

        deltas.push(applied_delta);
        output.push(new_obj);
    }

    (output, deltas)
}

/// Rotates each object by the negation of its corresponding delta from [`jiggle`].
pub fn reverse(selection: &[ObjectInfo], deltas: &[f64]) -> Vec<ObjectInfo> {
    selection
        .iter()
        .enumerate()
        .map(|(idx, obj)| {
            let mut new_obj = obj.clone();
            if let (Some(heading), Some(&delta)) = (new_obj.heading_mut(), deltas.get(idx)) {
                *heading = ObjectHeading::from_radians(heading.to_radians() - delta);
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
    fn reverse_restores_then_inverts_headings() {
        let original: Vec<_> = (0..5)
            .map(|i| {
                test_obj(
                    f64::from(i) * 2.0,
                    f64::from(i),
                    0,
                    ObjectHeading::from_degrees(f64::from(i) * 30.0),
                )
            })
            .collect();

        let (jiggled, deltas) = jiggle(&original, 15.0, 8.0);
        let restored = reverse(&jiggled, &deltas);
        for (orig, rest) in original.iter().zip(&restored) {
            assert_eq!(orig.heading(), rest.heading());
        }

        let inverted = reverse(&restored, &deltas);
        for ((orig, inv), &delta) in original.iter().zip(&inverted).zip(&deltas) {
            let expected =
                ObjectHeading::from_radians(orig.heading().unwrap().to_radians() - delta);
            assert_eq!(inv.heading().unwrap(), expected);
        }
    }
}
