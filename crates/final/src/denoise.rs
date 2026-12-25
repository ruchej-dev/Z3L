//! The noise a render leaves behind, and the filter that takes it away.
//!
//! A path tracer at the sample counts a workshop waits for is grainy: the error of a Monte Carlo
//! estimator falls with the inverse square root of its samples, so the four-fold work that halves it
//! is the difference between a catalogue image and a preview. This module is the answer a production
//! renderer gives — a spatial filter guided by what each pixel actually saw — written once, in Rust,
//! and run by the host, so the filter that ships is the filter the tests measure. There is no second
//! implementation in WGSL to drift away from it.
//!
//! Three things travel beside a pixel's radiance. Its **variance** is tracked by the sample loop
//! (`gpu/shader.wgsl` accumulates the sum of squares beside the sum) and is the error bar everything
//! here reasons with. Its **guide** is what the primary ray met — the surface's albedo, shading and
//! geometric normals, distance, roughness, material id and primary shadow visibility — and it is
//! where an edge lives: two neighbouring pixels belong to one surface only when those agree. The
//! **edge-avoiding à-trous wavelet** (Dammertz et al. 2010) then widens its kernel level by level, and
//! since Y20 the brightness stop is paired with a variance-guided stop: two noisy pixels of one
//! surface differ by their own error bar and still average, while a converged pixel holds its edge.
//! The default filter runs [`LEVELS`] levels; the learned denoiser refines the same variance-guided
//! prior and restores the detail a wider kernel softens.
//!
//! Since Y41 direct light and diffuse indirect light are filtered apart for every render: the direct
//! frame keeps the ordinary filter, the indirect frame is demodulated by the primary albedo
//! ([`Frame::demodulate`]), filtered with a wider signal stop and multiplied back. The split keeps a
//! noisy bounce from deciding how much a sharp shadow is blurred, and the extended guide keeps a
//! shadow edge a step in its own right even on a uniform wall.
//!
//! The blend is ours: `α = 1 - (t/r)²` above the target, zero at and below it, where `r` is the
//! pixel's own relative error and `t` is [`TARGET_RELATIVE_ERROR`]. A pixel at the target error keeps
//! its raw samples, a converged pixel under it keeps them too so the filter leaves no permanent blur,
//! and a pixel whose quality is below the target takes the filter. The same test, `r < t` after
//! [`MIN_SAMPLES`], is what lets the tracer retire a pixel early: one threshold, one meaning, two
//! savings.
//!
//! What this is not: there is no temporal history (a final render is one image, not a sequence) and no
//! learned model (a denoiser we cannot explain is a denoiser we cannot debug). The reference project's
//! filter was measured before this was written — `plan/notes/Y1.md` and the note of Y4 — and its
//! numbers are a hypothesis, not a specification.
//!
//! Refuses: a frame whose pixel or guide count does not match its size is a [`FinalError::Accumulation`]
//! sentence, never a shifted image. A value that is not finite is treated as no light (a NaN radiance
//! has no mean to protect), and no arithmetic here divides by zero.
//!
//! Changes when: what the guide carries, the kernel, the threshold a pixel is held to, or the cost of
//! one image changes.

use crate::FinalError;

/// How many à-trous levels the default filter runs (Y41).
///
/// The Y36 reference bench measures one level best on its four fixtures at 32 and 64 samples
/// (interior daylight 0.299/0.288 RMSE against 0.305/0.295 for two and 0.317/0.305 for three; the
/// caustic through the pane 0.0130/0.0066 against 0.0135/0.0075 and 0.0140/0.0084; wood and parquet
/// 0.00125/0.00088 against 0.00199/0.00144 and 0.00239/0.00178), but the owner's kitchen at the
/// working 32-sample crop measures 26.72 dB at one level, 27.40 at two and 27.38 at three against the
/// 512-sample reference (old default 27.07). Two levels therefore beat the old render on the kitchen
/// and still beat it on every bench fixture, so two is the measured default; a diagnostic may ask
/// for zero to [`MAX_LEVELS`].
pub const LEVELS: u32 = 2;

/// The most à-trous levels a diagnostic may ask for (Y40, Y41).
pub const MAX_LEVELS: u32 = 3;

/// The fewest samples a pixel takes before it may retire early.
///
/// A variance estimated from one or two samples says nothing, so a pixel is traced to at least this
/// count whatever the picture looks like; below it the blend keeps the raw grain rather than smear
/// five samples across a sixteen-pixel kernel (`blend_weight`). A pixel whose samples all came back
/// black has no error bar yet either and never retires on that zero spread.
pub const MIN_SAMPLES: u32 = 32;

/// The relative error at which the blend hands the pixel its raw samples (Y41).
///
/// A pixel at this error keeps the samples it was traced with; a converged pixel under it keeps
/// them too, and a pixel whose error is above it takes `blend_weight = 1 - (t / r)²` of the filter.
/// The old value was a fifth of a percent — the file's quantisation — which made the weight about one
/// at every working sample count, so the filtered picture all but replaced the samples. This value is
/// measured from the Y40 matrix at thirty-two samples: the median pixel of the studio still life
/// carries a relative error of 3.7 % and the ninetieth percentile 8.9 %, so the blend boundary sits
/// at 2 % and the working range lies above it — `1 - (t/r)²` is 0.71 at the median and 0.95 at the
/// ninetieth percentile rather than 1.000 (`plan/notes/Y41.md`).
pub const TARGET_RELATIVE_ERROR: f32 = 0.02;

/// The brightness-stop sigma of the demodulated diffuse-indirect filter (Y21).
///
/// The demodulated irradiance is smooth in expectation, so the relative signal stop that protects a
/// reflection on glass is widened to let its noise average; the guide's geometry stops still protect
/// every fold and every distance step.
pub const DEMODULATED_SIGNAL_SIGMA: f32 = 3.0;

/// The relative error at which a pixel stops being traced, before the filter blend's own target.
///
/// The blend target is a twentieth of a code value, which almost no pixel reaches at the sample
/// counts a person waits for, so using it as the retirement gate meant no pixel ever retired and
/// every run paid for the whole image on every sample. An earlier one-percent retirement gate (Y39)
/// was unreachable on the Y82 kitchen at 512 samples: the median pixel's relative standard error is
/// about 22 % at 32 samples, 13.5 % at 128 and 9.9 % at 256, so not one pixel retired in a 64- or
/// 128-sample run. Retirement now asks for twelve percent (Y89): the bright, well-lit surfaces stop
/// costing samples once their error bar is under that bound, while the noisy indirect pixels keep
/// tracing. The 1.5-sigma confidence bound still applies, so the standard-error bar is eight percent.
pub const RETIRE_RELATIVE_ERROR: f32 = 0.12;

/// How many standard errors wide the retirement bound is (Y39).
///
/// The error bar is estimated from the pixel's own sum of squares, and a sample variance from a
/// heavy-tailed distribution underestimates the true spread at low sample counts, so a pixel could
/// stop with a wrong mean long before the requested count. Retirement therefore asks for a wider
/// confidence bound: the estimated standard error times this factor must stay under
/// [`RETIRE_RELATIVE_ERROR`]. One and a half standard errors delays a synthetic heavy-tail pixel
/// from the thirty-second sample to hundreds later while a smooth pixel whose error is already
/// well under the target still retires at [`MIN_SAMPLES`].
pub const RETIRE_CONFIDENCE: f32 = 1.5;

/// The standard-error fraction a pixel must drop under before it may retire.
///
/// This is [`RETIRE_RELATIVE_ERROR`] divided by [`RETIRE_CONFIDENCE`], and it is the one number
/// both the host's [`retires`] and the shader's retirement test compare the estimated error
/// against.
pub const RETIRE_ERROR_BAR: f32 = RETIRE_RELATIVE_ERROR / RETIRE_CONFIDENCE;

/// The luminance a pixel's noise is measured against, Rec. 709's weights.
pub const LUMINANCE: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// The dimmest light a relative error is measured against, in linear radiance.
///
/// A black pixel has no relative error — `0.2/0.0` says nothing — and this is dark enough that the
/// absolute error there is invisible. Without the floor every pixel of a shadow would divide by
/// nothing and never converge.
pub const LIGHT_FLOOR: f32 = 1.0e-3;

/// How different two albedos must be for the filter to treat them as two surfaces.
///
/// The stop falls as `1 / (1 + (Δ/σ)²)`, so an albedo step of this size halves the weight and one of
/// five times this size keeps a hundredth of it. The value is a *grain*: a woodgrain step between two
/// neighbouring texels is a few percent of the board's albedo — a tenth of it was enough to smear the
/// decor into a flat board (Y9, and `plan/notes/Y9.md` measures it) — while noise in the radiance
/// carries no albedo at all. The stop can be this tight because the guide is exact: one primary ray
/// from the pixel's centre, not an estimate and not a jittered sample, so an albedo step is the
/// surface's own and never the sampler's.
pub const SIGMA_ALBEDO: f32 = 0.012;

/// How fast a turn of the surface stops the filter, as the power of the cosine the normals make.
///
/// Two normals ten degrees apart keep 0.61 of their weight, thirty degrees keep 0.01 and a fold of
/// ninety degrees keeps nothing, so a cabinet's corners are never blurred while a curved shell is.
pub const SIGMA_NORMAL: i32 = 32;

/// How fast a turn of the geometric normal stops the filter (Y41).
///
/// A smooth primitive's triangles turn a few degrees each, so this power is gentler than the shading
/// normal's: ten degrees keep 0.90 of the weight, thirty keep 0.43 and a ninety-degree fold keeps
/// nothing. The geometric normal stays beside the shading one so a bumped or mapped surface cannot
/// hide a real geometric edge from the filter.
pub const SIGMA_GEOMETRIC_NORMAL: i32 = 8;

/// How different two roughnesses may be before they are two finishes (Y41).
///
/// A roughness step of 0.05 halves the weight and one of 0.25 keeps a twenty-sixth; a board and the
/// lacquer beside it never average their radiance into one another.
pub const SIGMA_ROUGHNESS: f32 = 0.05;

/// How different two primary-vertex shadow visibilities may be before the shadow edge stops the filter
/// (Y41).
///
/// Visibility is the averaged luminance of the primary shadow rays, zero blocked and one clear. A
/// shadow step of one keeps `1 / (1 + (1 / 0.05)²) = 0.0025`, a penumbra step of a tenth keeps 0.2,
/// and the sample noise of a visibility estimate (a few hundredths) still averages.
pub const SIGMA_VISIBILITY: f32 = 0.05;

/// How far a neighbour may sit off the plane the centre pixel's depth implies.
///
/// A distance in millimetres would be wrong on a surface seen at a glancing angle, whose depth changes
/// by hundreds of millimetres across the image: the tolerance is this share of the pixel's own
/// distance, so three metres of distance tolerates sixty millimetres.
pub const SIGMA_DISTANCE: f32 = 0.02;

/// The smallest tolerance of the distance stop, in millimetres, so a close-up is not exact to the bit.
pub const DISTANCE_FLOOR: f32 = 1.0;

