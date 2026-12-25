//! Arc-length contour re-parameterization and seam alignment for surface lofts.
//!
//! A loft section may be drawn with any number of vertices, any segment spacing and any start
//! vertex. Sampling the polyline at equal arc length removes the segment spacing and count, and
//! aligning the sampled ring to the previous one removes the seam shift; open contours are
//! reversed when running backwards pairs them closer.

use geom::DVec3;
use kernel::{KernelError, LoftContour, MAX_LOFT_SAMPLES, MIN_LOFT_SAMPLES, Result};

/// Smallest contour length accepted, in millimetres.
const MIN_CONTOUR_LENGTH: f64 = 1.0e-9;

pub(crate) fn resample_contour(contour: &LoftContour, samples: usize) -> Result<Vec<DVec3>> {
    resample_points(contour.points(), contour.is_closed(), samples)
}

/// Samples a polyline at equal arc length into `samples` points.
///
/// A closed contour covers the whole loop once without repeating its first point; an open contour
/// includes both endpoints.
pub(crate) fn resample_points(points: &[DVec3], closed: bool, samples: usize) -> Result<Vec<DVec3>> {
    if !(MIN_LOFT_SAMPLES..=MAX_LOFT_SAMPLES).contains(&samples) {
        return Err(KernelError::InvalidInput(format!(
            "a contour needs {MIN_LOFT_SAMPLES}..={MAX_LOFT_SAMPLES} samples, got {samples}"
        )));
    }
    let minimum = if closed { 3 } else { 2 };
    if points.len() < minimum {
        return Err(KernelError::InvalidInput(format!(
            "a {} contour needs at least {minimum} points",
            if closed { "closed" } else { "open" }
        )));
    }
    for (index, point) in points.iter().enumerate() {
        if !point.is_finite() || point.abs().max_element() > kernel::MAX_MESH_COORDINATE {
            return Err(KernelError::InvalidInput(format!(
                "contour point {index} is not finite inside the supported range"
            )));
        }
    }
    let segment_count = if closed { points.len() } else { points.len() - 1 };
    let mut cumulative = Vec::with_capacity(segment_count + 1);
    cumulative.push(0.0);
    for index in 0..segment_count {
        let start = points.get(index).copied().unwrap_or(DVec3::ZERO);
        let end = points.get((index + 1) % points.len()).copied().unwrap_or(DVec3::ZERO);
        let length = (end - start).length();
        if !length.is_finite() {
            return Err(KernelError::InvalidInput(format!("contour segment {index} has a non-finite length")));
        }
        let previous = cumulative.last().copied().unwrap_or(0.0);
        cumulative.push(previous + length);
    }
    let total = cumulative.last().copied().unwrap_or(0.0);
    if !total.is_finite() || total <= MIN_CONTOUR_LENGTH {
        return Err(KernelError::InvalidInput("a contour has no length to sample".into()));
    }
    let denominator = if closed { samples } else { samples - 1 };
    let mut result = Vec::with_capacity(samples);
    for step in 0..samples {
        let target = if closed {
            total * step as f64 / denominator as f64
        } else if step == 0 {
            0.0
        } else if step + 1 == samples {
            total
        } else {
            total * step as f64 / denominator as f64
        };
        let mut placed = *points.last().unwrap_or(&DVec3::ZERO);
        for index in 0..segment_count {
            let low = cumulative.get(index).copied().unwrap_or(0.0);
            let high = cumulative.get(index + 1).copied().unwrap_or(total);
            if target <= high || index + 1 == segment_count {
                let length = high - low;
                let from = points.get(index).copied().unwrap_or(DVec3::ZERO);
                let to = points.get((index + 1) % points.len()).copied().unwrap_or(from);
                let fraction = if length > 0.0 { ((target - low) / length).clamp(0.0, 1.0) } else { 0.0 };
                placed = from + (to - from) * fraction;
                break;
            }
        }
        if !placed.is_finite() {
            return Err(KernelError::InvalidInput("a resampled contour point is not finite".into()));
        }
        result.push(placed);
    }
    Ok(result)
}

