//! Spectral sampling for the final render (Y35).
//!
//! The tracer is linear RGB by default. In the opt-in spectral mode one wavelength per path turns
//! scene colours into scalar spectra at that wavelength, glass uses a wavelength-dependent index
//! and Beer–Lambert absorption, and the wavelength's response curve converts the scalar radiance
//! back to linear sRGB through CIE 1931 XYZ. The response is clipped at zero and renormalised so a
//! flat unit spectrum integrates to white, which is what makes a neutral scene agree with the RGB
//! transport at the mode switch.
//!
//! The functions here are the CPU reading of the formulas transcribed in `gpu/shader.wgsl`; the
//! constants are the same numbers so a test and a picture mean one thing.
//!
//! Refuses: nothing. Every wavelength is clamped into the visible band and every channel is finite.

/// The shortest wavelength the spectral mode samples, in nanometres.
pub const MIN_WAVELENGTH_NM: f32 = 380.0;
/// The longest wavelength the spectral mode samples, in nanometres.
pub const MAX_WAVELENGTH_NM: f32 = 780.0;

/// The per-channel normalisation of the clipped RGB response so the uniform mean is white.
///
/// Computed once as `400 / ∫ response_c(λ) dλ` over 380..780 nm; the shader carries the same three
/// constants.
const RESPONSE_SCALE: [f32; 3] = [2.270_371_1, 3.466_611, 3.659_780_8];

/// One asymmetric Gaussian lobe of the Wyman–Sloan–Shirley analytic CIE fit.
fn lobe(wavelength: f32, mean: f32, left: f32, right: f32) -> f32 {
    let width = if wavelength < mean { left } else { right };
    let t = (wavelength - mean) / width;
    0.5_f32.mul_add(-(t * t), 0.0).exp()
}

/// The CIE 1931 2° standard observer's colour matching functions `(x̄, ȳ, z̄)` (Wyman et al. 2013).
pub fn cmf(wavelength: f32) -> [f32; 3] {
    let x = 1.056 * lobe(wavelength, 599.8, 37.9, 31.0) + 0.362 * lobe(wavelength, 442.0, 16.0, 26.7)
        - 0.065 * lobe(wavelength, 501.1, 20.4, 26.2);
    let y = 0.821 * lobe(wavelength, 568.8, 46.9, 40.5) + 0.286 * lobe(wavelength, 530.9, 16.3, 31.1);
    let z = 1.217 * lobe(wavelength, 437.0, 11.8, 36.0) + 0.681 * lobe(wavelength, 459.0, 26.0, 13.8);
    [x.max(0.0), y.max(0.0), z.max(0.0)]
}

/// The linear-sRGB response of one wavelength: clipped at zero and normalised so its uniform mean
/// over the band is `[1, 1, 1]`.
pub fn rgb_response(wavelength: f32) -> [f32; 3] {
    let [x, y, z] = cmf(wavelength);
    let r = 3.2406 * x - 1.5372 * y - 0.4986 * z;
    let g = -0.9689 * x + 1.8758 * y + 0.0415 * z;
    let b = 0.0557 * x - 0.2040 * y + 1.0570 * z;
    [r.max(0.0) * RESPONSE_SCALE[0], g.max(0.0) * RESPONSE_SCALE[1], b.max(0.0) * RESPONSE_SCALE[2]]
}

/// The RGB weights of one wavelength in the scene's spectral upsampling.
///
/// A partition of unity anchored at blue, green and red so white stays flat (`[1, 1, 1]` gives 1)
/// and a coloured value varies smoothly from short to long wavelengths.
pub fn basis(wavelength: f32) -> [f32; 3] {
    let t = ((wavelength - MIN_WAVELENGTH_NM) / (MAX_WAVELENGTH_NM - MIN_WAVELENGTH_NM)).clamp(0.0, 1.0);
    let blue = (1.0 - 2.0 * t).max(0.0);
    let red = (2.0 * t - 1.0).max(0.0);
    let green = 1.0 - blue - red;
    [red, green, blue]
}

/// The scalar value of a linear RGB colour at one wavelength.
pub fn spectral_scalar(colour: [f32; 3], wavelength: f32) -> f32 {
    let w = basis(wavelength);
    colour[0] * w[0] + colour[1] * w[1] + colour[2] * w[2]
}

/// The index of refraction of a dispersive pane at one wavelength, Cauchy-like around 550 nm.
pub fn spectral_index(ior: f32, dispersion: f32, wavelength: f32) -> f32 {
    let ratio = 550.0 / wavelength.max(MIN_WAVELENGTH_NM);
    let curve = ratio * ratio - 1.0;
    (ior + dispersion.clamp(0.0, 0.5) * curve).max(1.0)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn the_response_averages_to_white_over_the_band() {
        let steps = 4000;
        let mut sum = [0.0f64; 3];
        for step in 0..steps {
            let wavelength =
                MIN_WAVELENGTH_NM + (step as f32 + 0.5) * (MAX_WAVELENGTH_NM - MIN_WAVELENGTH_NM) / steps as f32;
            let response = rgb_response(wavelength);
            for (channel, value) in response.iter().enumerate() {
                assert!(*value >= 0.0, "a response is not negative: {response:?}");
                sum[channel] += f64::from(*value) / f64::from(steps);
            }
        }
        for (channel, value) in sum.iter().enumerate() {
            assert!((value - 1.0).abs() < 0.002, "channel {channel} mean is {value} rather than one");
        }
    }

    #[test]
    fn the_upsampling_basis_is_a_partition_of_unity_and_white_is_flat() {
        for step in 0..=40 {
            let wavelength = MIN_WAVELENGTH_NM + step as f32 * (MAX_WAVELENGTH_NM - MIN_WAVELENGTH_NM) / 40.0;
            let weights = basis(wavelength);
            let total: f32 = weights.iter().sum();
            assert!((total - 1.0).abs() < 1.0e-5, "the basis sums to {total} at {wavelength} nm");
            assert!((spectral_scalar([1.0, 1.0, 1.0], wavelength) - 1.0).abs() < 1.0e-5);
        }
        // Blue is at the short end, green in the middle and red at the long end.
        assert!(basis(400.0)[2] > 0.5 && basis(400.0)[0] == 0.0);
        assert!(basis(580.0)[1] > 0.9);
        assert!(basis(760.0)[0] > 0.5 && basis(760.0)[2] == 0.0);
        let short = spectral_scalar([0.0, 0.0, 1.0], 400.0);
        let long = spectral_scalar([1.0, 0.0, 0.0], 760.0);
        assert!(short > 0.5 && long > 0.5, "the ends carry their own colour: {short}, {long}");
    }

    #[test]
    fn dispersion_bends_blue_more_than_red_and_stays_at_least_one() {
        let blue = spectral_index(1.5, 0.2, 430.0);
        let green = spectral_index(1.5, 0.2, 550.0);
        let red = spectral_index(1.5, 0.2, 700.0);
        assert!(blue > green && green > red, "blue {blue}, green {green}, red {red}");
        assert!((green - 1.5).abs() < 1.0e-6, "the reference wavelength is the base index: {green}");
        assert!(spectral_index(1.0, 0.5, 380.0) >= 1.0, "an index never drops below one");
    }
}