/// The distance a primary ray reports when it met nothing, in millimetres.
///
/// The tracer's own far plane: the background is one surface at one distance, so a ray that leaves the
/// room is never mixed into a board in front of it.
pub const FAR_AWAY: f32 = 1.0e7;

/// The fewest pixels worth sharing a level between threads, so a unit test is not a thread each.
const PARALLEL_PIXELS: usize = 1 << 17;

/// How many times the three-by-three median luminance a pixel may be before it is taken for a
/// firefly and scaled back to it.
///
/// The guard is for a true outlier — a caustic through glass landing on one pixel — and not for
/// ordinary Monte Carlo noise in a dim room. A four-times median flagged fifteen percent of the
/// pixels of a 128-sample dim kitchen and crushed their light to the median, darkening the whole
/// picture by a third; thirty-two times the median, with the floor below, leaves every fluctuating
/// dark pixel alone and still takes a sample that is orders of magnitude brighter than its
/// neighbours.
const FIREFLY_RATIO: f32 = 32.0;

/// The relative error above which a pixel is uncertain enough for the wider local spike guard (Y45).
///
/// A single rare indirect sample gives a pixel a mean far above its neighbours and an error bar of
/// the same order as the mean; a resolved highlight of the same brightness has many agreeing
/// samples and a much smaller error bar. Half the mean is the boundary that separates the firefly
/// from the highlight in the etalon frame (`plan/notes/Y45.md`).
const FIREFLY_UNCERTAINTY: f32 = 0.5;

/// How many times its local median an uncertain pixel may be before it is taken for an indirect
/// firefly and scaled back to the median (Y45).
///
/// The split demodulated-indirect filter uses [`DEMODULATED_SIGNAL_SIGMA`] = 3.0 so ordinary
/// bounce noise averages; that wide brightness stop also lets one rare indirect sample become a
/// several-pixel white star. Four times the median with an error bar past
/// [`FIREFLY_UNCERTAINTY`] is that spike, and leaves the converged highlights above it untouched.
const FIREFLY_UNCERTAIN_RATIO: f32 = 4.0;

/// The dimmest light a firefly is judged against, so noise in a black corner is not medalled.
const FIREFLY_FLOOR: f32 = 0.02;

/// How much a neighbour's brightness may differ from the centre's before the tap is down-weighted.
///
/// The three geometric guides know a board from the air and a face from a fold; they know nothing of
/// a small bright reflection on a smooth glass ball, whose albedo and normal vary as slowly as the
/// glass around it. Without a stop on the signal itself the filter averaged a softbox's reflection
/// into the glass like so much noise — the blurred, low-resolution look the owner saw beside
/// Cycles' crisp highlight (U166). The stop is relative to the brighter of the two, so it is the
/// same on a lamp-lit board and in a dark corner.
///
/// Both ends are written (Y41): a 20 % step between neighbours keeps `1 / (1 + (0.2 / 0.1)²) = 0.20`
/// of its weight — barely a fifth, where the old `0.4` kept four fifths — while a 2 % difference of
/// ordinary sample noise keeps `0.96`, so the variance-guided stop beside it still averages one
/// surface. The demodulated indirect frame uses [`DEMODULATED_SIGNAL_SIGMA`] instead, because its
/// irradiance is smooth and its noise is the signal to average.
pub const SIGMA_RADIANCE: f32 = 0.1;

/// The width of the variance-guided brightness stop in the default filter.
///
/// A noise difference between two pixels is judged against their own variances: a flat wall at
/// thirty-two samples may differ by a fifth of its radiance and still be one surface, while a
/// converged pixel's neighbour is held to a much tighter difference. `k` widens the allowance with
/// the error bar; the relative brightness stop above remains as a floor for pixels whose variance
/// has not yet been measured.
pub const SIGMA_VARIANCE: f32 = 2.0;

/// The à-trous levels and variance allowance of the learned denoiser's prior (Y20).
///
/// The learned network refines the same variance-guided picture the plain Denoise path writes, so a
/// person can compare the two without a second filter hiding under the checkbox; the residual
/// restores fine detail and removes the grain that survives the prior.
pub const LEARNED_LEVELS: u32 = LEVELS;

/// The variance stop's width in the learned denoiser's prior.
pub const LEARNED_SIGMA_VARIANCE: f32 = SIGMA_VARIANCE;

/// The radiance below which the signal stop does not judge a relative difference, so a dark pixel's
/// small absolute noise is not mistaken for an edge.
const RADIANCE_FLOOR: f32 = 0.02;

/// B3-spline weights of one tap, the kernel of the à-trous pass; they sum to one.
const KERNEL: [f32; 5] = [1.0 / 16.0, 1.0 / 4.0, 3.0 / 8.0, 1.0 / 4.0, 1.0 / 16.0];

/// What the primary ray met at one pixel: its surface, finish and shadow.
///
/// This is the whole of the filter's knowledge of the scene: the albedo, shading and geometric
/// normals and distance say where one surface ends, the material id and roughness keep two finishes
/// apart, and the visibility is the primary-vertex shadow term that makes a shadow edge an edge even
/// on a uniform wall (Y41). A ray that met nothing reports the studio's own colour, its own
/// directions, [`FAR_AWAY`], the studio's finish and zero visibility.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Guide {
    /// The linear albedo of the surface, or the studio the ray saw.
    pub albedo: [f32; 3],
    /// The shading normal that faced the ray; [`Guide::unit_normal`] makes it a unit vector.
    pub normal: [f32; 3],
    /// The geometric normal of the face the ray met (Y41).
    pub geometric_normal: [f32; 3],
    /// How far the primary ray travelled, in millimetres.
    pub distance: f32,
    /// The surface's roughness after decor and noise, or the studio's own.
    pub roughness: f32,
    /// A stable id of the face's material: finish, coat, decor pictures and relief (Y41).
    pub material_id: u32,
    /// The averaged primary-vertex shadow visibility: zero blocked, one clear (Y41).
    pub visibility: f32,
}

impl Guide {
    /// The same guide with its normal scaled to unit length, a zero vector taken as the `+Z` axis.
    pub fn unit_normal(&self) -> [f32; 3] {
        unit_or_z(self.normal)
    }

    /// The same for the geometric normal, a zero vector taken as the `+Z` axis.
    pub fn unit_geometric_normal(&self) -> [f32; 3] {
        unit_or_z(self.geometric_normal)
    }
}

/// One normal made unit length, a zero or broken vector taken as the `+Z` axis.
fn unit_or_z(normal: [f32; 3]) -> [f32; 3] {
    let [x, y, z] = normal;
    let length = (x * x + y * y + z * z).sqrt();
    if !length.is_finite() || length <= 0.0 {
        return [0.0, 0.0, 1.0];
    }
    [x / length, y / length, z / length]
}

/// One pixel's samples as the filter reads them: their mean, the variance of that mean, and how many.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    /// The mean linear radiance of the pixel's samples.
    pub mean: [f32; 3],
    /// The variance of that mean, per channel, in squared radiance.
    pub variance: [f32; 3],
    /// How many samples the mean averages, which is what the blend's error bar rests on.
    pub count: u32,
}

/// One image's pixels and guides, which is everything the filter reads.
///
/// The two slices are the same length and are indexed together, so a caller cannot hand over a guide
/// that belongs to another pixel. Construction checks that once instead of on every tap.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    width: u32,
    height: u32,
    pixels: Vec<Sample>,
    guides: Vec<Guide>,
}

impl Frame {
    /// A frame of `width` by `height` pixels, or a refusal when the slices do not fit it.
    pub fn new(width: u32, height: u32, pixels: Vec<Sample>, guides: Vec<Guide>) -> Result<Self, FinalError> {
        let expected = u64::from(width).checked_mul(u64::from(height));
        let fitted = expected == Some(pixels.len() as u64) && guides.len() == pixels.len() && !pixels.is_empty();
        if !fitted {
            return Err(FinalError::Accumulation {
                pixels: pixels.len().min(guides.len()),
                width,
                height,
                samples: pixels.first().map_or(0, |pixel| pixel.count),
            });
        }
        Ok(Self { width, height, pixels, guides })
    }

    /// The image width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// The image height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The pixels, row-major from the top.
    pub fn pixels(&self) -> &[Sample] {
        &self.pixels
    }

    /// The guides, row-major from the top and beside their pixels.
    pub fn guides(&self) -> &[Guide] {
        &self.guides
    }

    /// One pixel, or `None` outside the image.
    pub fn sample_at(&self, x: u32, y: u32) -> Option<&Sample> {
        self.index(x, y).and_then(|at| self.pixels.get(at))
    }

    /// One guide, or `None` outside the image.
    pub fn guide_at(&self, x: u32, y: u32) -> Option<&Guide> {
        self.index(x, y).and_then(|at| self.guides.get(at))
    }

    /// The radiance of every pixel after the filter, row-major and unblended.
    ///
    /// These are what the à-trous levels produce on their own; [`Frame::denoise`] is the value a
    /// picture is made of.
    pub fn filtered(&self) -> Vec<[f32; 3]> {
        self.filtered_with_signal(SIGMA_RADIANCE)
    }

    /// The same à-trous filter with the brightness stop's own sigma (Y21): the demodulated indirect
    /// irradiance is smooth in expectation, so a wider stop lets its noise average instead of being
    /// frozen by the relative signal test a combined radiance picture needs.
    pub fn filtered_with_signal(&self, signal_sigma: f32) -> Vec<[f32; 3]> {
        self.filtered_with(signal_sigma, LEVELS, SIGMA_VARIANCE)
    }

    /// The same filter with explicit levels and variance guidance: the learned denoiser's wider
    /// prior (`LEARNED_LEVELS`, `LEARNED_SIGMA_VARIANCE`) and the plain filter's own numbers.
    pub fn filtered_with(&self, signal_sigma: f32, levels: u32, variance_gain: f32) -> Vec<[f32; 3]> {
        self.filtered_with_cancel(signal_sigma, levels, variance_gain, &|| false).unwrap_or_default()
    }