pub(crate) fn align_contour(reference: &[DVec3], contour: &mut [DVec3], closed: bool) -> Result<()> {
    if reference.is_empty() || reference.len() != contour.len() {
        return Err(KernelError::InvalidInput(format!(
            "cannot align contours of {} and {} points",
            reference.len(),
            contour.len()
        )));
    }
    if closed {
        let count = contour.len();
        let mut best_shift = 0usize;
        let mut best_cost = f64::INFINITY;
        for shift in 0..count {
            let mut cost = 0.0;
            for index in 0..count {
                let other = reference.get(index).copied().unwrap_or(DVec3::ZERO);
                let point = contour.get((index + shift) % count).copied().unwrap_or(DVec3::ZERO);
                cost += (other - point).length_squared();
            }
            let tolerance = 1.0e-12 * best_cost.abs().max(1.0);
            if !best_cost.is_finite() || cost < best_cost - tolerance {
                best_cost = cost;
                best_shift = shift;
            }
        }
        contour.rotate_left(best_shift);
    } else {
        let forward = contour_cost(reference, contour);
        let reversed: Vec<DVec3> = contour.iter().rev().copied().collect();
        let backward = contour_cost(reference, &reversed);
        if backward < forward - 1.0e-12 * forward.abs().max(1.0) {
            contour.reverse();
        }
    }
    Ok(())
}