    fn filtered_with_cancel(
        &self,
        signal_sigma: f32,
        levels: u32,
        variance_gain: f32,
        cancel: &(impl Fn() -> bool + Sync),
    ) -> Option<Vec<[f32; 3]>> {
        if cancel() {
            return None;
        }
        let mut source: Vec<[f32; 3]> = self.pixels.iter().map(|pixel| finite(pixel.mean)).collect();
        // Zero levels is the samples themselves: no firefly guard and no kernel runs, so the picture
        // a diagnostic with `--denoise-levels 0` writes is the raw average unchanged (Y40).
        if levels == 0 {
            return Some(source);
        }
        // A caustic through glass can land a whole sample on a bright face once in a thousand draws:
        // a bright speck survives every average and the filter spreads it into a stain. A three-by-
        // three median of luminance suppresses a speck while a straight edge keeps its own side's
        // median, and the pixel is scaled to that median rather than replaced channel by channel so
        // its hue stays its own (U165). The demodulated indirect frame's wide brightness stop makes a
        // single rare sample a local spike at a much lower ratio (Y45), so an uncertain pixel above
        // four times its median is taken too; a converged highlight at the same brightness keeps its
        // small error bar and is left alone.
        let width = self.width as usize;
        if width > 2 && self.height > 2 {
            let mut medians = vec![0.0f32; source.len()];
            for y in 0..self.height as usize {
                if cancel() {
                    return None;
                }
                for x in 0..width {
                    let mut window = [0.0f32; 9];
                    let mut count = 0usize;
                    for dy in -1i32..=1 {
                        for dx in -1i32..=1 {
                            let nx = (x as i32 + dx).clamp(0, width as i32 - 1) as usize;
                            let ny = (y as i32 + dy).clamp(0, self.height as i32 - 1) as usize;
                            if let Some(value) = source.get(ny * width + nx) {
                                window[count] = luminance(*value);
                                count += 1;
                            }
                        }
                    }
                    let slice = &mut window[..count];
                    slice.sort_by(|a, b| a.total_cmp(b));
                    medians[y * width + x] = slice[count / 2];
                }
            }
            for (index, pixel) in source.iter_mut().enumerate() {
                let Some(median) = medians.get(index).copied() else { continue };
                let brightness = luminance(*pixel);
                let sample = self.pixels.get(index).copied().unwrap_or_default();
                let uncertain = relative_error(sample.mean, sample.variance) > FIREFLY_UNCERTAINTY;
                let spike = brightness > median.max(FIREFLY_FLOOR) * FIREFLY_RATIO
                    || (uncertain && brightness > median.max(FIREFLY_FLOOR) * FIREFLY_UNCERTAIN_RATIO);
                if spike && brightness > 0.0 {
                    let scale = median / brightness;
                    *pixel = [pixel[0] * scale, pixel[1] * scale, pixel[2] * scale];
                }
            }
        }
        if cancel() {
            return None;
        }
        let mut target = vec![[0.0f32; 3]; source.len()];
        // The normals are made unit once instead of once per tap, which is a square root per pixel
        // and level rather than twenty-five.
        let normals: Vec<[f32; 3]> = self.guides.iter().map(Guide::unit_normal).collect();
        let geometric_normals: Vec<[f32; 3]> = self.guides.iter().map(Guide::unit_geometric_normal).collect();
        let variances: Vec<f32> = self.pixels.iter().map(|pixel| luminance(finite(pixel.variance)).max(0.0)).collect();
        let mut gradients: Vec<(f32, f32)> = Vec::with_capacity(self.pixels.len());
        for y in 0..self.height {
            if cancel() {
                return None;
            }
            for x in 0..self.width {
                gradients.push(self.distance_gradient(x, y));
            }
        }
        let width = self.width as usize;
        // A level is one pass over the whole image and every row of it is independent, so the rows are
        // shared out: a megapixel of the configured levels is a fraction of one core's second on
        // several, and the render beside it has the frames' worth of work. A picture too small to pay
        // for a thread's own start-up keeps one thread.
        let cores = if source.len() >= PARALLEL_PIXELS {
            std::thread::available_parallelism().map(|count| count.get()).unwrap_or(1)
        } else {
            1
        };
        let threads = cores.clamp(1, (self.height as usize).max(1));
        let band = (self.height as usize).div_ceil(threads).max(1);
        for level in 0..levels {
            if cancel() {
                return None;
            }
            let step = 1i32 << level;
            let (rows, source_now) = (self.height, &source);
            let run = |first: usize, chunk: &mut [[f32; 3]]| {
                for (row, line) in chunk.chunks_mut(width).enumerate() {
                    if cancel() {
                        return;
                    }
                    let Some(y) = u32::try_from(first + row).ok().filter(|y| *y < rows) else { continue };
                    for (x, slot) in line.iter_mut().enumerate() {
                        *slot = self.filter_at(
                            source_now,
                            &normals,
                            &geometric_normals,
                            &variances,
                            &gradients,
                            x as u32,
                            y,
                            step,
                            signal_sigma,
                            variance_gain,
                        );
                    }
                }
            };
            if threads == 1 {
                run(0, &mut target);
            } else {
                std::thread::scope(|scope| {
                    for (index, chunk) in target.chunks_mut(band * width).enumerate() {
                        let run = &run;
                        scope.spawn(move || run(index * band, chunk));
                    }
                });
            }
            if cancel() {
                return None;
            }
            std::mem::swap(&mut source, &mut target);
        }
        Some(source)
    }

    /// The frame split by albedo for a demodulated diffuse-indirect filter, and the albedo itself.
    ///
    /// Each sample's mean and variance are divided by the primary hit's albedo channel by channel
    /// (the albedo is a clamped reflectance in 0.02..=1), and the guide's albedo is flattened so the
    /// filter stops only on geometry, not on the picture painted on the board. Filtering the
    /// irradiance and multiplying the albedo back afterwards keeps a decor's contrast while the
    /// noise on it is smoothed (`Frame::denoise_demodulated`, Y21).
    pub fn demodulate(&self) -> (Frame, Vec<[f32; 3]>) {
        let mut pixels = Vec::with_capacity(self.pixels.len());
        let mut albedo = Vec::with_capacity(self.pixels.len());
        let mut guides = self.guides.clone();
        for (index, sample) in self.pixels.iter().enumerate() {
            let guide = self.guides.get(index).copied().unwrap_or_default();
            let reflectance = guide.albedo.map(|value| if value.is_finite() { value.clamp(0.02, 1.0) } else { 1.0 });
            let divide = |value: f32, by: f32| if value.is_finite() { (value / by).max(0.0) } else { 0.0 };
            pixels.push(Sample {
                mean: [
                    divide(sample.mean[0], reflectance[0]),
                    divide(sample.mean[1], reflectance[1]),
                    divide(sample.mean[2], reflectance[2]),
                ],
                variance: [
                    divide(sample.variance[0], reflectance[0] * reflectance[0]),
                    divide(sample.variance[1], reflectance[1] * reflectance[1]),
                    divide(sample.variance[2], reflectance[2] * reflectance[2]),
                ],
                count: sample.count,
            });
            albedo.push(reflectance);
            if let Some(guide) = guides.get_mut(index) {
                guide.albedo = [0.5, 0.5, 0.5];
            }
        }
        let frame = Frame { width: self.width, height: self.height, pixels, guides };
        (frame, albedo)
    }

    /// The demodulated filter: irradiance filtered with the guide, radiance restored by the albedo.
    pub fn denoise_demodulated(&self) -> Vec<[f32; 3]> {
        let (frame, albedo) = self.demodulate();
        let irradiance = frame.denoise_with_signal_sigma(DEMODULATED_SIGNAL_SIGMA);
        irradiance
            .iter()
            .zip(&albedo)
            .map(|(light, reflectance)| {
                [light[0] * reflectance[0], light[1] * reflectance[1], light[2] * reflectance[2]]
            })
            .collect()
    }

    /// The radiance of every pixel after the filter and the blend: the picture the render writes.
    ///
    /// The blend is the pixel's own error bar against [`TARGET_RELATIVE_ERROR`]: a converged pixel is
    /// left exactly as it was traced, so the filter adds no blur of its own to an image that did not
    /// need it.
    pub fn denoise(&self) -> Vec<[f32; 3]> {
        self.denoise_with_signal_sigma(SIGMA_RADIANCE)
    }

    /// The wider variance-guided prior the learned denoiser refines (Y20).
    pub fn denoise_learned(&self) -> Vec<[f32; 3]> {
        self.denoise_with(SIGMA_RADIANCE, LEARNED_LEVELS, LEARNED_SIGMA_VARIANCE)
    }

    /// The learned denoiser's prior for the demodulated diffuse indirect part of a budget run (Y21).
    pub fn denoise_learned_demodulated(&self) -> Vec<[f32; 3]> {
        self.denoise_with(DEMODULATED_SIGNAL_SIGMA, LEARNED_LEVELS, LEARNED_SIGMA_VARIANCE)
    }

    /// The filter and blend with a chosen brightness-stop sigma (Y21), for a demodulated part.
    pub fn denoise_with_signal_sigma(&self, signal_sigma: f32) -> Vec<[f32; 3]> {
        self.denoise_with(signal_sigma, LEVELS, SIGMA_VARIANCE)
    }

    /// The filter and blend with explicit levels, signal and variance stops.
    pub fn denoise_with(&self, signal_sigma: f32, levels: u32, variance_gain: f32) -> Vec<[f32; 3]> {
        self.denoise_with_cancel(signal_sigma, levels, variance_gain, &|| false).unwrap_or_default()
    }

    /// The same filter that stops when `progress` is cancelled (Y43).
    pub(crate) fn denoise_with_progress(
        &self,
        signal_sigma: f32,
        levels: u32,
        variance_gain: f32,
        progress: &crate::gpu::Progress,
    ) -> Option<Vec<[f32; 3]>> {
        self.denoise_with_cancel(signal_sigma, levels, variance_gain, &|| progress.cancelled())
    }

    fn denoise_with_cancel(
        &self,
        signal_sigma: f32,
        levels: u32,
        variance_gain: f32,
        cancel: &(impl Fn() -> bool + Sync),
    ) -> Option<Vec<[f32; 3]>> {
        if cancel() {
            return None;
        }
        if levels == 0 {
            return Some(self.pixels.iter().map(|pixel| finite(pixel.mean)).collect());
        }
        let filtered = self.filtered_with_cancel(signal_sigma, levels, variance_gain, cancel)?;
        let width = self.width as usize;
        let mut out = Vec::with_capacity(self.pixels.len());
        for row in self.pixels.chunks(width.max(1)) {
            if cancel() {
                return None;
            }
            for pixel in row {
                let index = out.len();
                let filtered = filtered.get(index).copied().unwrap_or([0.0; 3]);
                let weight = blend_weight(pixel.count, pixel.mean, pixel.variance);
                let raw = finite(pixel.mean);
                out.push([
                    raw[0] + (filtered[0] - raw[0]) * weight,
                    raw[1] + (filtered[1] - raw[1]) * weight,
                    raw[2] + (filtered[2] - raw[2]) * weight,
                ]);
            }
        }
        Some(out)
    }

    /// The pixel index of one coordinate, or `None` outside the image.
    fn index(&self, x: u32, y: u32) -> Option<usize> {
        if x >= self.width || y >= self.height {
            return None;
        }
        usize::try_from(u64::from(y) * u64::from(self.width) + u64::from(x)).ok()
    }

    /// One pixel of one à-trous level: the guide-stopped weighted mean of its neighbourhood.
    #[allow(clippy::too_many_arguments)]
    fn filter_at(
        &self,
        source: &[[f32; 3]],
        normals: &[[f32; 3]],
        geometric_normals: &[[f32; 3]],
        variances: &[f32],
        gradients: &[(f32, f32)],
        x: u32,
        y: u32,
        step: i32,
        signal_sigma: f32,
        variance_gain: f32,
    ) -> [f32; 3] {
        let Some(centre_at) = self.index(x, y) else { return [0.0; 3] };
        let centre = self.guides.get(centre_at).copied().unwrap_or_default();
        let centre_normal = normals.get(centre_at).copied().unwrap_or([0.0, 0.0, 1.0]);
        let centre_geometric = geometric_normals.get(centre_at).copied().unwrap_or([0.0, 0.0, 1.0]);
        let raw = finite(source.get(centre_at).copied().unwrap_or([0.0; 3]));
        // The depth a neighbour is compared against is the one the centre's own surface predicts, not
        // the centre's depth: on a floor seen at a glancing angle a neighbour sixteen pixels away is
        // hundreds of millimetres further, and it is still the same floor.
        let (gradient_x, gradient_y) = gradients.get(centre_at).copied().unwrap_or((0.0, 0.0));
        let tolerance = SIGMA_DISTANCE * centre.distance.abs().max(DISTANCE_FLOOR);
        let (x, y) = (i64::from(x), i64::from(y));
        // The five columns and rows the kernel reads, clamped to the picture and worked out once: a tap
        // outside the image is the edge pixel, and its offset is still the one the prediction needs.
        let columns: [(usize, i32); KERNEL.len()] = std::array::from_fn(|tap| {
            let offset = (tap as i32 - 2) * step;
            (self.clamped_column(x + i64::from(offset)), offset)
        });
        let rows: [(usize, i32); KERNEL.len()] = std::array::from_fn(|tap| {
            let offset = (tap as i32 - 2) * step;
            (self.clamped_row(y + i64::from(offset)), offset)
        });
        let mut sum = [0.0f32; 3];
        let mut total = 0.0f32;
        for (tap_y, kernel_y) in KERNEL.iter().enumerate() {
            let Some(&(row, offset_y)) = rows.get(tap_y) else { continue };
            for (tap_x, kernel_x) in KERNEL.iter().enumerate() {
                let Some(&(column, offset_x)) = columns.get(tap_x) else { continue };
                // The two-dimensional kernel is the product of the two one-dimensional ones: a corner
                // tap is a two-hundred-and-fifty-sixth and the centre is a hundred and forty-four
                // sixteenths.
                let mut weight = kernel_x * kernel_y;
                let other_at = row.saturating_add(column);
                let value = source.get(other_at).copied().unwrap_or([0.0; 3]);
                if offset_x != 0 || offset_y != 0 {
                    let other = self.guides.get(other_at).copied().unwrap_or_default();
                    let other_normal = normals.get(other_at).copied().unwrap_or([0.0, 0.0, 1.0]);
                    let other_geometric = geometric_normals.get(other_at).copied().unwrap_or([0.0, 0.0, 1.0]);
                    weight *= edge_weight(
                        (&centre, &centre_normal, &centre_geometric),
                        (&other, &other_normal, &other_geometric),
                        (gradient_x, gradient_y),
                        (offset_x, offset_y),
                        tolerance,
                    );
                    // The brightness stop: a neighbour on the other side of a reflection's edge does
                    // not average into the reflection, while two noisy samples of one surface do.
                    let centre_light = luminance(raw);
                    let other_light = luminance(value);
                    let scale = centre_light.max(other_light).max(RADIANCE_FLOOR);
                    let step = (other_light - centre_light).abs() / (scale * signal_sigma);
                    weight *= 1.0 / (1.0 + step * step);
                    if variance_gain > 0.0 {
                        let centre_var = variances.get(centre_at).copied().unwrap_or(0.0);
                        let other_var = variances.get(other_at).copied().unwrap_or(0.0);
                        let floor = (0.01 * scale.max(RADIANCE_FLOOR)).powi(2);
                        let denominator = variance_gain * variance_gain * (centre_var + other_var) + floor;
                        let difference = other_light - centre_light;
                        weight *= 1.0 / (1.0 + difference * difference / denominator);
                    }
                }
                // A weight that is zero or not a number is a tap that is not there.
                if !weight.is_finite() || weight <= 0.0 {
                    continue;
                }
                sum[0] += value[0] * weight;
                sum[1] += value[1] * weight;
                sum[2] += value[2] * weight;
                total += weight;
            }
        }
        if !total.is_finite() || total <= 0.0 {
            return raw;
        }
        [sum[0] / total, sum[1] / total, sum[2] / total]
    }

    /// The row offset of a row clamped to the image, so a tap outside it is the edge row.
    ///
    /// The clamp happens in the signed type the kernel works in: a tap two steps above the first row is
    /// `-1`, and `-1` cast to an unsigned index is the last row of the picture — the far edge of the
    /// image is not the neighbour of its near edge.
    fn clamped_row(&self, y: i64) -> usize {
        let y = y.clamp(0, i64::from(self.height).saturating_sub(1));
        usize::try_from(y).unwrap_or(0).saturating_mul(self.width as usize)
    }

    /// The column a column clamps to, for the reason [`Frame::clamped_row`] gives.
    fn clamped_column(&self, x: i64) -> usize {
        let x = x.clamp(0, i64::from(self.width).saturating_sub(1));
        usize::try_from(x).unwrap_or(0)
    }

    /// The distance of one pixel on the edge's own axis, clamped to the image.
    fn distance_near(&self, x: i64, y: i64) -> f32 {
        let x = x.clamp(0, i64::from(self.width).saturating_sub(1));
        let y = y.clamp(0, i64::from(self.height).saturating_sub(1));
        let at = usize::try_from(y * i64::from(self.width) + x).unwrap_or(0);
        self.guides.get(at).map_or(FAR_AWAY, |guide| guide.distance)
    }

    /// How much the distance changes per pixel at one pixel, in millimetres, along both axes.
    ///
    /// The smaller of the two one-sided differences on each axis, which is what makes a step a step: a
    /// pixel on the near side of a metre-wide step has a forward difference of a metre and a backward
    /// difference of nothing, and it takes the nothing, so the neighbour beyond the step cannot be
    /// "predicted". A slanted floor has the same difference both ways and is predicted exactly.
    fn distance_gradient(&self, x: u32, y: u32) -> (f32, f32) {
        let (x, y) = (i64::from(x), i64::from(y));
        let here = self.distance_near(x, y);
        let axis = |forward: f32, backward: f32| if forward.abs() <= backward.abs() { forward } else { backward };
        (
            axis(self.distance_near(x + 1, y) - here, here - self.distance_near(x - 1, y)),
            axis(self.distance_near(x, y + 1) - here, here - self.distance_near(x, y - 1)),
        )
    }
}

/// Filters the direct and the diffuse indirect light apart and returns their sum (Y21, Y41).
///
/// The direct frame takes the ordinary edge-avoiding filter; the indirect frame is demodulated by
/// the primary albedo, filtered with [`DEMODULATED_SIGNAL_SIGMA`] and multiplied back. Both frames
/// must hold one picture's pixels and guides. The combined result is what a render writes, and a
/// synthetic step-edge fixture calls this same function so the test measures the shipped split.
pub fn denoise_split(
    direct: &Frame,
    indirect: &Frame,
    levels: u32,
    variance_gain: f32,
) -> Result<Vec<[f32; 3]>, FinalError> {
    if (direct.width, direct.height) != (indirect.width, indirect.height)
        || direct.pixels.len() != indirect.pixels.len()
    {
        return Err(FinalError::MismatchedPictures {
            width: direct.width,
            height: direct.height,
            other_width: indirect.width,
            other_height: indirect.height,
        });
    }
    let direct_picture = direct.denoise_with(SIGMA_RADIANCE, levels, variance_gain);
    let (demodulated, albedo) = indirect.demodulate();
    let indirect_picture = demodulated.denoise_with(DEMODULATED_SIGNAL_SIGMA, levels, variance_gain);
    Ok(direct_picture
        .iter()
        .zip(&indirect_picture)
        .zip(&albedo)
        .map(|((direct, indirect), albedo)| {
            [
                direct[0] + indirect[0] * albedo[0],
                direct[1] + indirect[1] * albedo[1],
                direct[2] + indirect[2] * albedo[2],
            ]
        })
        .collect())
}

/// The variance of a mean of `count` samples from the sum and the sum of squares.
///
/// The unbiased estimator of the sample variance is `(Σx² − (Σx)²/n) / (n − 1)`, and the variance of
/// the mean is that divided by `n` again; both factors are written out here because the shader that
/// accumulates the two sums is this function's transcription.
pub fn variance_of_mean(sum: [f32; 3], squares: [f32; 3], count: f32) -> [f32; 3] {
    if !count.is_finite() || count <= 1.0 {
        // One sample has no spread to measure, and no sample has none either.
        return [0.0; 3];
    }
    let denominator = count * (count - 1.0);
    let mut variance = [0.0f32; 3];
    for channel in 0..3 {
        let (total, squares) = (sum[channel], squares[channel]);
        variance[channel] = ((squares - total * total / count) / denominator).max(0.0);
    }
    variance
}

/// The light of a colour, weighted the way the eye weights it.
pub fn luminance(colour: [f32; 3]) -> f32 {
    colour[0] * LUMINANCE[0] + colour[1] * LUMINANCE[1] + colour[2] * LUMINANCE[2]
}

/// The relative error of one pixel: the width of its noise over the light it carries.
///
/// Measured on the luminance, with [`LIGHT_FLOOR`] as the smallest light a ratio is taken against, so
/// a black pixel is judged by its absolute error and "0.2 of nothing" never divides.
pub fn relative_error(mean: [f32; 3], variance: [f32; 3]) -> f32 {
    let mean_light = luminance(finite(mean));
    let spread = luminance(variance);
    // A variance that is not a number is an error of unknown size, which is the worst error there is.
    if !spread.is_finite() {
        return f32::INFINITY;
    }
    // A pixel whose samples all came back black has no error bar: zero spread is not evidence that
    // the surface receives no light, only that no light happened to arrive yet. Treating it as
    // converged let a dim pixel retire on its first dark paths and kept the blend from lifting it
    // with its neighbours' light, which froze black holes and dark blotches into a denoised picture.
    if mean_light <= LIGHT_FLOOR && spread <= 0.0 {
        return f32::INFINITY;
    }
    let light = mean_light.max(LIGHT_FLOOR);
    spread.max(0.0).sqrt() / light
}

/// Whether a pixel has converged enough to stop tracing: enough samples and an error under the
/// wider retirement bound [`RETIRE_ERROR_BAR`]. `count` is the number of samples the pixel has
/// taken, which the device accumulates. This is the function the shader's retirement test
/// transcribes.
pub fn retires(count: f32, mean: [f32; 3], variance: [f32; 3]) -> bool {
    // A number that is not a number is never a reason to stop looking at a pixel.
    if !count.is_finite() || mean.iter().chain(variance.iter()).any(|value| !value.is_finite()) {
        return false;
    }
    count >= MIN_SAMPLES as f32 && relative_error(mean, variance) < RETIRE_ERROR_BAR
}