fn contour_cost(reference: &[DVec3], contour: &[DVec3]) -> f64 {
    reference.iter().zip(contour.iter()).map(|(a, b)| (*a - *b).length_squared()).sum()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::TruckKernel;
    use kernel::SolidKernel;

    fn distances(points: &[DVec3], closed: bool) -> Vec<f64> {
        let count = points.len();
        let segments = if closed { count } else { count - 1 };
        (0..segments)
            .filter_map(|index| {
                let a = points.get(index)?;
                let b = points.get((index + 1) % count)?;
                Some((*b - *a).length())
            })
            .collect()
    }

    #[test]
    fn open_uneven_segments_are_resampled_at_equal_arc_length() {
        let contour = LoftContour::open(vec![
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(1.0, 0.0, 0.0),
            DVec3::new(2.0, 0.0, 0.0),
            DVec3::new(10.0, 0.0, 0.0),
        ])
        .expect("open contour");
        let samples = TruckKernel::new().resample_contour(&contour, 5).expect("samples");
        assert_eq!(samples.len(), 5);
        assert!((samples[0] - DVec3::new(0.0, 0.0, 0.0)).length() < 1.0e-12);
        assert!((samples[4] - DVec3::new(10.0, 0.0, 0.0)).length() < 1.0e-12);
        let xs: Vec<f64> = samples.iter().map(|point| point.x).collect();
        for (index, expected) in [0.0, 2.5, 5.0, 7.5, 10.0].into_iter().enumerate() {
            assert!((xs[index] - expected).abs() < 1.0e-9, "sample {index}: {xs:?}");
        }
        for length in distances(&samples, false) {
            assert!((length - 2.5).abs() < 1.0e-9, "segment length {length}");
        }
    }

    #[test]
    fn closed_ring_ignores_segment_count_and_vertex_spacing() {
        // A 20 x 20 square with uneven extra vertices and a different start corner for section two.
        let first = LoftContour::closed(vec![
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(20.0, 0.0, 0.0),
            DVec3::new(20.0, 20.0, 0.0),
            DVec3::new(0.0, 20.0, 0.0),
        ])
        .expect("square");
        let second = LoftContour::closed(vec![
            DVec3::new(20.0, 0.0, 100.0),
            DVec3::new(20.0, 5.0, 100.0),
            DVec3::new(20.0, 20.0, 100.0),
            DVec3::new(10.0, 20.0, 100.0),
            DVec3::new(0.0, 20.0, 100.0),
            DVec3::new(0.0, 0.0, 100.0),
            DVec3::new(5.0, 0.0, 100.0),
        ])
        .expect("subdivided square");
        let kernel = TruckKernel::new();
        let reference = kernel.resample_contour(&first, 16).expect("reference");
        let mut target = kernel.resample_contour(&second, 16).expect("target");
        assert_eq!(target.len(), 16);
        for length in distances(&target, true) {
            assert!((length - 5.0).abs() < 1.0e-9, "uniform perimeter sample {length}");
        }
        kernel.align_contour(&reference, &mut target, true).expect("align");
        for (a, b) in reference.iter().zip(target.iter()) {
            assert!(
                (a.x - b.x).abs() < 1.0e-6 && (a.y - b.y).abs() < 1.0e-6 && (a.z + 100.0 - b.z).abs() < 1.0e-6,
                "aligned ring differs: {a:?} vs {b:?}"
            );
        }
    }

    #[test]
    fn open_contours_drawn_backwards_are_reversed_to_match() {
        let forward =
            LoftContour::open(vec![DVec3::new(0.0, 0.0, 0.0), DVec3::new(2.0, 0.0, 0.0), DVec3::new(10.0, 0.0, 0.0)])
                .expect("forward");
        let backward =
            LoftContour::open(vec![DVec3::new(10.0, 0.0, 0.0), DVec3::new(10.0, 4.0, 0.0), DVec3::new(0.0, 0.0, 0.0)])
                .expect("backward");
        let kernel = TruckKernel::new();
        let reference = kernel.resample_contour(&forward, 8).expect("reference");
        let mut target = kernel.resample_contour(&backward, 8).expect("target");
        kernel.align_contour(&reference, &mut target, false).expect("align");
        // The shapes differ in the middle; only the endpoint order is being tested.
        assert!((target[0] - reference[0]).length() < 1.0e-6);
        assert!((target[7] - reference[7]).length() < 1.0e-6);
        let square =
            LoftContour::open(vec![DVec3::new(0.0, 0.0, 0.0), DVec3::new(4.0, 0.0, 0.0), DVec3::new(4.0, 3.0, 0.0)])
                .expect("open polyline");
        let mut reversed_points = square.points().to_vec();
        reversed_points.reverse();
        let reversed = LoftContour::open(reversed_points).expect("reversed");
        let reference = kernel.resample_contour(&square, 10).expect("reference");
        let mut target = kernel.resample_contour(&reversed, 10).expect("target");
        kernel.align_contour(&reference, &mut target, false).expect("align");
        for (a, b) in reference.iter().zip(target.iter()) {
            assert!((*a - *b).length() < 1.0e-6, "open alignment: {a:?} vs {b:?}");
        }
    }

    #[test]
    fn hostile_contours_and_sizes_are_refused() {
        let good = LoftContour::open(vec![DVec3::ZERO, DVec3::new(10.0, 0.0, 0.0)]).expect("good");
        let kernel = TruckKernel::new();
        assert!(kernel.resample_contour(&good, 1).is_err());
        assert!(kernel.resample_contour(&good, MAX_LOFT_SAMPLES + 1).is_err());
        let mut target = kernel.resample_contour(&good, 4).expect("target");
        let reference = kernel.resample_contour(&good, 5).expect("reference");
        assert!(kernel.align_contour(&reference, &mut target, false).is_err());
        assert!(LoftContour::open(vec![DVec3::ZERO, DVec3::ZERO]).is_err());
        assert!(LoftContour::closed(vec![DVec3::ZERO, DVec3::X, DVec3::new(f64::NAN, 0.0, 0.0)]).is_err());
        assert!(LoftContour::closed(vec![DVec3::ZERO, DVec3::X]).is_err());
    }
}