/// How much of the filtered pixel replaces the raw one: `α = 1 - (t / r)²` above the target (Y41).
///
/// At the target error the pixel keeps its samples whole (`α = 0`); a converged pixel under it keeps
/// them too, so the filter leaves no permanent blur. A pixel whose quality is below the target — its
/// error `r` above `t` — takes the filter, all of it when the error is far above. A pixel that has
/// taken fewer than [`MIN_SAMPLES`] has no error bar yet, and a few samples are too thin to average
/// across a sixteen-pixel kernel: there the raw grain is shown whole. A broken error bar and a
/// zero-spread black pixel take the filter whole, because a sample of nothing has no grain to keep.
pub fn blend_weight(count: u32, mean: [f32; 3], variance: [f32; 3]) -> f32 {
    if count < MIN_SAMPLES {
        return 0.0;
    }
    let error = relative_error(mean, variance);
    if !error.is_finite() {
        return 1.0;
    }
    if error <= TARGET_RELATIVE_ERROR {
        return 0.0;
    }
    let ratio = TARGET_RELATIVE_ERROR / error;
    (1.0 - ratio * ratio).clamp(0.0, 1.0)
}

/// How much a neighbouring pixel belongs to the centre one: the guides that separate them (Y4, Y41).
///
/// The stops are ours: the albedo's difference, the cosines between the shading and the geometric
/// normals raised to [`SIGMA_NORMAL`] and [`SIGMA_GEOMETRIC_NORMAL`], the distance's residual against
/// the plane the centre's gradient predicts, the material id, the roughness difference and the shadow
/// visibility difference. Each falloff is rational rather than exponential, because this filter runs
/// on the host and a picture is millions of taps: `1/(1+x)` is four operations where `exp(-x)` is
/// thirty.
fn edge_weight(
    centre: (&Guide, &[f32; 3], &[f32; 3]),
    other: (&Guide, &[f32; 3], &[f32; 3]),
    gradient: (f32, f32),
    offset: (i32, i32),
    tolerance: f32,
) -> f32 {
    let (centre, centre_normal, centre_geometric) = centre;
    let (other, other_normal, other_geometric) = other;
    if centre.material_id != other.material_id {
        return 0.0;
    }
    let mut difference = 0.0f32;
    for channel in 0..3 {
        difference = difference.max((centre.albedo[channel] - other.albedo[channel]).abs());
    }
    let step = difference / SIGMA_ALBEDO;
    let albedo = 1.0 / (1.0 + step * step);
    let normal = cosine_stop(centre_normal, other_normal, SIGMA_NORMAL);
    let geometric = cosine_stop(centre_geometric, other_geometric, SIGMA_GEOMETRIC_NORMAL);
    let predicted = centre.distance + gradient.0 * offset.0 as f32 + gradient.1 * offset.1 as f32;
    let distance = 1.0 / (1.0 + (other.distance - predicted).abs() / tolerance);
    let rough_step = (centre.roughness - other.roughness).abs() / SIGMA_ROUGHNESS;
    let roughness = 1.0 / (1.0 + rough_step * rough_step);
    let visible_step = (centre.visibility - other.visibility).abs() / SIGMA_VISIBILITY;
    let visibility = 1.0 / (1.0 + visible_step * visible_step);
    albedo * normal * geometric * distance * roughness * visibility
}

/// The stop of two unit normals: the cosine raised to `power`, zero when either is turned away.
fn cosine_stop(one: &[f32; 3], other: &[f32; 3], power: i32) -> f32 {
    let cosine = (one[0] * other[0] + one[1] * other[1] + one[2] * other[2]).clamp(0.0, 1.0);
    cosine.powi(power)
}

/// One colour with every channel a finite non-negative number: a NaN is no light to protect.
fn finite(colour: [f32; 3]) -> [f32; 3] {
    let channel = |value: f32| if value.is_finite() { value.max(0.0) } else { 0.0 };
    [channel(colour[0]), channel(colour[1]), channel(colour[2])]
}

/// The error of one linear picture against a reference, over all three channels.
///
/// RMSE is the root mean square of `picture - reference` and PSNR is
/// `20 log10(peak / rmse)` with `peak` the reference's own largest channel value. The two
/// pictures must hold the same number of pixels; an empty or mismatched pair is refused by name
/// rather than answering a meaningless number.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ErrorMetrics {
    /// Root mean square error in linear radiance.
    pub rmse: f64,
    /// Peak signal-to-noise ratio in decibels, against the reference's peak radiance.
    pub psnr: f64,
}

/// Measures one linear picture against a reference (Y36).
///
/// Refuses a mismatched or empty pair with [`FinalError::MetricLength`]. A zero error is infinite
/// PSNR when the reference has light; a black reference with zero error reports zero decibels.
pub fn error_metrics(picture: &[[f32; 3]], reference: &[[f32; 3]]) -> Result<ErrorMetrics, FinalError> {
    if picture.len() != reference.len() || picture.is_empty() {
        return Err(FinalError::MetricLength { picture: picture.len(), reference: reference.len() });
    }
    let mut squared = 0.0f64;
    let mut peak = 0.0f64;
    for (picture, reference) in picture.iter().zip(reference) {
        for channel in 0..3 {
            let (picture, reference) = (f64::from(picture[channel]), f64::from(reference[channel]));
            let difference = reference - picture;
            squared += difference * difference;
            peak = peak.max(reference.abs());
        }
    }
    let count = (picture.len() as f64) * 3.0;
    let rmse = (squared / count).sqrt();
    let psnr = if rmse <= 0.0 {
        if peak > 0.0 { f64::INFINITY } else { 0.0 }
    } else if peak > 0.0 {
        20.0 * (peak / rmse).log10()
    } else {
        0.0
    };
    Ok(ErrorMetrics { rmse, psnr })
}

#[cfg(test)]
mod tests {
    //! The filter's own measurements: what it does to noise, and what it must never do to an edge.
    #![allow(clippy::expect_used)]

    use super::*;

    /// A deterministic stream of noise in `-1..=1`, so a measurement is the same on every machine.
    fn noise(seed: &mut u64) -> f32 {
        // A 64-bit xorshift: no dependency, no floating point, no state a test has to share.
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        let word = (*seed >> 40) as u32;
        word as f32 / 16_777_215.5 - 1.0
    }

    /// A guide of one flat surface facing the camera at `distance` millimetres.
    fn flat(albedo: f32, distance: f32) -> Guide {
        Guide {
            albedo: [albedo; 3],
            normal: [0.0, 0.0, 1.0],
            geometric_normal: [0.0, 0.0, 1.0],
            distance,
            roughness: 0.5,
            material_id: 0,
            visibility: 1.0,
        }
    }

    /// A frame of `width` by `height` uniform pixels of `radiance` plus noise of `amplitude`.
    fn uniform(width: u32, height: u32, radiance: f32, amplitude: f32, count: u32) -> Frame {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let guides = vec![flat(0.6, 2000.0); (width * height) as usize];
        let pixels = guides
            .iter()
            .map(|_| Sample { mean: [radiance + amplitude * noise(&mut seed); 3], variance: [0.0; 3], count })
            .collect();
        Frame::new(width, height, pixels, guides).expect("a frame of one surface")
    }

    /// The standard deviation of the red channel over a rectangle of a picture.
    fn deviation(values: &[[f32; 3]], width: u32, x0: u32, x1: u32, y0: u32, y1: u32) -> f32 {
        let mut sum = 0.0f64;
        let mut squares = 0.0f64;
        let mut counted = 0.0f64;
        for y in y0..y1 {
            for x in x0..x1 {
                let Some(value) = values.get((y * width + x) as usize) else { continue };
                sum += f64::from(value[0]);
                squares += f64::from(value[0]) * f64::from(value[0]);
                counted += 1.0;
            }
        }
        if counted <= 1.0 {
            return 0.0;
        }
        let mean = sum / counted;
        ((squares / counted - mean * mean).max(0.0)).sqrt() as f32
    }

    /// The mean red channel over a rectangle of a picture.
    fn average(values: &[[f32; 3]], width: u32, x0: u32, x1: u32, y0: u32, y1: u32) -> f32 {
        let mut sum = 0.0f64;
        let mut counted = 0.0f64;
        for y in y0..y1 {
            for x in x0..x1 {
                let Some(value) = values.get((y * width + x) as usize) else { continue };
                sum += f64::from(value[0]);
                counted += 1.0;
            }
        }
        if counted == 0.0 { 0.0 } else { (sum / counted) as f32 }
    }

    #[test]
    fn the_sample_loop_s_variance_is_the_error_bar_of_its_mean() {
        // Six samples whose sum is eighteen and whose squares sum to sixty-four: mean three, a sample
        // variance of ten over five, and the variance of that mean a thirtieth of the sum of squares'
        // residual — worked out by hand, not by the code.
        let variance = variance_of_mean([18.0; 3], [64.0; 3], 6.0);
        for channel in variance {
            assert!((channel - 10.0 / 30.0).abs() < 1.0e-6, "the error bar of a mean of six: {channel}");
        }
        // A constant stream has no spread at all, which is the case a flat surface is.
        assert_eq!(variance_of_mean([6.0; 3], [6.0; 3], 6.0), [0.0; 3]);
        // One sample cannot say what its spread is, and a count of zero must not divide.
        assert_eq!(variance_of_mean([1.0; 3], [1.0; 3], 1.0), [0.0; 3]);
        assert_eq!(variance_of_mean([1.0; 3], [1.0; 3], 0.0), [0.0; 3]);
        // A hostile sum of squares below the sum's own square is no variance rather than a negative
        // one that would poison every weight downstream.
        assert_eq!(variance_of_mean([10.0; 3], [0.0; 3], 4.0), [0.0; 3]);
    }

    #[test]
    fn a_pixel_retires_at_the_wider_bound_and_never_before_its_thirty_second_sample() {
        let converged = [0.5f32; 3];
        // The target relative error on a light of one half: the width is the target times the light.
        let width = RETIRE_RELATIVE_ERROR * luminance(converged);
        let at_target = [width * width; 3];
        assert!((relative_error(converged, at_target) - RETIRE_RELATIVE_ERROR).abs() < 1.0e-6);
        assert!(!retires(31.0, converged, at_target), "a pixel cannot judge its own error below thirty-two samples");
        assert!(!retires(32.0, converged, at_target), "the target itself is not yet under the target");
        // The target is wider than the 1.5-sigma bound allows: a one-sigma gate would have stopped
        // here, and the revised one waits for a smaller error bar (Y39).
        let old_gate = [width * 0.9 * width * 0.9; 3];
        assert!(relative_error(converged, old_gate) < RETIRE_RELATIVE_ERROR);
        assert!(!retires(32.0, converged, old_gate), "ninety percent of the target is not a 1.5-sigma bound");
        // Just above the bar is not under the bar; half the target is.
        let edge = width / RETIRE_CONFIDENCE * 1.001;
        let at_bar = [edge * edge; 3];
        assert!(!retires(32.0, converged, at_bar), "an error above the wider bar is not yet under it");
        let better = [width * 0.5 * width * 0.5; 3];
        assert!(retires(32.0, converged, better), "half the target error retires at the thirty-second sample");
        assert!(retires(4096.0, converged, better));
        // A pixel that has only seen black samples has no error bar yet and never retires on it: a
        // dim surface can take thirty-two dark paths and still receive light on the next sample.
        assert!(!retires(64.0, [0.0; 3], [0.0; 3]), "a black pixel with no spread has not converged");
        assert!(!retires(64.0, [0.0; 3], [1.0e-3; 3]), "and one that reports noise is not");
        // A broken value is never a reason to stop tracing.
        assert!(!retires(64.0, [f32::NAN; 3], [0.0; 3]));
    }

    /// The first sample count at which a pixel stream would retire under a confidence factor.
    ///
    /// Each sample is one grey value on all three channels; the helper uses the same running sum and
    /// sum of squares the device accumulator keeps, so the test measures the rule the shader and the
    /// host share rather than a hand-built mean.
    fn first_retirement(samples: &[f32], confidence: f32) -> Option<usize> {
        let mut sum = [0.0f32; 3];
        let mut squares = [0.0f32; 3];
        for (index, value) in samples.iter().copied().enumerate() {
            let count = (index + 1) as f32;
            let light = [value; 3];
            for channel in 0..3 {
                sum[channel] += light[channel];
                squares[channel] += light[channel] * light[channel];
            }
            let mean = std::array::from_fn(|channel| sum[channel] / count);
            let variance =
                std::array::from_fn(|channel| variance_of_mean([sum[channel]; 3], [squares[channel]; 3], count)[0]);
            if count >= MIN_SAMPLES as f32 && relative_error(mean, variance) * confidence < RETIRE_RELATIVE_ERROR {
                return Some(index + 1);
            }
        }
        None
    }

    #[test]
    fn a_heavy_tail_pixel_retires_later_under_the_wider_bound_and_a_smooth_one_not_earlier() {
        // The synthetic heavy-tail pixel: thirty-two samples alternating around 0.5 give a misleading
        // one-sigma error bar of about 10.6 % (under the twelve-percent retirement target), then
        // three rare spikes arrive at samples 33, 70 and 120. The old one-sigma gate retires at 32
        // and never sees them; the revised 1.5-sigma bound keeps tracing until the spikes are diluted.
        let mut heavy = vec![0.5f32; 1000];
        for (index, slot) in heavy.iter_mut().take(32).enumerate() {
            *slot = if index % 2 == 0 { 0.8 } else { 0.2 };
        }
        for (at, value) in [(33usize, 4.0f32), (70, 3.0), (120, 3.0)] {
            if let Some(slot) = heavy.get_mut(at - 1) {
                *slot = value;
            }
        }
        let old = first_retirement(&heavy, 1.0).expect("the old rule retires the heavy tail");
        let revised = first_retirement(&heavy, RETIRE_CONFIDENCE).expect("the revised rule retires it later");
        assert_eq!(old, 32, "the old one-sigma gate stopped the heavy tail at the floor");
        assert!(revised > old, "the wider bound keeps the heavy tail tracing: {revised} against {old}");

        // A smooth converged pixel: no sample deviates from its mean, so its error bar is zero and
        // the wider bound must not retire it any earlier than the old rule (both at the floor).
        let smooth = vec![0.5f32; 64];
        let old_smooth = first_retirement(&smooth, 1.0).expect("the old rule retires the smooth pixel");
        let revised_smooth =
            first_retirement(&smooth, RETIRE_CONFIDENCE).expect("the revised rule retires the smooth pixel");
        println!(
            "retirement counts: heavy-tail old {old} revised {revised}; smooth old {old_smooth} revised {revised_smooth}"
        );
        assert!(revised_smooth >= old_smooth, "the wider bound never retires a smooth pixel earlier");
        assert_eq!(old_smooth, MIN_SAMPLES as usize, "a constant pixel still retires at the floor");
        assert_eq!(revised_smooth, MIN_SAMPLES as usize, "and stays there under the wider bound");
    }

    #[test]
    fn the_blend_keeps_the_samples_at_the_target_and_hands_a_noisier_pixel_to_the_filter() {
        let mean = [0.5f32; 3];
        let width = TARGET_RELATIVE_ERROR * luminance(mean);
        // The target error itself keeps the samples whole (Y41); a converged pixel keeps them too.
        assert_eq!(blend_weight(64, mean, [width * width; 3]), 0.0, "at the target the samples win");
        assert_eq!(blend_weight(64, mean, [width * 0.5 * width * 0.5; 3]), 0.0, "and under it the samples stay");
        assert_eq!(blend_weight(64, mean, [0.0; 3]), 0.0);
        // Quality below the target — error above it — takes the filter, more as the error grows.
        let twice = blend_weight(64, mean, [width * 2.0 * width * 2.0; 3]);
        let ten_times = blend_weight(64, mean, [width * 10.0 * width * 10.0; 3]);
        assert!((twice - 0.75).abs() < 1.0e-6, "twice the target takes three quarters: {twice}");
        assert!(ten_times > 0.98, "ten times the target takes the filter whole: {ten_times}");
        // A pixel with no error bar yet keeps its grain, and a broken error bar takes the filter whole.
        assert_eq!(blend_weight(1, mean, [0.0; 3]), 0.0, "a one-sample picture keeps its grain, not a blotch");
        assert_eq!(blend_weight(MIN_SAMPLES - 1, mean, [0.0; 3]), 0.0);
        assert_eq!(blend_weight(64, mean, [f32::INFINITY; 3]), 1.0);
        assert_eq!(blend_weight(64, [0.0; 3], [0.0; 3]), 1.0, "a black pixel takes the filter's neighbours");
    }

    #[test]
    fn the_median_guard_keeps_a_dim_noisy_surface_bright_and_still_takes_a_firefly() {
        // A dim wall at 128 samples has a median near zero and a wide spread; the guard must not
        // mistake that spread for fireflies and crush its light (the old four-times ratio darkened a
        // 128-sample dim kitchen to two thirds of its raw brightness).
        let (width, height) = (64u32, 64u32);
        let mut seed = 0x0a11_ce55u64;
        let mut pixels = Vec::new();
        let mut guides = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let noise_value = noise(&mut seed).abs();
                let value = if x == 32 && y == 32 { 5.0 } else { 0.08 + 0.06 * noise_value };
                guides.push(flat(0.5, 2000.0));
                pixels.push(Sample { mean: [value; 3], variance: [0.01; 3], count: 128 });
            }
        }
        let frame = Frame::new(width, height, pixels, guides).expect("a bound frame");
        let raw: Vec<[f32; 3]> = frame.pixels().iter().map(|pixel| pixel.mean).collect();
        let filtered = frame.filtered();
        let raw_mean = average(&raw, width, 0, width, 0, height);
        let filtered_mean = average(&filtered, width, 0, width, 0, height);
        let raw_firefly = raw[32 * width as usize + 32][0];
        let filtered_firefly = filtered[32 * width as usize + 32][0];
        assert!(raw_firefly > 4.0, "the fixture has one true firefly: {raw_firefly}");
        assert!(filtered_firefly < 0.5, "the firefly is suppressed before the filter spreads it: {filtered_firefly}");
        assert!(
            (filtered_mean - raw_mean).abs() < raw_mean * 0.08,
            "the dim surface keeps its brightness: {raw_mean} became {filtered_mean}"
        );
    }

    #[test]
    fn an_uncertain_indirect_firefly_is_not_spread_into_a_star_while_a_highlight_stays() {
        // Y45: the demodulated indirect filter's wide brightness stop (DEMODULATED_SIGNAL_SIGMA)
        // lets one rare indirect sample spread into a multi-pixel white star. The local median
        // guard scales a high-error spike above four times its neighbours back before the filter;
        // a converged bright hint of the same brightness (small error bar) is kept.
        let (width, height) = (64u32, 64u32);
        let mut seed = 0x0045_4500_u64;
        let mut pixels = Vec::new();
        let mut guides = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let wall = 0.12 + 0.01 * noise(&mut seed);
                let (mean, variance) = if x == 32 && y == 32 {
                    (3.0, [4.0; 3]) // one rare sample: relative error ~0.67
                } else if x == 16 && y == 16 {
                    (3.0, [0.01; 3]) // a converged highlight: relative error ~0.03
                } else {
                    (wall, [0.01 * 0.01; 3])
                };
                guides.push(flat(0.5, 2000.0));
                pixels.push(Sample { mean: [mean; 3], variance, count: 128 });
            }
        }
        let frame = Frame::new(width, height, pixels, guides).expect("a bound frame");
        let filtered = frame.filtered_with(DEMODULATED_SIGNAL_SIGMA, LEVELS, SIGMA_VARIANCE);
        let at = |x: u32, y: u32| -> f32 { filtered[(y * width + x) as usize][0] };
        let star = at(32, 32);
        let halo = [at(30, 32), at(34, 32), at(32, 30), at(32, 34)].into_iter().fold(star, f32::max);
        assert!(star < 0.20, "the indirect firefly is suppressed before the filter spreads it: {star}");
        assert!(halo < 0.20, "and it leaves no bright halo around it: {halo}");
        assert!(at(16, 16) > 1.5, "a converged highlight at the same brightness is kept: {}", at(16, 16));
    }

    #[test]
    fn a_dim_noisy_flat_surface_keeps_its_mean_through_the_filter() {
        let (width, height) = (64u32, 64u32);
        let mut seed = 0x1234_9876_abcd_ef01u64;
        let mut pixels = Vec::new();
        let mut guides = Vec::new();
        for _y in 0..height {
            for _x in 0..width {
                // A shot-noise-like distribution: a dim surface whose mean is 0.06 and whose spread
                // reaches zero and four times the mean, the shape a 128-sample dim wall has.
                let noise_value = noise(&mut seed);
                let value = (0.06 * (1.0 + 1.2 * noise_value)).max(0.0);
                guides.push(flat(0.6, 2000.0));
                pixels.push(Sample { mean: [value; 3], variance: [0.06 * 0.06 / 128.0 * 2.0; 3], count: 128 });
            }
        }
        let frame = Frame::new(width, height, pixels, guides).expect("a bound frame");
        let raw: Vec<[f32; 3]> = frame.pixels().iter().map(|pixel| pixel.mean).collect();
        let denoised = frame.denoise();
        let raw_mean = average(&raw, width, 0, width, 0, height);
        let denoised_mean = average(&denoised, width, 0, width, 0, height);
        assert!(
            (denoised_mean - raw_mean).abs() < raw_mean * 0.1,
            "the dim surface keeps its brightness: {raw_mean} became {denoised_mean}"
        );
    }

    #[test]
    fn a_boards_grain_survives_the_filter() {
        // A decor is an albedo pattern of a few pixels' scale whose neighbouring steps are a few
        // percent — under a paint line and over the noise — and the filter has to keep it while it
        // takes the noise away. The fixture is one wave of eight columns peak to peak, `0.03` of
        // albedo either way, under one lamp; the measurement is the wave's own amplitude in the
        // picture, which a filter that averages across the grain would flatten.
        let (width, height) = (64u32, 64u32);
        let wave = |x: u32| 0.35 + 0.03 * ((x as f32 / 8.0) * std::f32::consts::TAU).cos();
        let mut seed = 0x51ed_2701u64;
        let mut pixels = Vec::new();
        let mut guides = Vec::new();
        for _y in 0..height {
            for x in 0..width {
                let albedo = wave(x);
                guides.push(flat(albedo, 2000.0));
                // A variance that makes the blend trust the filter, which is the state of a render at
                // the sample counts that need one at all.
                pixels.push(Sample {
                    mean: [albedo * 0.8 + 0.01 * noise(&mut seed); 3],
                    variance: [4.0e-4; 3],
                    count: 128,
                });
            }
        }
        let frame = Frame::new(width, height, pixels, guides).expect("a bound frame");
        let denoised = frame.denoise();
        // The amplitude at the wave's own frequency: the mean of the crest against the mean of the
        // trough, over every column that belongs to each.
        let (mut crest, mut trough) = (0.0f64, 0.0f64);
        let (mut crests, mut troughs) = (0.0f64, 0.0f64);
        for y in 4..height - 4 {
            for x in 4..width - 4 {
                let Some(value) = denoised.get((y * width + x) as usize) else { continue };
                let phase = (x as f32 / 8.0) * std::f32::consts::TAU;
                if phase.cos() > 0.7 {
                    crest += f64::from(value[0]);
                    crests += 1.0;
                } else if phase.cos() < -0.7 {
                    trough += f64::from(value[0]);
                    troughs += 1.0;
                }
            }
        }
        let amplitude = (crest / crests.max(1.0) - trough / troughs.max(1.0)) as f32;
        // The wave's own amplitude between those two bands is `2 × 0.03 × 0.8 × cos(45°)`.
        let expected = 2.0 * 0.03 * 0.8 * std::f32::consts::FRAC_1_SQRT_2;
        assert!(
            amplitude > expected * 0.6,
            "the grain keeps {amplitude} of its {expected} amplitude: the filter smeared the board"
        );
        assert!(amplitude < expected * 1.5, "and it is not amplified either: {amplitude}");
    }

    #[test]
    fn the_filter_softens_noise_and_leaves_a_flat_surface_where_it_was() {
        // A flat surface at one radiance, seen with noise of a hundredth: five levels must take most of
        // the noise away without moving the surface.
        let frame = uniform(64, 64, 0.5, 0.01, 128);
        let raw: Vec<[f32; 3]> = frame.pixels().iter().map(|pixel| pixel.mean).collect();
        let filtered = frame.filtered();
        let before = deviation(&raw, 64, 8, 56, 8, 56);
        let after = deviation(&filtered, 64, 8, 56, 8, 56);
        assert!(after < before * 0.5, "the filter must take at least half the spread: {before} became {after}");
        // The surface is not moved: the filtered mean is the mean that came in, not a shifted one — and
        // the blend keeps it so, because a pixel with no variance reported takes the filter whole.
        let denoised = frame.denoise();
        let raw_mean = average(&raw, 64, 8, 56, 8, 56);
        let denoised_mean = average(&denoised, 64, 8, 56, 8, 56);
        assert!(
            (denoised_mean - raw_mean).abs() < 1.0e-3,
            "the surface stays where it was: {raw_mean} became {denoised_mean}"
        );
    }

    #[test]
    fn a_two_millimetre_band_on_a_thousand_millimetre_panel_keeps_its_edge() {
        // The entry's own fixture: 1000 mm across 512 columns, so one pixel is 1.95 mm and the band is
        // two columns of dark paint on a pale board with noise of a hundredth.
        let (width, height) = (512u32, 32u32);
        let centre = (width / 2) as usize;
        let mut seed = 0x1234_5678_9abc_def0u64;
        let mut pixels = Vec::new();
        let mut guides = Vec::new();
        for _y in 0..height {
            for x in 0..width {
                let in_band = x as usize == centre || x as usize == centre + 1;
                let albedo = if in_band { 0.05 } else { 0.8 };
                guides.push(flat(albedo, 1000.0));
                let light = albedo * 0.75;
                pixels.push(Sample { mean: [light + 0.01 * noise(&mut seed); 3], variance: [0.0; 3], count: 128 });
            }
        }
        let frame = Frame::new(width, height, pixels, guides).expect("a bound frame");
        let raw: Vec<[f32; 3]> = frame.pixels().iter().map(|pixel| pixel.mean).collect();
        let filtered = frame.filtered();
        let at = |values: &[[f32; 3]], x: usize| values[16 * width as usize + x][0];
        let raw_step = at(&raw, centre + 4) - at(&raw, centre);
        let filtered_step = at(&filtered, centre + 4) - at(&filtered, centre);
        assert!(raw_step > 0.5, "the fixture has a band: {raw_step}");
        assert!(
            filtered_step > raw_step * 0.9,
            "a two millimetre band keeps its edge: {raw_step} became {filtered_step}"
        );
        // And the board beside the band is smoothed, which is what the five levels are for.
        let before = deviation(&raw, width, centre as u32 + 8, width - 8, 4, 28);
        let after = deviation(&filtered, width, centre as u32 + 8, width - 8, 4, 28);
        assert!(after < before * 0.7, "the board beside the band is smoothed: {before} became {after}");
    }

    #[test]
    fn a_step_in_depth_and_a_fold_in_the_surface_both_stop_the_filter() {
        // Two surfaces of one paint, one a metre behind the other: the depth stop alone separates them,
        // which is the case an albedo stop cannot see.
        let (width, height) = (64u32, 16u32);
        let mut pixels = Vec::new();
        let mut guides = Vec::new();
        for _y in 0..height {
            for x in 0..width {
                let near = x < 32;
                guides.push(flat(0.5, if near { 1000.0 } else { 2000.0 }));
                pixels.push(Sample { mean: [if near { 0.5 } else { 0.1 }; 3], variance: [0.0; 3], count: 256 });
            }
        }
        let frame = Frame::new(width, height, pixels, guides).expect("a bound frame");
        let filtered = frame.filtered();
        let step = filtered[8 * 64 + 31][0] - filtered[8 * 64 + 33][0];
        assert!(step > 0.35, "a metre of depth over one pixel is not blurred: {step}");

        // A fold of ninety degrees is one surface of one paint: the normal stops it.
        let mut pixels = Vec::new();
        let mut guides = Vec::new();
        for _y in 0..height {
            for x in 0..width {
                let left = x < 32;
                guides.push(Guide {
                    albedo: [0.5; 3],
                    normal: if left { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] },
                    geometric_normal: if left { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] },
                    distance: 1000.0,
                    roughness: 0.5,
                    material_id: 0,
                    visibility: 1.0,
                });
                pixels.push(Sample { mean: [if left { 0.5 } else { 0.1 }; 3], variance: [0.0; 3], count: 256 });
            }
        }
        let frame = Frame::new(width, height, pixels, guides).expect("a bound frame");
        let filtered = frame.filtered();
        let fold = filtered[8 * 64 + 31][0] - filtered[8 * 64 + 33][0];
        assert!(fold > 0.35, "a right-angle fold is not blurred: {fold}");
    }

    #[test]
    fn a_glancing_floor_is_one_surface_although_its_depth_changes_fastest() {
        // A floor seen at a shallow angle: the distance climbs ten millimetres per pixel, so the depth
        // sixteen pixels away is a hundred and sixty millimetres off the centre's. The filter predicts
        // that from the gradient instead of tolerating it, so the floor is filtered as one surface.
        let (width, height) = (64u32, 16u32);
        let mut pixels = Vec::new();
        let mut guides = Vec::new();
        let mut seed = 0x5eed_5eedu64;
        for _y in 0..height {
            for x in 0..width {
                guides.push(flat(0.5, 1000.0 + 10.0 * x as f32));
                pixels.push(Sample { mean: [0.5 + 0.01 * noise(&mut seed); 3], variance: [0.0; 3], count: 128 });
            }
        }
        let frame = Frame::new(width, height, pixels, guides).expect("a bound frame");
        let raw: Vec<[f32; 3]> = frame.pixels().iter().map(|pixel| pixel.mean).collect();
        let filtered = frame.filtered();
        let before = deviation(&raw, width, 8, 56, 4, 12);
        let after = deviation(&filtered, width, 8, 56, 4, 12);
        assert!(after < before * 0.7, "a slanted floor is still smoothed: {before} became {after}");
    }

    #[test]
    fn the_background_is_its_own_surface_and_a_missing_pixel_is_a_refusal() {
        // A board in front of the studio: the guide's distance is the far plane behind it, so two
        // surfaces of the same paint do not mix.
        let (width, height) = (32u32, 8u32);
        let mut guides = Vec::new();
        for _y in 0..height {
            for x in 0..width {
                guides.push(flat(0.5, if x < 16 { 2000.0 } else { FAR_AWAY }));
            }
        }
        let pixels = vec![Sample { mean: [0.5; 3], variance: [0.0; 3], count: 64 }; guides.len()];
        let frame = Frame::new(width, height, pixels, guides).expect("a bound frame");
        let filtered = frame.filtered();
        assert!((filtered[4 * 32 + 15][0] - 0.5).abs() < 1.0e-3);

        let short = Frame::new(4, 4, vec![Sample::default(); 15], vec![Guide::default(); 16]);
        assert!(matches!(short, Err(FinalError::Accumulation { .. })), "{short:?}");
        let no_guides = Frame::new(4, 4, vec![Sample::default(); 16], vec![Guide::default(); 15]);
        assert!(matches!(no_guides, Err(FinalError::Accumulation { .. })), "{no_guides:?}");
        assert!(Frame::new(0, 4, Vec::new(), Vec::new()).is_err(), "an empty frame has no picture in it");
    }

    #[test]
    fn the_filter_is_the_identity_on_a_frame_of_one_surface_and_one_value() {
        // Five levels of a kernel that sums to one, over a neighbourhood that agrees: the picture comes
        // back unchanged, or the blend's "no permanent blur" claim would be about rounding instead.
        let frame = uniform(16, 16, 0.25, 0.0, 4096);
        let filtered = frame.filtered();
        for (pixel, value) in frame.pixels().iter().zip(&filtered) {
            assert!((pixel.mean[0] - value[0]).abs() < 1.0e-6, "{} is not {}", pixel.mean[0], value[0]);
        }
    }

    #[test]
    fn the_denoised_picture_is_the_raw_one_where_every_pixel_has_converged() {
        // The 4096-sample claim, in its pure form: a converged pixel's blend weight is zero, so the
        // picture is what the tracer produced and the filter is a no-op on it.
        let frame = uniform(32, 32, 0.5, 0.002, 4096);
        let denoised = frame.denoise();
        let raw: Vec<f32> = frame.pixels().iter().map(|pixel| pixel.mean[0]).collect();
        let moved = raw.iter().zip(&denoised).map(|(raw, denoised)| (raw - denoised[0]).abs()).fold(0.0f32, f32::max);
        assert_eq!(moved, 0.0, "a frame with no variance carried is not touched at all");
    }

    #[test]
    fn a_small_bright_reflection_keeps_its_edge_in_the_filter() {
        // A glass ball reflects a softbox as a small bright square on a surface whose albedo, normal
        // and distance vary as slowly as the glass around it. Without the signal stop the filter
        // averaged it into the glass like noise; this fixture is that square over a noisy flat field
        // and the measurement is how much of its brightness and edge the filtered picture keeps.
        let (width, height) = (32u32, 32u32);
        let mut seed = 0x9e37_79b9u64;
        let mut pixels = Vec::new();
        let mut guides = Vec::new();
        for y in 0..height {
            for x in 0..width {
                guides.push(flat(0.5, 2000.0));
                let centre = (14..18).contains(&x) && (14..18).contains(&y);
                let base = if centre { 1.0 } else { 0.2 };
                pixels.push(Sample { mean: [base + 0.01 * noise(&mut seed); 3], variance: [4.0e-4; 3], count: 128 });
            }
        }
        let frame = Frame::new(width, height, pixels, guides).expect("a bound frame");
        let denoised = frame.denoise();
        let at = |x: u32, y: u32| -> f32 { denoised.get((y * width + x) as usize).map_or(0.0, |pixel| pixel[0]) };
        let bright = (15..17).flat_map(|y| (15..17).map(move |x| (x, y))).map(|(x, y)| at(x, y)).sum::<f32>() / 4.0;
        let near = [at(12, 16), at(20, 16), at(16, 12), at(16, 20)];
        let dark = near.iter().sum::<f32>() / near.len() as f32;
        assert!(bright > 0.70, "the reflection keeps its brightness: {bright}");
        assert!(dark < 0.32, "and the glass beside it stays dark: {dark}");
        assert!(bright - dark > 0.5, "the reflection's edge survives the filter: {bright} against {dark}");
    }

    #[test]
    fn the_demodulated_filter_keeps_a_decor_contrast_the_single_filter_blurs() {
        // Y21: a board whose albedo alternates by a small step (below the guide's grain stop) under
        // a smooth irradiance. The single-buffer filter averages the radiance across the grain and
        // flattens the pattern; the demodulated filter divides the albedo out, smooths the
        // irradiance and multiplies the board back, so the pattern keeps its contrast.
        let (width, height) = (32u32, 16u32);
        let mut seed = 0x1234_5678u64;
        let irradiance = 0.6f32;
        let mut pixels = Vec::new();
        let mut guides = Vec::new();
        let mut truth = Vec::new();
        for _y in 0..height {
            for x in 0..width {
                let band = (x / 4) % 2;
                let albedo = if band == 0 { 0.50 } else { 0.52 };
                let true_radiance = albedo * irradiance;
                // Noise on the sample mean, a tenth of the radiance: enough to make the filter act.
                let jitter = 0.12 * noise(&mut seed);
                let mean = true_radiance * (1.0 + jitter);
                pixels.push(Sample {
                    mean: [mean, mean, mean],
                    variance: [(0.12 * true_radiance).powi(2); 3],
                    count: 32,
                });
                let mut guide = flat(albedo, 2000.0);
                guide.albedo = [albedo, albedo, albedo];
                guides.push(guide);
                truth.push([true_radiance; 3]);
            }
        }
        let frame = Frame::new(width, height, pixels, guides).expect("a bound frame");
        let single = frame.denoise();
        let demodulated = frame.denoise_demodulated();
        let contrast = |picture: &[[f32; 3]]| -> f32 {
            let (mut bright, mut dark, mut bright_n, mut dark_n) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for y in 2..height - 2 {
                for x in 2..width - 2 {
                    let pixel = picture[(y * width + x) as usize][0];
                    if (x / 4) % 2 == 1 {
                        bright += pixel;
                        bright_n += 1.0;
                    } else {
                        dark += pixel;
                        dark_n += 1.0;
                    }
                }
            }
            bright / bright_n.max(1.0) - dark / dark_n.max(1.0)
        };
        let expected = contrast(&truth);
        let single_contrast = contrast(&single);
        let demodulated_contrast = contrast(&demodulated);
        let rms = |picture: &[[f32; 3]]| -> f32 {
            let sum: f32 =
                picture.iter().zip(&truth).map(|(pixel, true_pixel)| (pixel[0] - true_pixel[0]).powi(2)).sum();
            (sum / picture.len() as f32).sqrt()
        };
        println!(
            "decor contrast {expected:.4}: single {single_contrast:.4} (rms {:.4}), demodulated {demodulated_contrast:.4} (rms {:.4})",
            rms(&single),
            rms(&demodulated)
        );
        assert!(
            demodulated_contrast > single_contrast * 1.10,
            "the demodulated filter keeps more of the decor: {demodulated_contrast} against {single_contrast}"
        );
        assert!(
            demodulated_contrast > expected * 0.85,
            "and stays near the board's own contrast: {demodulated_contrast} of {expected}"
        );
        assert!(rms(&demodulated) < rms(&single), "and it is closer to the true radiance");
    }
    #[test]
    fn a_shadow_step_on_a_uniform_wall_survives_the_split_filter_while_indirect_noise_averages() {
        // Y41's synthetic step edge: one uniform wall with a sharp shadow (the guide's visibility
        // steps from 0 to 1 at the middle column) and noisy indirect light of the same mean on both
        // sides. The direct and indirect frames are filtered apart — direct keeps its edge within the
        // stated tolerance and indirect loses more than half its spread — and their sum keeps the
        // edge even though the indirect noise was much the larger part.
        let (width, height) = (64u32, 16u32);
        let middle = (width / 2) as usize;
        let mut seed = 0x4242_1337_u64;
        let mut direct_pixels = Vec::new();
        let mut indirect_pixels = Vec::new();
        let mut guides = Vec::new();
        for _y in 0..height {
            for x in 0..width {
                let lit = x as usize >= middle;
                guides.push(Guide {
                    albedo: [0.7; 3],
                    normal: [0.0, 0.0, 1.0],
                    geometric_normal: [0.0, 0.0, 1.0],
                    distance: 2000.0,
                    roughness: 0.4,
                    material_id: 7,
                    visibility: if lit { 1.0 } else { 0.0 },
                });
                let direct_value = if lit { 0.72 } else { 0.08 } + 0.004 * noise(&mut seed);
                direct_pixels.push(Sample { mean: [direct_value; 3], variance: [0.004 * 0.004; 3], count: 64 });
                let indirect_value = 0.30 + 0.04 * noise(&mut seed);
                indirect_pixels.push(Sample { mean: [indirect_value; 3], variance: [0.04 * 0.04; 3], count: 64 });
            }
        }
        let direct = Frame::new(width, height, direct_pixels, guides.clone()).expect("direct frame");
        let indirect = Frame::new(width, height, indirect_pixels, guides).expect("indirect frame");
        let zero_direct =
            Frame::new(width, height, vec![Sample::default(); guides_len(width, height)], direct.guides().to_vec())
                .expect("zero direct");
        let zero_indirect =
            Frame::new(width, height, vec![Sample::default(); guides_len(width, height)], direct.guides().to_vec())
                .expect("zero indirect");
        let levels = LEVELS;
        let direct_only = denoise_split(&direct, &zero_indirect, levels, SIGMA_VARIANCE).expect("direct split");
        let indirect_only = denoise_split(&zero_direct, &indirect, levels, SIGMA_VARIANCE).expect("indirect split");
        let combined = denoise_split(&direct, &indirect, levels, SIGMA_VARIANCE).expect("combined split");
        let row = 8usize;
        let at = |picture: &[[f32; 3]], x: usize| picture[row * width as usize + x][0];
        let raw_edge = at(direct.pixels().iter().map(|p| p.mean).collect::<Vec<_>>().as_slice(), middle + 4)
            - at(direct.pixels().iter().map(|p| p.mean).collect::<Vec<_>>().as_slice(), middle - 4);
        let direct_edge = at(&direct_only, middle + 4) - at(&direct_only, middle - 4);
        let combined_edge = at(&combined, middle + 4) - at(&combined, middle - 4);
        let raw_spread = deviation(&indirect.pixels().iter().map(|p| p.mean).collect::<Vec<_>>(), width, 8, 24, 4, 12);
        let filtered_spread = deviation(&indirect_only, width, 8, 24, 4, 12);
        println!(
            "shadow step: raw edge {raw_edge:.4}, direct-only edge {direct_edge:.4}, combined edge {combined_edge:.4}; indirect spread {raw_spread:.4} -> {filtered_spread:.4}"
        );
        assert!(raw_edge > 0.6, "the fixture has a shadow step: {raw_edge}");
        assert!(
            direct_edge > raw_edge * 0.98,
            "the direct shadow edge keeps 98 % of its contrast: {raw_edge} became {direct_edge}"
        );
        assert!(
            combined_edge > raw_edge * 0.95,
            "the combined picture keeps 95 % of the shadow edge: {raw_edge} became {combined_edge}"
        );
        assert!(
            filtered_spread < raw_spread * 0.5,
            "the indirect part loses more than half its spread: {raw_spread} became {filtered_spread}"
        );
    }

    /// The number of pixels a `width` by `height` synthetic frame holds.
    fn guides_len(width: u32, height: u32) -> usize {
        (width * height) as usize
    }

    #[test]
    fn the_extended_guide_stops_on_material_roughness_and_visibility() {
        let base = Guide {
            albedo: [0.5; 3],
            normal: [0.0, 0.0, 1.0],
            geometric_normal: [0.0, 0.0, 1.0],
            distance: 1000.0,
            roughness: 0.4,
            material_id: 3,
            visibility: 1.0,
        };
        let normal = [0.0, 0.0, 1.0];
        let geometric = [0.0, 0.0, 1.0];
        let weight = |other: Guide| {
            edge_weight(
                (&base, &normal, &geometric),
                (&other, &other.unit_normal(), &other.unit_geometric_normal()),
                (0.0, 0.0),
                (1, 0),
                20.0,
            )
        };
        assert!((weight(base) - 1.0).abs() < 1.0e-6, "an identical guide keeps the whole weight");
        assert_eq!(weight(Guide { material_id: 4, ..base }), 0.0, "another material is another surface");
        assert!(weight(Guide { roughness: 0.6, ..base }) < 0.25, "a roughness step of 0.2 stops most of the weight");
        assert!(weight(Guide { visibility: 0.0, ..base }) < 0.01, "a hard shadow visibility step stops the filter");
        assert_eq!(
            weight(Guide { geometric_normal: [0.0, 1.0, 0.0], ..base }),
            0.0,
            "a geometric fold is a surface edge even under one shading normal"
        );
    }

    #[test]
    fn zero_filter_levels_returns_the_samples_unchanged_even_with_a_spike() {
        // A bright spike is what the firefly guard would change; level zero skips both the guard
        // and the kernel, so the output is the finite mean of every pixel verbatim (Y40).
        let mut pixels = vec![Sample { mean: [0.25, 0.25, 0.25], variance: [0.01; 3], count: 4 }; 9];
        pixels[4] = Sample { mean: [40.0, 1.0, 0.5], variance: [1.0; 3], count: 4 };
        let guides = vec![Guide::default(); pixels.len()];
        let frame = Frame::new(3, 3, pixels.clone(), guides).expect("a frame");
        let raw: Vec<[f32; 3]> = pixels.iter().map(|pixel| pixel.mean).collect();
        assert_eq!(frame.denoise_with(0.4, 0, 2.0), raw, "zero levels is the samples unchanged");
        assert_eq!(frame.filtered_with(0.4, 0, 2.0), raw, "and no firefly median runs");
        assert_ne!(frame.filtered_with(0.4, 1, 2.0), raw, "one level is not the raw samples");
    }
}
