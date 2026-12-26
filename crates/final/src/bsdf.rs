//! The four lobes a final render shades with: Lambertian, GGX metal, a glass dielectric and a coat.
//!
//! A furniture picture is made of these surfaces and no more: painted or veneered board, which is
//! diffuse; a metal handle or a satin rail, which is a rough conductor; a pane, which is glass; and
//! the clear layer a lacquer, a melamine face or a gloss acrylic front puts over a base (ADR 0243).
//! This module is the whole of what the tracer knows about a surface, and it is written in `f64`
//! beside the shader that transcribes it, so the estimator's weights can be tested on a machine with
//! no GPU (`plan/notes/Y1.md`): a wrong Fresnel, a wrong masking term or a wrong multiple-scattering
//! weight fails a test here instead of showing up as a slightly dark handle in a picture nobody
//! measures.
//!
//! The reflection lobe is GGX (Walter et al. 2007) with Heitz's (2018) sampling of the visible
//! normals, because a board's varnish and a handle's brushed finish are both rough conductors and
//! sampling the visible normals is what makes a roughness of 0.05 not disappear into fireflies. A
//! rough conductor loses energy to its own multiple scattering — about a third of it at roughness 1 —
//! so the lobe is completed by the multiple-scattering term of Kulla and Conty (2017), coloured by
//! Turquin's (2019) average Fresnel; the loss without it is measured by the tests below, so the term
//! is checked and not merely present.
//!
//! The glass lobe is a dielectric interface with the exact Fresnel equations: a reflection that
//! follows the same rough-conductor lobe, and a transmitted beam drawn about the same microfacet
//! normal (Walter et al. 2007, §4), which is what makes a frosted front scatter what stands behind
//! it. A roughness of zero draws no normal at all and keeps the smooth refracted beam float glass has,
//! so a clear pane is the picture it always was. Total internal reflection falls out of the Fresnel
//! term rather than being special-cased, and the tint is Beer and Lambert's law applied by the
//! integrator along the distance the ray travels inside, because that is a property of the glass and
//! not of one bounce.
//!
//! All of it is expressed in the shading frame: the surface normal is `+Z`, `wo` points from the
//! surface towards the viewer and has a positive `z`, and a transmitted direction has a negative one.
//! [`Frame`] is the only place a world direction becomes a local one and back.
//!
//! Refuses: a degenerate view direction, a non-finite or negative number in a material, and a sample
//! whose draw lands on a zero-probability event are `None` — never a direction of NaN, never a weight
//! that is infinite, because both would poison every bounce after it (§4.4).
//!
//! Changes when: the set of lobes, the roughness mapping or the energy compensation changes.

use std::sync::OnceLock;

use geom::{DVec2, DVec3};

/// The circle constant, which the reflectance integrals need.
const PI: f64 = std::f64::consts::PI;

/// The smallest roughness the lobes are evaluated at.
///
/// A roughness of zero is a perfect mirror, whose normal distribution is a Dirac delta no sample can
/// draw; clamping it to this value keeps the maths finite and the difference from a mirror is below
/// what a device's `f32` can show. Sampling a real mirror is the dielectric's smooth path, which does
/// not go through the microfacet model at all.
pub const MIN_ROUGHNESS: f64 = 1.0e-3;

/// How many steps the energy table resolves per axis.
///
/// Sixteen roughnesses by sixteen angles is one kilobyte on the device and a bilinear lookup per
/// bounce; the measured error of the completion below stays inside one percent at that resolution,
/// which the tests check rather than assume.
pub const ENERGY_STEPS: usize = 16;

/// How many samples one table cell is measured with.
///
/// The table is filled once, from the lobes themselves: 4096 stratified samples put every cell inside
/// a tenth of a percent, which is what the completion's one-percent budget needs, and the whole table
/// costs about forty milliseconds on the way to a render that takes minutes.
const ENERGY_SAMPLES: u32 = 4096;

/// How many anisotropy values the measured energy table resolves (0, 1/3, 2/3, 1).
pub const ENERGY_ANISOTROPY_STEPS: usize = 4;

/// The number of floats one energy layer occupies: sixteen rows of sixteen cells, then the sixteen
/// cosine averages.
pub const ENERGY_LAYER_FLOATS: usize = ENERGY_STEPS * ENERGY_STEPS + ENERGY_STEPS;

/// The anisotropy GGX stretches at full strength: `sqrt(1 - 0.9)`.
const MAX_ANISOTROPY_ASPECT: f64 = 0.9;

/// The coat over a base: a dielectric layer with its own coverage, width and index (ADR 0243).
///
/// It is not a second kind of surface and not a stack: the layer reflects `weight · F` of the beam
/// before the base sees it, with the Fresnel of its own interface, so a lacquered veneer is one
/// surface made of two. The frame's [`scene::Coat`] carries the same three numbers, and the mapping
/// from a workshop's gloss in percent happens once, there, where a record becomes a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coat {
    /// How much of the surface the layer covers, `0..=1`; a zero is no coat at all.
    pub weight: f32,
    /// GGX alpha of the layer, `0..=1`; 90 % gloss is `0.01`.
    pub alpha: f32,
    /// The layer's own index of refraction.
    pub ior: f32,
    /// The layer's linear RGB tint.
    pub tint: [f32; 3],
    /// GGX anisotropy of the layer, `0..=1` (Y34).
    pub anisotropy: f32,
}

impl Coat {
    /// The index of refraction of a clear lacquer.
    pub const IOR: f32 = 1.5;

    /// No layer: the surface is its base alone, sample for sample.
    pub const NONE: Self = Self { weight: 0.0, alpha: 1.0, ior: Self::IOR, tint: [1.0; 3], anisotropy: 0.0 };

    /// The same coat with every field inside the range its lobe is defined on.
    ///
    /// A coat arrives as document data like the base, so an absent, negative or NaN field is repaired
    /// here rather than at each use: an index below one would reflect nothing and a NaN width would
    /// make every sample `None`.
    pub fn sanitised(self) -> Self {
        let weight = if self.weight.is_finite() { self.weight.clamp(0.0, 1.0) } else { 0.0 };
        let alpha = if self.alpha.is_finite() { self.alpha.clamp(0.0, 1.0) } else { 1.0 };
        let ior = if self.ior.is_finite() { self.ior.max(1.0) } else { Self::IOR };
        let tint = self.tint.map(|channel| if channel.is_finite() { channel.clamp(0.0, 1.0) } else { 1.0 });
        let anisotropy = if self.anisotropy.is_finite() { self.anisotropy.clamp(0.0, 1.0) } else { 0.0 };
        Self { weight, alpha, ior, tint, anisotropy }
    }

    /// The GGX width the lobe is evaluated at, which is never a Dirac delta.
    pub fn alpha(self) -> f64 {
        f64::from(self.sanitised().alpha).max(MIN_ROUGHNESS)
    }

    /// The Fresnel reflectance of the layer at `cos`, times the share of the surface it covers.
    pub fn reflectance(self, cos: f64) -> f64 {
        let coat = self.sanitised();
        f64::from(coat.weight) * fresnel_dielectric(cos, f64::from(coat.ior))
    }

    /// The same reflectance as a tinted colour: the scalar share controls the energy split, while
    /// the tint tints what the layer reflects and the rest is absorbed by the layer.
    pub fn reflectance_rgb(self, cos: f64) -> DVec3 {
        let coat = self.sanitised();
        DVec3::from_array(coat.tint.map(f64::from)) * self.reflectance(cos)
    }
}

impl Default for Coat {
    fn default() -> Self {
        Self::NONE
    }
}

/// What a surface is made of, as the tracer needs it.
///
/// One struct rather than three constructors with a tag, because the surfaces of furniture are
/// points of one space: a board is `metallic = 0, transmission = 0`, a handle adds `metallic`, a
/// pane adds `transmission` and a tint, and any of the three can wear a coat. Every field is `f32`
/// because the device reads it as one, and every rule about its range is applied by
/// [`Material::sanitised`] once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// Linear RGB albedo of the diffuse lobe, or a metal's reflectance at normal incidence.
    pub albedo: [f32; 3],
    /// GGX roughness, `0..=1`: the width of the microfacet normal distribution.
    pub roughness: f32,
    /// `0` for a dielectric, `1` for a metal; a value between them mixes the two lobes.
    pub metallic: f32,
    /// Index of refraction of the dielectric interface.
    pub ior: f32,
    /// The fraction of the refracted beam that survives the interface, `0..=1`.
    pub transmission: f32,
    /// Beer-Lambert extinction inside the material, per millimetre, linear RGB.
    pub absorption: [f32; 3],
    /// Dielectric specular level of an opaque base, `0..=1`.
    pub specular: f32,
    /// Linear RGB emitted radiance colour.
    pub emission: [f32; 3],
    /// Emission multiplier.
    pub emission_strength: f32,
    /// Sheen layer weight, `0..=1`.
    pub sheen: f32,
    /// Sheen layer roughness, `0..=1`.
    pub sheen_roughness: f32,
    /// Sheen layer tint, linear RGB.
    pub sheen_tint: [f32; 3],
    /// Bump strength read from the decor's luminance, `0..=1`.
    pub bump: f32,
    /// The clear layer over the base, or [`Coat::NONE`] for a surface that is its base alone.
    pub coat: Coat,
    /// Subsurface scattering weight of the non-metal base, `0..=1` (Y34).
    pub subsurface: f32,
    /// Subsurface mean penetration depth in millimetres (Y34).
    pub subsurface_radius: f32,
    /// GGX metal anisotropy, `0..=1` (Y34).
    pub anisotropy: f32,
    /// Glass per-channel index offset, `0..=0.5` (Y34).
    pub dispersion: f32,
    /// Anisotropy tangent axis in the shading frame's XY plane (Y34); local `+X` by default.
    pub axis: [f32; 2],
    /// The path's chosen dispersion channel (0 red, 1 green, 2 blue, 3 not chosen yet) (Y34).
    pub channel: u8,
}

impl Material {
    /// A painted or veneered surface: diffuse, opaque, dielectric.
    pub fn diffuse(albedo: [f32; 3]) -> Self {
        Self {
            albedo,
            roughness: 1.0,
            metallic: 0.0,
            ior: 1.5,
            transmission: 0.0,
            absorption: [0.0; 3],
            specular: 0.0,
            emission: [0.0; 3],
            emission_strength: 0.0,
            sheen: 0.0,
            sheen_roughness: 0.5,
            sheen_tint: [1.0; 3],
            bump: 0.0,
            coat: Coat::NONE,
            subsurface: 0.0,
            subsurface_radius: 1.0,
            anisotropy: 0.0,
            dispersion: 0.0,
            axis: [1.0, 0.0],
            channel: 3,
        }
    }

    /// A rough conductor: a handle, a rail, a satin fitting.
    pub fn metal(albedo: [f32; 3], roughness: f32) -> Self {
        Self { metallic: 1.0, roughness, ..Self::diffuse(albedo) }
    }

    /// A pane: glass with an index of refraction and a tint per millimetre.
    pub fn glass(ior: f32, roughness: f32, absorption: [f32; 3]) -> Self {
        Self { albedo: [0.0; 3], roughness, ior, transmission: 1.0, absorption, ..Self::diffuse([0.0; 3]) }
    }

    /// The same surface under `coat`, which is how a veneer at 90 % lacquer is one material.
    pub fn with_coat(mut self, coat: Coat) -> Self {
        self.coat = coat;
        self
    }

    /// The same surface with its subsurface scattering weight and radius in millimetres (Y34).
    pub fn with_subsurface(mut self, weight: f32, radius_mm: f32) -> Self {
        self.subsurface = weight;
        self.subsurface_radius = radius_mm;
        self
    }

    /// The same surface with its GGX metal anisotropy and tangent axis (Y34).
    pub fn with_anisotropy(mut self, anisotropy: f32, axis: [f32; 2]) -> Self {
        self.anisotropy = anisotropy;
        self.axis = axis;
        self
    }

    /// The same glass with its per-channel index offset (Y34).
    pub fn with_dispersion(mut self, dispersion: f32) -> Self {
        self.dispersion = dispersion;
        self
    }

    /// The same surface carrying the path's chosen dispersion channel (3 for not chosen) (Y34).
    pub fn with_channel(mut self, channel: u8) -> Self {
        self.channel = channel.min(3);
        self
    }

    /// The same material with every field inside the range the lobes are defined on.
    ///
    /// A material arrives as document data through a shell that may have written anything, so the
    /// ranges are enforced here, once, instead of at each use: an albedo outside `0..=1` would emit
    /// light, a roughness of NaN would make every sample `None`, and an index of refraction below one
    /// would refract the wrong way.
    pub fn sanitised(self) -> Self {
        let channel = |value: f32| if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 };
        let absorption = self.absorption.map(|value| if value.is_finite() { value.max(0.0) } else { 0.0 });
        let strength = if self.emission_strength.is_finite() { self.emission_strength.max(0.0) } else { 0.0 };
        Self {
            albedo: self.albedo.map(channel),
            roughness: channel(self.roughness),
            metallic: channel(self.metallic),
            ior: if self.ior.is_finite() { self.ior.max(1.0) } else { 1.5 },
            transmission: channel(self.transmission),
            absorption,
            specular: channel(self.specular),
            emission: self.emission.map(channel),
            emission_strength: strength,
            sheen: channel(self.sheen),
            sheen_roughness: channel(self.sheen_roughness),
            sheen_tint: self.sheen_tint.map(channel),
            bump: channel(self.bump),
            coat: self.coat.sanitised(),
            subsurface: channel(self.subsurface),
            subsurface_radius: if self.subsurface_radius.is_finite() { self.subsurface_radius.max(0.0) } else { 1.0 },
            anisotropy: channel(self.anisotropy),
            dispersion: if self.dispersion.is_finite() { self.dispersion.clamp(0.0, 1.0) } else { 0.0 },
            axis: {
                let [x, y] = self.axis;
                let length = (x * x + y * y).sqrt();
                if x.is_finite() && y.is_finite() && length > 1.0e-6 { [x / length, y / length] } else { [1.0, 0.0] }
            },
            channel: self.channel.min(3),
        }
    }

    /// The GGX `alpha` pair `(along the anisotropy axis, across it)`.
    pub fn alpha_pair(&self) -> (f64, f64) {
        anisotropic_alphas(self.alpha(), f64::from(self.sanitised().anisotropy))
    }

    /// The coat's GGX `alpha` pair.
    pub fn coat_alpha_pair(&self) -> (f64, f64) {
        let coat = self.sanitised().coat;
        anisotropic_alphas(coat.alpha(), f64::from(coat.anisotropy))
    }

    /// The opaque dielectric's normal-incidence reflectance share, `0` for a metal or a pane.
    pub fn dielectric_specular(self) -> f64 {
        let material = self.sanitised();
        if material.metallic > 0.0 || material.is_pane() {
            return 0.0;
        }
        let ior = f64::from(material.ior.max(1.0));
        let f0 = ((ior - 1.0) / (ior + 1.0)).powi(2);
        (f64::from(material.specular) * f0).clamp(0.0, 1.0)
    }

    /// How much of the non-metal base the sheen layer covers, `0..=1`.
    pub fn sheen_share(self) -> f64 {
        let material = self.sanitised();
        if material.metallic >= 1.0 { 0.0 } else { f64::from(material.sheen).clamp(0.0, 1.0) }
    }

    /// The grazing weight of the sheen layer at `cos`, `0` at the normal and one at the grazing.
    pub fn sheen_weight(self, cos: f64) -> f64 {
        let material = self.sanitised();
        let exponent = 1.0 + 4.0 * (1.0 - f64::from(material.sheen_roughness).clamp(0.0, 1.0));
        (1.0 - cos.clamp(0.0, 1.0)).powf(exponent)
    }

    /// GGX's `alpha`, which is Disney's roughness squared.
    pub fn alpha(self) -> f64 {
        let roughness = f64::from(self.roughness.clamp(0.0, 1.0));
        (roughness * roughness).max(MIN_ROUGHNESS)
    }

    /// The share of the base's light the coat passes at `cos_o`, `1 - weight · F(cos_o)`.
    ///
    /// The layer reflects its own Fresnel and lets the rest through, so a lacquer at 4 % in the
    /// middle of a board gives the veneer 96 % of the beam (ADR 0243). The transmittance scales a
    /// base lobe's value and its draw probability alike, which is why it cancels out of the weight a
    /// base sample is taken with and only changes how often each lobe is drawn.
    pub fn transmittance(self, cos: f64) -> f64 {
        (1.0 - self.coat.reflectance(cos)).clamp(0.0, 1.0)
    }

    /// Whether the surface is a pane: a dielectric that the beam crosses.
    pub fn is_pane(self) -> bool {
        self.metallic <= 0.0 && self.transmission > 0.0
    }
}

/// The shading frame of one hit: the face's normal and two tangents, so a local direction can become
/// a world one and back.
///
/// The frame is built once per hit, from the normal the ray's traversal reports (which faces the ray)
/// and the world axis least aligned with it, so the basis is continuous over the surface and a bump
/// of the normal never flips a lobe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// The shading normal, unit length and facing the viewer.
    pub normal: DVec3,
    /// The first tangent, unit length and on the surface.
    pub tangent: DVec3,
    /// The second tangent, `normal × tangent`.
    pub bitangent: DVec3,
}

impl Frame {
    /// The frame of a surface whose normal faces the viewer.
    pub fn new(normal: DVec3) -> Option<Self> {
        let length = normal.length();
        if !normal.is_finite() || length <= 0.0 {
            return None;
        }
        let normal = normal / length;
        // Any axis not parallel to the normal gives a usable tangent; the helper picks the one that is
        // least parallel, which is what keeps the basis well conditioned near a face's edge.
        let helper = if normal.z.abs() < 0.9 { DVec3::Z } else { DVec3::X };
        let tangent = normal.cross(helper).try_normalize()?;
        Some(Self { normal, tangent, bitangent: normal.cross(tangent).normalize() })
    }

    /// A world direction in this frame.
    pub fn to_local(self, world: DVec3) -> DVec3 {
        DVec3::new(world.dot(self.tangent), world.dot(self.bitangent), world.dot(self.normal))
    }

    /// A local direction in world space.
    pub fn to_world(self, local: DVec3) -> DVec3 {
        self.tangent * local.x + self.bitangent * local.y + self.normal * local.z
    }
}

/// What one scattering event produced.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scatter {
    /// The outgoing direction in the shading frame; below the surface when the ray crossed it.
    pub direction: DVec3,
    /// `f |cos| / pdf`, which the integrator multiplies the throughput by.
    pub weight: DVec3,
    /// The density the direction was drawn with, in the measure of [`Scatter::direction`].
    pub pdf: f64,
    /// Whether the beam crossed the surface, which turns the medium's absorption on or off.
    pub transmitted: bool,
    /// The dispersion channel this path carries (0..=2), or 3 when none was chosen (Y34).
    pub channel: u8,
}

/// The GGX normal distribution function.
pub fn distribution(cos_h: f64, alpha: f64) -> f64 {
    let a2 = alpha * alpha;
    let d = cos_h * cos_h * (a2 - 1.0) + 1.0;
    if d <= 0.0 {
        return 0.0;
    }
    a2 / (PI * d * d)
}

/// The Smith masking term's `Λ`, which is what the height-correlated `G2` is built from.
///
/// The term is a function of the angle from the normal and not of the side the beam is on, so a
/// transmitted direction enters it with the magnitude of its cosine.
pub fn lambda(cos: f64, alpha: f64) -> f64 {
    let c = cos.abs().clamp(1.0e-6, 1.0);
    let tan2 = (1.0 - c * c) / (c * c);
    let root = 1.0 + alpha * alpha * tan2;
    if !root.is_finite() {
        return 0.0;
    }
    0.5 * (root.sqrt() - 1.0)
}

/// The height-correlated Smith `G2`, which is `1 / (1 + Λo + Λi)`.
pub fn masking(cos_o: f64, cos_i: f64, alpha: f64) -> f64 {
    let denominator = 1.0 + lambda(cos_o, alpha) + lambda(cos_i, alpha);
    if !denominator.is_finite() || denominator <= 0.0 {
        return 0.0;
    }
    1.0 / denominator
}

/// Schlick's approximation of a conductor's Fresnel reflectance.
pub fn fresnel_schlick(cos: f64, f0: DVec3) -> DVec3 {
    let m = (1.0 - cos.clamp(0.0, 1.0)).powi(5);
    f0 + (DVec3::ONE - f0) * m
}

/// The exact Fresnel reflectance of a dielectric interface, `eta` being `n_t / n_i`.
///
/// Total internal reflection is the case the square root turns imaginary, and the answer there is one:
/// a beam inside glass that meets the surface beyond the critical angle leaves no light behind.
pub fn fresnel_dielectric(cos_i: f64, eta: f64) -> f64 {
    let cos_i = cos_i.clamp(0.0, 1.0);
    if !eta.is_finite() || eta <= 0.0 {
        return 1.0;
    }
    let sin2_t = (1.0 - cos_i * cos_i) / (eta * eta);
    if sin2_t >= 1.0 {
        return 1.0;
    }
    let cos_t = (1.0 - sin2_t).sqrt();
    let rs = (cos_i - eta * cos_t) / (cos_i + eta * cos_t);
    let rp = (eta * cos_i - cos_t) / (eta * cos_i + cos_t);
    let reflectance = 0.5 * (rs * rs + rp * rp);
    reflectance.clamp(0.0, 1.0)
}

/// The transmitted direction of a beam arriving along `wo`, or `None` past the critical angle.
///
/// The returned direction has a negative `z`: it goes into the surface, which is the sign the
/// integrator reads as "the beam crossed the interface". This is the smooth interface, the one a pane
/// of zero roughness keeps; a frosted pane meets its beam on a tilted microfacet, [`refract_about`].
pub fn refract(wo: DVec3, eta: f64) -> Option<DVec3> {
    refract_about(wo, DVec3::Z, eta)
}

/// The transmitted direction of a beam arriving along `wo` through a microfacet faced by `h`.
///
/// Snell's law at the microfacet, in the form Walter, Marschner, Li and Torrance (2007, eq. 17) write
/// it: the tangential part of the beam is divided by the ratio and the rest is carried by the normal.
/// `wo` points from the surface towards the viewer, so `wo · h` is the cosine on the incident side.
/// A ratio that turns the transmitted sine imaginary is total internal reflection at that microfacet
/// and answers `None`, exactly as the smooth interface does past its critical angle.
pub fn refract_about(wo: DVec3, h: DVec3, eta: f64) -> Option<DVec3> {
    let cos_i = wo.dot(h).clamp(0.0, 1.0);
    if !eta.is_finite() || eta <= 0.0 || !h.is_finite() {
        return None;
    }
    let sin2_t = (1.0 - cos_i * cos_i) / (eta * eta);
    if sin2_t >= 1.0 {
        return None;
    }
    let cos_t = (1.0 - sin2_t).sqrt();
    let direction = -wo / eta + h * (cos_i / eta - cos_t);
    let length = direction.length();
    if length <= 0.0 || !direction.is_finite() {
        return None;
    }
    Some(direction / length)
}

/// A visible normal drawn from the GGX distribution, by Heitz's (2018) method.
///
/// The visible-normal sampling is what makes a low roughness converge: drawing from the full
/// distribution spends most of its samples on normals the viewer cannot see, and the weights that
/// come out are the fireflies.
fn sample_visible_normal_heitz(wo: DVec3, alpha: f64, u: DVec2) -> Option<DVec3> {
    if !(0.0..1.0).contains(&u.x) || !(0.0..1.0).contains(&u.y) {
        return None;
    }
    let scaled = DVec3::new(alpha * wo.x, alpha * wo.y, wo.z);
    let length = scaled.length();
    if length <= 0.0 {
        return None;
    }
    let vh = scaled / length;
    let lensq = vh.x * vh.x + vh.y * vh.y;
    let t1 = if lensq > 1.0e-12 { DVec3::new(-vh.y, vh.x, 0.0) / lensq.sqrt() } else { DVec3::X };
    let t2 = vh.cross(t1);
    let r = u.x.sqrt();
    let phi = 2.0 * PI * u.y;
    let first = r * phi.cos();
    // The second coordinate is warped towards the pole of the hemisphere around the view, which is
    // the step that makes the sample follow the visible-normal density rather than a plain cap: a
    // plain cap is cosine weighted and lands a sixth of its normals too close to the horizon.
    let s = 0.5 * (1.0 + vh.z);
    let second = (1.0 - s) * (1.0 - first * first).max(0.0).sqrt() + s * (r * phi.sin());
    let last = (1.0 - first * first - second * second).max(0.0).sqrt();
    let p = t1 * first + t2 * second + vh * last;
    let normal = DVec3::new(alpha * p.x, alpha * p.y, p.z.max(1.0e-9));
    normal.try_normalize()
}

/// The Jacobi eigenvalues and eigenvectors of a symmetric three-by-three matrix.
///
/// The eigenvectors are returned as columns and sorted ascending by eigenvalue; ten sweeps are far
/// past convergence for a three-by-three matrix and use only arithmetic, so the host and the shader
/// transcribe the same deterministic computation.
#[allow(clippy::needless_range_loop)]
fn symmetric_eigen(mut a: [[f64; 3]; 3]) -> ([f64; 3], [DVec3; 3]) {
    let mut v = [[1.0f64, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..10 {
        for (p, q) in [(0usize, 1usize), (0, 2), (1, 2)] {
            let apq = a[p][q];
            if apq.abs() < 1.0e-18 {
                continue;
            }
            let app = a[p][p];
            let aqq = a[q][q];
            let theta = (aqq - app) / (2.0 * apq);
            let sign = if theta >= 0.0 { 1.0 } else { -1.0 };
            let t = sign / (theta.abs() + (theta * theta + 1.0).sqrt());
            let c = 1.0 / (t * t + 1.0).sqrt();
            let s = t * c;
            for k in 0..3 {
                if k != p && k != q {
                    let akp = a[k][p];
                    let akq = a[k][q];
                    a[k][p] = c * akp - s * akq;
                    a[p][k] = a[k][p];
                    a[k][q] = s * akp + c * akq;
                    a[q][k] = a[k][q];
                }
            }
            a[p][p] = c * c * app - 2.0 * s * c * apq + s * s * aqq;
            a[q][q] = s * s * app + 2.0 * s * c * apq + c * c * aqq;
            a[p][q] = 0.0;
            a[q][p] = 0.0;
            for k in 0..3 {
                let vkp = v[k][p];
                let vkq = v[k][q];
                v[k][p] = c * vkp - s * vkq;
                v[k][q] = s * vkp + c * vkq;
            }
        }
    }
    let mut vals = [a[0][0], a[1][1], a[2][2]];
    let mut vecs = [
        DVec3::new(v[0][0], v[1][0], v[2][0]),
        DVec3::new(v[0][1], v[1][1], v[2][1]),
        DVec3::new(v[0][2], v[1][2], v[2][2]),
    ];
    for i in 0..3 {
        for j in (i + 1)..3 {
            if vals[j] < vals[i] {
                vals.swap(i, j);
                vecs.swap(i, j);
            }
        }
    }
    (vals, vecs)
}

/// The bounded visible-normal sampling frame: the Heitz basis and the reflection-validity cone in
/// that basis (Eto and Tokuyoshi 2023).
///
/// The cone `M(p) = 2 p_z (Vh·p) - Vh_z p^T A² p > 0` is a symmetric quadratic form on the stretched
/// normal `p`; its eigenbasis turns the valid directions into an exact ellipse in the first two
/// coordinates. Sampling the ellipse uniformly draws only normals whose reflection stays above the
/// horizon, and the density ratio between that proposal and the visible-normal distribution is
/// computed pointwise from the sampled normal.
struct BoundedVndf {
    vh: DVec3,
    t1: DVec3,
    t2: DVec3,
    vecs: [DVec3; 3],
    a1: f64,
    a2: f64,
    scale: f64,
    ax: f64,
    ay: f64,
}

/// The bounded visible-normal frame of one view and lobe width pair.
fn bounded_frame(wo: DVec3, ax: f64, ay: f64) -> Option<BoundedVndf> {
    if !wo.is_finite() || wo.z <= 0.0 || !ax.is_finite() || !ay.is_finite() || ax <= 0.0 || ay <= 0.0 {
        return None;
    }
    let ax = ax.max(1.0e-9);
    let ay = ay.max(1.0e-9);
    let scaled = DVec3::new(ax * wo.x, ay * wo.y, wo.z);
    let vh = scaled.try_normalize()?;
    let lensq = vh.x * vh.x + vh.y * vh.y;
    let (t1, t2) = if lensq > 1.0e-24 {
        let t1 = DVec3::new(-vh.y, vh.x, 0.0) / lensq.sqrt();
        (t1, vh.cross(t1))
    } else {
        (DVec3::X, vh.cross(DVec3::X))
    };
    let dx = ax * ax;
    let dy = ay * ay;
    let t1d = DVec3::new(t1.x * dx, t1.y * dy, t1.z);
    let t2d = DVec3::new(t2.x * dx, t2.y * dy, t2.z);
    let vhd = DVec3::new(vh.x * dx, vh.y * dy, vh.z);
    let db = [
        [t1.dot(t1d), t1.dot(t2d), t1.dot(vhd)],
        [t2.dot(t1d), t2.dot(t2d), t2.dot(vhd)],
        [vh.dot(t1d), vh.dot(t2d), vh.dot(vhd)],
    ];
    let zv = [t1.z, t2.z, vh.z];
    let mut q = [[0.0f64; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            let e3_i = if i == 2 { 1.0 } else { 0.0 };
            let e3_j = if j == 2 { 1.0 } else { 0.0 };
            q[i][j] = zv[i] * e3_j + e3_i * zv[j] - vh.z * db[i][j];
        }
    }
    let (vals, mut vecs) = symmetric_eigen(q);
    if !(vals[2] > 0.0 && vals[0] < 0.0 && vals[1] < 0.0) {
        return None;
    }
    if vecs[2].z < 0.0 {
        vecs[2] = -vecs[2];
    }
    let l0 = vals[2];
    let a1 = (l0 - vals[0]) / l0;
    let a2 = (l0 - vals[1]) / l0;
    let s = 0.5 * (1.0 + vh.z);
    let denom = s * (a1 * a2).sqrt();
    if !denom.is_finite() || denom <= 0.0 {
        return None;
    }
    Some(BoundedVndf { vh, t1, t2, vecs, a1, a2, scale: 1.0 / denom, ax, ay })
}

/// The density ratio `p_vndf / q` of one normal drawn by [`sample_bounded_vndf`].
///
/// The proposal is uniform in the eigenbasis ellipse, so its density in the Heitz projected
/// coordinates is proportional to `y0`; the visible-normal density is proportional to the Vh
/// coordinate `c`. The ratio is evaluated from the normal itself, so the sampler weight and the pdf
/// used by multiple importance sampling agree pointwise.
fn bounded_ratio_for(frame: &BoundedVndf, h: DVec3) -> f64 {
    let stretched = DVec3::new(h.x / frame.ax, h.y / frame.ay, h.z).try_normalize();
    let Some(p) = stretched else { return 0.0 };
    let x = [p.dot(frame.t1), p.dot(frame.t2), p.dot(frame.vh)];
    let y0 = frame.vecs[2].dot(DVec3::new(x[0], x[1], x[2]));
    let c = x[2];
    if !y0.is_finite() || y0 <= 1.0e-12 || !c.is_finite() || c <= 0.0 {
        return 0.0;
    }
    c * frame.scale / y0
}

/// The bounded visible-normal draw in the local frame: the normal and its proposal/local ratio.
///
/// The ellipse of valid reflections is sampled directly; every draw returns a normal whose
/// reflection is above the horizon, with no rejection below the horizon.
pub fn sample_bounded_vndf(wo: DVec3, ax: f64, ay: f64, u: DVec2) -> Option<(DVec3, f64)> {
    if !(0.0..1.0).contains(&u.x) || !(0.0..1.0).contains(&u.y) {
        return None;
    }
    let frame = bounded_frame(wo, ax, ay)?;
    let r = u.x.sqrt();
    let phi = 2.0 * PI * u.y;
    let y1 = r * phi.cos() / frame.a1.sqrt();
    let y2 = r * phi.sin() / frame.a2.sqrt();
    let y0_sq = 1.0 - y1 * y1 - y2 * y2;
    if y0_sq < 0.0 {
        return None;
    }
    let y0 = y0_sq.sqrt();
    let x = frame.vecs[0] * y1 + frame.vecs[1] * y2 + frame.vecs[2] * y0;
    let p = frame.t1 * x.x + frame.t2 * x.y + frame.vh * x.z;
    let h = DVec3::new(frame.ax * p.x, frame.ay * p.y, p.z).try_normalize()?;
    if h.z <= 0.0 || wo.dot(h) <= 0.0 {
        return None;
    }
    let ratio = bounded_ratio_for(&frame, h);
    if !ratio.is_finite() || ratio <= 0.0 {
        return None;
    }
    Some((h, ratio))
}

/// The density ratio of the bounded proposal for one normal at this view and lobe widths.
pub fn bounded_ratio_normal(wo: DVec3, ax: f64, ay: f64, h: DVec3) -> f64 {
    bounded_frame(wo, ax, ay).map_or(1.0, |frame| bounded_ratio_for(&frame, h))
}

/// The density ratio of the bounded proposal for an isotropic lobe at one normal.
pub fn bounded_ratio_at(wo: DVec3, ax: f64, ay: f64, h: DVec3) -> f64 {
    bounded_ratio_normal(wo, ax, ay, h)
}

/// The bounded visible-normal draw in the shading frame for an isotropic lobe.
pub fn sample_visible_normal(wo: DVec3, alpha: f64, u: DVec2) -> Option<DVec3> {
    sample_bounded_vndf(wo, alpha, alpha, u).map(|(h, _)| h)
}

/// The density ratio of the bounded proposal for an anisotropic lobe at one normal.
pub fn bounded_ratio_anisotropic_at(wo: DVec3, axis: [f32; 2], alpha_t: f64, alpha_b: f64, h: DVec3) -> f64 {
    let (tangent, bitangent) = axis_basis(axis);
    let wo_a = along_axis(wo, tangent, bitangent);
    let h_a = along_axis(h, tangent, bitangent);
    bounded_ratio_normal(wo_a, alpha_t, alpha_b, h_a)
}

/// The density of a reflected direction under visible-normal sampling.
pub fn ggx_pdf(wo: DVec3, wi: DVec3, alpha: f64) -> f64 {
    let Some(h) = (wo + wi).try_normalize() else { return 0.0 };
    if wo.z <= 0.0 || wi.z <= 0.0 || h.z <= 0.0 {
        return 0.0;
    }
    let ratio = bounded_ratio_normal(wo, alpha, alpha, h);
    let g1 = 1.0 / (1.0 + lambda(wo.z, alpha));
    let density = distribution(h.z, alpha) * g1 * wo.dot(h) / wo.z;
    if !density.is_finite() || !ratio.is_finite() || ratio <= 0.0 {
        return 0.0;
    }
    density / (4.0 * wo.dot(h).abs().max(1.0e-9) * ratio)
}

/// The microfacet that refracts `wo` towards `wi`: Walter et al.'s transmission half vector.
///
/// The half vector of a refraction is `wo + eta · wi` up to its sign, and the sign is not free: entering
/// a denser medium the sum points into the surface and the normal is its negation, leaving it the sum
/// is the normal. Flipping whichever sign comes out positive would answer the same normal for a beam
/// that never crossed anything — the reflection-like root — and count its direction twice in a density.
fn transmissive_normal(wo: DVec3, wi: DVec3, eta: f64) -> Option<DVec3> {
    let h = (wo + wi * eta).try_normalize()?;
    let h = if eta > 1.0 { -h } else { h };
    if h.z <= 0.0 {
        return None;
    }
    Some(h)
}

/// The density of one transmitted direction under visible-normal sampling, without the draw's share.
///
/// The draw is the one the reflection lobe makes — a visible microfacet normal — carried through the
/// refraction, so the density in `wi` is the density of `h` times the Jacobian of that map,
/// `eta² |wi · h| / |wo + eta wi|²`, the change of variables that is `1 / (4 wo · h)` for a reflection.
pub fn transmission_pdf(wo: DVec3, wi: DVec3, alpha: f64, eta: f64) -> f64 {
    if wo.z <= 0.0 || wi.z >= 0.0 || !wo.is_finite() || !wi.is_finite() {
        return 0.0;
    }
    let Some(h) = transmissive_normal(wo, wi, eta) else { return 0.0 };
    let cos_h = wo.dot(h);
    let length_squared = (wo + wi * eta).length_squared();
    if cos_h <= 0.0 || length_squared <= 0.0 || !length_squared.is_finite() {
        return 0.0;
    }
    let g1 = 1.0 / (1.0 + lambda(wo.z, alpha));
    let density = distribution(h.z, alpha) * g1 * cos_h / wo.z;
    let jacobian = eta * eta * wi.dot(h).abs() / length_squared;
    let value = density * jacobian;
    if value.is_finite() { value.max(0.0) } else { 0.0 }
}

/// The full visible-normal density of one GGX reflection direction (Heitz 2018), used by the pane's
/// interface reflection so glass keeps its Heitz draw and density pair unchanged.
pub fn ggx_pdf_heitz(wo: DVec3, wi: DVec3, alpha: f64) -> f64 {
    let Some(h) = (wo + wi).try_normalize() else { return 0.0 };
    if wo.z <= 0.0 || wi.z <= 0.0 || h.z <= 0.0 {
        return 0.0;
    }
    let g1 = 1.0 / (1.0 + lambda(wo.z, alpha));
    let density = distribution(h.z, alpha) * g1 * wo.dot(h) / wo.z;
    if !density.is_finite() {
        return 0.0;
    }
    density / (4.0 * wo.dot(h).abs().max(1.0e-9))
}

/// The GGX reflection lobe's value, `f_ss`, with `fresnel` giving the reflectance of one half angle.
fn ggx_eval(wo: DVec3, wi: DVec3, alpha: f64, fresnel: impl Fn(f64) -> DVec3) -> DVec3 {
    if wo.z <= 0.0 || wi.z <= 0.0 {
        return DVec3::ZERO;
    }
    let Some(h) = (wo + wi).try_normalize() else { return DVec3::ZERO };
    if h.z <= 0.0 {
        return DVec3::ZERO;
    }
    let d = distribution(h.z, alpha);
    if d <= 0.0 {
        return DVec3::ZERO;
    }
    let g = masking(wo.z, wi.z, alpha);
    let f = fresnel(wo.dot(h).clamp(0.0, 1.0));
    f * (d * g / (4.0 * wo.z * wi.z))
}

/// The two GGX widths of an anisotropic lobe for `alpha` and `anisotropy` in `0..=1`.
///
/// The fibre direction carries the wider roughness (`alpha / aspect`) and the across-fibre direction
/// the narrower (`alpha * aspect`) with `aspect = sqrt(1 - 0.9 * anisotropy)`, so the highlight
/// stretches along the fibre. An anisotropy of zero is the isotropic pair, bit for bit.
pub fn anisotropic_alphas(alpha: f64, anisotropy: f64) -> (f64, f64) {
    if anisotropy.is_nan() || anisotropy <= 0.0 {
        return (alpha, alpha);
    }
    let a = anisotropy.clamp(0.0, 1.0);
    let aspect = (1.0 - MAX_ANISOTROPY_ASPECT * a).max(0.0).sqrt();
    if aspect <= 0.0 {
        return (alpha, alpha);
    }
    ((alpha / aspect).max(MIN_ROUGHNESS), (alpha * aspect).max(MIN_ROUGHNESS))
}

/// The unit tangent axis and its perpendicular in the shading frame's XY plane.
fn axis_basis(axis: [f32; 2]) -> (DVec3, DVec3) {
    let [x, y] = axis;
    let length = (x * x + y * y).sqrt();
    let (x, y) = if x.is_finite() && y.is_finite() && length > 1.0e-6 { (x / length, y / length) } else { (1.0, 0.0) };
    let tangent = DVec3::new(f64::from(x), f64::from(y), 0.0);
    let bitangent = DVec3::new(-f64::from(y), f64::from(x), 0.0);
    (tangent, bitangent)
}

/// A local direction in the anisotropy axis frame `(along, across, normal)`.
fn along_axis(v: DVec3, tangent: DVec3, bitangent: DVec3) -> DVec3 {
    DVec3::new(v.dot(tangent), v.dot(bitangent), v.z)
}

/// A direction in the anisotropy axis frame back in the shading frame.
fn from_axis(v: DVec3, tangent: DVec3, bitangent: DVec3) -> DVec3 {
    tangent * v.x + bitangent * v.y + DVec3::Z * v.z
}

/// The anisotropic GGX normal distribution, in the axis frame.
pub fn distribution_anisotropic(h: DVec3, alpha_t: f64, alpha_b: f64) -> f64 {
    let a2 = alpha_t * alpha_t;
    let b2 = alpha_b * alpha_b;
    let d = (h.x * h.x) / a2 + (h.y * h.y) / b2 + h.z * h.z;
    if !d.is_finite() || d <= 0.0 {
        return 0.0;
    }
    let value = 1.0 / (PI * alpha_t * alpha_b * d * d);
    if value.is_finite() { value.max(0.0) } else { 0.0 }
}

/// The anisotropic Smith masking `Λ` in the axis frame.
pub fn lambda_anisotropic(v: DVec3, alpha_t: f64, alpha_b: f64) -> f64 {
    let z = v.z.abs().clamp(1.0e-6, 1.0);
    let ratio2 = (alpha_t * alpha_t * v.x * v.x + alpha_b * alpha_b * v.y * v.y) / (z * z);
    let root = 1.0 + ratio2;
    if !root.is_finite() {
        return 0.0;
    }
    0.5 * (root.sqrt() - 1.0)
}

/// The height-correlated anisotropic Smith masking `G2`, in the axis frame.
pub fn masking_anisotropic(wo: DVec3, wi: DVec3, alpha_t: f64, alpha_b: f64) -> f64 {
    let denominator = 1.0 + lambda_anisotropic(wo, alpha_t, alpha_b) + lambda_anisotropic(wi, alpha_t, alpha_b);
    if !denominator.is_finite() || denominator <= 0.0 {
        return 0.0;
    }
    1.0 / denominator
}

/// The anisotropic GGX reflection lobe's value at `(wo, wi)`, in the shading frame.
pub fn ggx_eval_anisotropic(
    wo: DVec3,
    wi: DVec3,
    axis: [f32; 2],
    alpha_t: f64,
    alpha_b: f64,
    fresnel: impl Fn(f64) -> DVec3,
) -> DVec3 {
    if wo.z <= 0.0 || wi.z <= 0.0 {
        return DVec3::ZERO;
    }
    let (tangent, bitangent) = axis_basis(axis);
    let wo_a = along_axis(wo, tangent, bitangent);
    let wi_a = along_axis(wi, tangent, bitangent);
    let Some(h) = (wo_a + wi_a).try_normalize() else { return DVec3::ZERO };
    if h.z <= 0.0 {
        return DVec3::ZERO;
    }
    let d = distribution_anisotropic(h, alpha_t, alpha_b);
    if d <= 0.0 {
        return DVec3::ZERO;
    }
    let g = masking_anisotropic(wo_a, wi_a, alpha_t, alpha_b);
    let f = fresnel(wo_a.dot(h).clamp(0.0, 1.0));
    f * (d * g / (4.0 * wo.z * wi.z))
}

/// The anisotropic GGX density of a reflected direction, in the shading frame.
pub fn ggx_pdf_anisotropic(wo: DVec3, wi: DVec3, axis: [f32; 2], alpha_t: f64, alpha_b: f64) -> f64 {
    let (tangent, bitangent) = axis_basis(axis);
    let wo_a = along_axis(wo, tangent, bitangent);
    let wi_a = along_axis(wi, tangent, bitangent);
    let Some(h) = (wo_a + wi_a).try_normalize() else { return 0.0 };
    if wo.z <= 0.0 || wi.z <= 0.0 || h.z <= 0.0 {
        return 0.0;
    }
    let ratio = bounded_ratio_normal(wo_a, alpha_t, alpha_b, h);
    let g1 = 1.0 / (1.0 + lambda_anisotropic(wo_a, alpha_t, alpha_b));
    let density = distribution_anisotropic(h, alpha_t, alpha_b) * g1 * wo_a.dot(h).max(0.0) / wo.z;
    if !density.is_finite() || density <= 0.0 || !ratio.is_finite() || ratio <= 0.0 {
        return 0.0;
    }
    density / (4.0 * wo_a.dot(h).abs().max(1.0e-9) * ratio)
}

/// `G2 / G1` at the viewer for an anisotropic lobe, the factor its sample weight carries.
pub fn anisotropic_keep(wo: DVec3, wi: DVec3, axis: [f32; 2], alpha_t: f64, alpha_b: f64) -> f64 {
    let (tangent, bitangent) = axis_basis(axis);
    let wo_a = along_axis(wo, tangent, bitangent);
    let wi_a = along_axis(wi, tangent, bitangent);
    masking_anisotropic(wo_a, wi_a, alpha_t, alpha_b) * (1.0 + lambda_anisotropic(wo_a, alpha_t, alpha_b))
}

/// A visible normal drawn from an anisotropic GGX distribution (Heitz 2018), in the shading frame.
fn sample_visible_normal_heitz_anisotropic(
    wo: DVec3,
    axis: [f32; 2],
    alpha_t: f64,
    alpha_b: f64,
    u: DVec2,
) -> Option<DVec3> {
    if !(0.0..1.0).contains(&u.x) || !(0.0..1.0).contains(&u.y) {
        return None;
    }
    let (tangent, bitangent) = axis_basis(axis);
    let wo_a = along_axis(wo, tangent, bitangent);
    let scaled = DVec3::new(alpha_t * wo_a.x, alpha_b * wo_a.y, wo_a.z);
    let length = scaled.length();
    if length <= 0.0 || !length.is_finite() {
        return None;
    }
    let vh = scaled / length;
    let lensq = vh.x * vh.x + vh.y * vh.y;
    let t1 = if lensq > 1.0e-12 { DVec3::new(-vh.y, vh.x, 0.0) / lensq.sqrt() } else { DVec3::X };
    let t2 = vh.cross(t1);
    let r = u.x.sqrt();
    let phi = 2.0 * PI * u.y;
    let first = r * phi.cos();
    let s = 0.5 * (1.0 + vh.z);
    let second = (1.0 - s) * (1.0 - first * first).max(0.0).sqrt() + s * (r * phi.sin());
    let last = (1.0 - first * first - second * second).max(0.0).sqrt();
    let p = t1 * first + t2 * second + vh * last;
    let h_a = DVec3::new(alpha_t * p.x, alpha_b * p.y, p.z.max(1.0e-9));
    let h_a = h_a.try_normalize()?;
    from_axis(h_a, tangent, bitangent).try_normalize()
}

/// The bounded visible-normal draw in the shading frame for an anisotropic lobe, with its ratio.
pub fn sample_visible_normal_anisotropic(
    wo: DVec3,
    axis: [f32; 2],
    alpha_t: f64,
    alpha_b: f64,
    u: DVec2,
) -> Option<DVec3> {
    let (tangent, bitangent) = axis_basis(axis);
    let wo_a = along_axis(wo, tangent, bitangent);
    let (h_a, _) = sample_bounded_vndf(wo_a, alpha_t, alpha_b, u)?;
    from_axis(h_a, tangent, bitangent).try_normalize()
}

/// The bounded visible-normal draw for an anisotropic lobe, returning the constant ratio as well.
pub fn sample_bounded_visible_normal_anisotropic(
    wo: DVec3,
    axis: [f32; 2],
    alpha_t: f64,
    alpha_b: f64,
    u: DVec2,
) -> Option<(DVec3, f64)> {
    let (tangent, bitangent) = axis_basis(axis);
    let wo_a = along_axis(wo, tangent, bitangent);
    let (h_a, ratio) = sample_bounded_vndf(wo_a, alpha_t, alpha_b, u)?;
    let h = from_axis(h_a, tangent, bitangent).try_normalize()?;
    Some((h, ratio))
}

/// The Kubelka–Munk two-stream diffuse reflectance of a scattering base per linear RGB channel.
///
/// `albedo` is the single-scattering albedo and `absorption * radius` the extinction over the
/// penetration depth `radius` in millimetres; `a = albedo * exp(-absorption * radius)` is the
/// effective single-scattering albedo. The two-stream reflectance is evaluated as
/// `1 / (1 + k + sqrt(k^2 + 2 k))` with `k = (1 - a) / a`, which is exact at both ends: a=0 gives 0
/// and a=1 gives 1, so a white non-absorbing base is the white furnace. This is the bounded
/// diffusion model of Y34: two streams, no random walk in space and no table.
pub fn subsurface_reflectance(albedo: DVec3, absorption: DVec3, radius_mm: f64) -> DVec3 {
    let radius = if radius_mm.is_finite() { radius_mm.max(0.0) } else { 0.0 };
    let attenuate = |value: f64| (-value.max(0.0) * radius).exp();
    DVec3::new(
        kubelka_munk(albedo.x.clamp(0.0, 1.0) * attenuate(absorption.x)),
        kubelka_munk(albedo.y.clamp(0.0, 1.0) * attenuate(absorption.y)),
        kubelka_munk(albedo.z.clamp(0.0, 1.0) * attenuate(absorption.z)),
    )
}

fn kubelka_munk(a: f64) -> f64 {
    if a.is_nan() || a <= 0.0 {
        return 0.0;
    }
    if a >= 1.0 {
        return 1.0;
    }
    let k = (1.0 - a) / a;
    let value = 1.0 / (1.0 + k + (k * k + 2.0 * k).max(0.0).sqrt());
    if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 }
}

/// The per-channel Fresnel reflectance of a pane whose index differs by `dispersion`.
fn fresnel_dielectric_rgb(cos: f64, material: Material, inside: bool) -> DVec3 {
    let ior = f64::from(material.ior.max(1.0));
    let dispersion = f64::from(material.dispersion.clamp(0.0, 1.0));
    let red = (ior - dispersion).max(1.0);
    let blue = (ior + dispersion).max(1.0);
    let ratio = |n: f64| if inside { 1.0 / n } else { n };
    DVec3::new(
        fresnel_dielectric(cos, ratio(red)),
        fresnel_dielectric(cos, ratio(ior)),
        fresnel_dielectric(cos, ratio(blue)),
    )
}

/// The interface ratio `n_t / n_i` of one RGB channel of a pane.
fn interface_ratio_channel(material: Material, inside: bool, channel: usize) -> f64 {
    let ior = f64::from(material.ior.max(1.0));
    let dispersion = f64::from(material.dispersion.clamp(0.0, 1.0));
    let n = match channel {
        0 => (ior - dispersion).max(1.0),
        1 => ior,
        _ => (ior + dispersion).max(1.0),
    };
    if inside { 1.0 / n } else { n }
}

/// The energy table: the directional albedo of the single-scattering GGX lobe, and its cosine average.
///
/// The table is measured, not tabulated from a paper: [`fill`] integrates our own lobe with our own
/// sampler, so the completion below is calibrated to the code it completes and the test that measures
/// a white metal's albedo cannot pass by accident. Row `r` is roughness `r / (E - 1)`, column `m` is
/// `cos θ = m / (E - 1)`.
#[derive(Debug)]
pub struct EnergyTable {
    values: [[[f32; ENERGY_STEPS]; ENERGY_STEPS]; ENERGY_ANISOTROPY_STEPS],
    average: [[f32; ENERGY_STEPS]; ENERGY_ANISOTROPY_STEPS],
}

impl EnergyTable {
    /// The table, filled on first use.
    pub fn get() -> &'static Self {
        static TABLE: OnceLock<EnergyTable> = OnceLock::new();
        TABLE.get_or_init(fill)
    }

    /// The isotropic single-scattering directional albedo at `cos` and `roughness`, interpolated.
    pub fn directional(&self, cos: f64, roughness: f64) -> f64 {
        let (r0, r1, t) = steps(roughness);
        let (m0, m1, s) = steps(cos);
        let layer = &self.values[0];
        let at = |r: usize, m: usize| f64::from(layer.get(r).and_then(|row| row.get(m)).copied().unwrap_or(0.0));
        let near = at(r0, m0) + (at(r0, m1) - at(r0, m0)) * s;
        let far = at(r1, m0) + (at(r1, m1) - at(r1, m0)) * s;
        let value = near + (far - near) * t;
        value.clamp(0.0, 1.0)
    }

    /// The cosine-weighted average of [`Self::directional`] over the hemisphere at `roughness`.
    pub fn average(&self, roughness: f64) -> f64 {
        let (r0, r1, t) = steps(roughness);
        let near = f64::from(self.average[0].get(r0).copied().unwrap_or(0.0));
        let far = f64::from(self.average[0].get(r1).copied().unwrap_or(0.0));
        (near + (far - near) * t).clamp(0.0, 1.0)
    }

    /// The directional albedo of an anisotropic lobe at `cos`, `roughness` and `anisotropy`.
    pub fn directional_in(&self, cos: f64, roughness: f64, anisotropy: f64) -> f64 {
        let (l0, l1, w) = aniso_steps(anisotropy);
        if l0 == l1 || w <= 0.0 {
            return self.directional_layer(l0, cos, roughness);
        }
        let near = self.directional_layer(l0, cos, roughness);
        let far = self.directional_layer(l1, cos, roughness);
        (near + (far - near) * w).clamp(0.0, 1.0)
    }

    /// The cosine-weighted average of [`Self::directional_in`] at `roughness` and `anisotropy`.
    pub fn average_in(&self, roughness: f64, anisotropy: f64) -> f64 {
        let (l0, l1, w) = aniso_steps(anisotropy);
        if l0 == l1 || w <= 0.0 {
            return self.average_layer(l0, roughness);
        }
        let near = self.average_layer(l0, roughness);
        let far = self.average_layer(l1, roughness);
        (near + (far - near) * w).clamp(0.0, 1.0)
    }

    fn directional_layer(&self, layer: usize, cos: f64, roughness: f64) -> f64 {
        let Some(values) = self.values.get(layer) else { return 0.0 };
        let (r0, r1, t) = steps(roughness);
        let (m0, m1, s) = steps(cos);
        let at = |r: usize, m: usize| f64::from(values.get(r).and_then(|row| row.get(m)).copied().unwrap_or(0.0));
        let near = at(r0, m0) + (at(r0, m1) - at(r0, m0)) * s;
        let far = at(r1, m0) + (at(r1, m1) - at(r1, m0)) * s;
        (near + (far - near) * t).clamp(0.0, 1.0)
    }

    fn average_layer(&self, layer: usize, roughness: f64) -> f64 {
        let Some(averages) = self.average.get(layer) else { return 0.0 };
        let (r0, r1, t) = steps(roughness);
        let near = f64::from(averages.get(r0).copied().unwrap_or(0.0));
        let far = f64::from(averages.get(r1).copied().unwrap_or(0.0));
        (near + (far - near) * t).clamp(0.0, 1.0)
    }

    /// The isotropic table's cells, row-major by roughness, which is the layout the device reads.
    pub fn values(&self) -> &[[f32; ENERGY_STEPS]; ENERGY_STEPS] {
        &self.values[0]
    }

    /// The isotropic per-roughness averages in the same row order.
    pub fn averages(&self) -> &[f32; ENERGY_STEPS] {
        &self.average[0]
    }

    /// The cells of anisotropy layer `layer` (`0..ENERGY_ANISOTROPY_STEPS`).
    pub fn layer_values(&self, layer: usize) -> &[[f32; ENERGY_STEPS]; ENERGY_STEPS] {
        self.values.get(layer).unwrap_or(&self.values[0])
    }

    /// The averages of anisotropy layer `layer`.
    pub fn layer_averages(&self, layer: usize) -> &[f32; ENERGY_STEPS] {
        self.average.get(layer).unwrap_or(&self.average[0])
    }
}

/// The two anisotropy table layers around `anisotropy` in `0..=1` and the weight between them.
fn aniso_steps(anisotropy: f64) -> (usize, usize, f64) {
    let last = ENERGY_ANISOTROPY_STEPS - 1;
    let scaled = anisotropy.clamp(0.0, 1.0) * last as f64;
    let index = scaled.floor().clamp(0.0, last as f64) as usize;
    let next = (index + 1).min(last);
    (index, next, scaled - index as f64)
}

/// The two table indices around `value` in `0..=1` and the weight between them.
fn steps(value: f64) -> (usize, usize, f64) {
    let last = ENERGY_STEPS - 1;
    let scaled = value.clamp(0.0, 1.0) * last as f64;
    let index = scaled.floor().clamp(0.0, last as f64) as usize;
    let next = (index + 1).min(last);
    (index, next, scaled - index as f64)
}

/// Measures the energy table from the lobe itself, one layer per anisotropy step.
fn fill() -> EnergyTable {
    let last = (ENERGY_STEPS - 1) as f64;
    let mut values = [[[0.0f32; ENERGY_STEPS]; ENERGY_STEPS]; ENERGY_ANISOTROPY_STEPS];
    let mut average = [[0.0f32; ENERGY_STEPS]; ENERGY_ANISOTROPY_STEPS];
    for layer in 0..ENERGY_ANISOTROPY_STEPS {
        let anisotropy = layer as f64 / (ENERGY_ANISOTROPY_STEPS - 1) as f64;
        for (row, cells) in values[layer].iter_mut().enumerate() {
            let roughness = row as f64 / last;
            let alpha = (roughness * roughness).max(MIN_ROUGHNESS);
            let (alpha_t, alpha_b) = anisotropic_alphas(alpha, anisotropy);
            for (column, cell) in cells.iter_mut().enumerate() {
                // The cells sit on the ends of the axis, not between them, so the lookup interpolates
                // between two measured values and never between two half-cells.
                let cos = column as f64 / last;
                *cell = if layer == 0 {
                    single_scatter_albedo(cos, alpha)
                } else {
                    single_scatter_albedo_anisotropic(cos, alpha_t, alpha_b)
                };
            }
        }
        for (row, slot) in average[layer].iter_mut().enumerate() {
            // The cosine average `2 ∫ E(mu) mu dmu`, by the trapezoid rule over the row's own samples.
            let mut total = 0.0;
            let dmu = 1.0 / last;
            for (column, cell) in values[layer][row].iter().enumerate() {
                let mu = column as f64 / last;
                let trapezoid = if column == 0 || column == ENERGY_STEPS - 1 { 0.5 } else { 1.0 };
                total += f64::from(*cell) * 2.0 * mu * dmu * trapezoid;
            }
            *slot = total.clamp(0.0, 1.0) as f32;
        }
    }
    EnergyTable { values, average }
}

/// The directional albedo of the single-scattering GGX lobe at `cos` for one `alpha`.
///
/// It is the mean of the visible-normal sampling weight with a reflectance of one, which is exactly
/// what the completion term has to give back.
fn single_scatter_albedo(cos: f64, alpha: f64) -> f32 {
    let sin = (1.0 - cos * cos).max(0.0).sqrt();
    let wo = DVec3::new(sin, 0.0, cos);
    let seed = crate::sampler::hash((cos * 1.0e4) as u32 ^ crate::sampler::hash((alpha * 1.0e4) as u32));
    let mut total = 0.0;
    for index in 0..ENERGY_SAMPLES {
        let u = crate::sampler::sample_2d(0, index, seed);
        let Some(h) = sample_visible_normal_heitz(wo, alpha, DVec2::new(f64::from(u[0]), f64::from(u[1]))) else {
            continue;
        };
        let dot = wo.dot(h);
        if dot <= 0.0 {
            continue;
        }
        let wi = h * (2.0 * dot) - wo;
        if wi.z <= 0.0 {
            continue;
        }
        // `f |cos| / pdf` with the reflectance at one is `G2 / G1`, which is the energy the lobe keeps.
        total += masking(wo.z, wi.z, alpha) * (1.0 + lambda(wo.z, alpha));
    }
    (total / f64::from(ENERGY_SAMPLES)) as f32
}

/// The same directional albedo for an anisotropic GGX lobe with its axis along local X.
fn single_scatter_albedo_anisotropic(cos: f64, alpha_t: f64, alpha_b: f64) -> f32 {
    let sin = (1.0 - cos * cos).max(0.0).sqrt();
    let wo = DVec3::new(sin, 0.0, cos);
    let seed =
        crate::sampler::hash((cos * 1.0e4) as u32 ^ crate::sampler::hash((alpha_t * 1.0e4 + alpha_b * 1.0e3) as u32));
    let mut total = 0.0;
    for index in 0..ENERGY_SAMPLES {
        let u = crate::sampler::sample_2d(0, index, seed);
        let Some(h) = sample_visible_normal_heitz_anisotropic(
            wo,
            [1.0, 0.0],
            alpha_t,
            alpha_b,
            DVec2::new(f64::from(u[0]), f64::from(u[1])),
        ) else {
            continue;
        };
        let dot = wo.dot(h);
        if dot <= 0.0 {
            continue;
        }
        let wi = h * (2.0 * dot) - wo;
        if wi.z <= 0.0 {
            continue;
        }
        total += anisotropic_keep(wo, wi, [1.0, 0.0], alpha_t, alpha_b);
    }
    (total / f64::from(ENERGY_SAMPLES)) as f32
}

/// The multiple-scattering colour factor of a conductor with normal reflectance `f0`.
///
/// Kulla and Conty's colour term, with the average Fresnel Turquin reports; the value is the fraction
/// of the lost energy that one more scattering event returns, which is why it approaches one for a
/// white metal and the dielectric reflectance for a dark one.
pub fn multiple_scatter_colour(f0: DVec3, average_albedo: f64) -> DVec3 {
    let f_avg = (f0 * 20.0 + DVec3::ONE) / 21.0;
    let mut colour = DVec3::ZERO;
    for axis in 0..3 {
        let f = f_avg[axis];
        let denominator = 1.0 - f * (1.0 - average_albedo);
        colour[axis] = if denominator.abs() > 1.0e-6 { f * f * average_albedo / denominator } else { 0.0 };
    }
    colour
}

/// The multiple-scattering lobe's value at `(wo, wi)`, already coloured.
fn multiple_scatter_eval(
    f0: DVec3,
    cos_o: f64,
    cos_i: f64,
    table: &EnergyTable,
    roughness: f64,
    anisotropy: f64,
) -> DVec3 {
    let average = table.average_in(roughness, anisotropy);
    if average >= 1.0 - 1.0e-6 {
        return DVec3::ZERO;
    }
    let lost = (1.0 - table.directional_in(cos_o, roughness, anisotropy))
        * (1.0 - table.directional_in(cos_i, roughness, anisotropy));
    if lost <= 0.0 {
        return DVec3::ZERO;
    }
    let colour = multiple_scatter_colour(f0, average);
    colour * (lost / (PI * (1.0 - average)))
}

/// The probability a metal samples its multiple-scattering lobe with.
///
/// The draw is split by *energy*, not by colour: the completion carries what the single-scattering
/// lobe lost, which at roughness 1 is about a third, and a lobe is worth drawing in proportion to what
/// it can bring. Drawing the completion nine times out of ten instead — which is what the colour term
/// alone would say for a white metal — spends the samples on the smaller lobe and turns the rare
/// specular draw into a firefly.
fn multiple_scatter_probability(f0: DVec3, roughness: f64, anisotropy: f64, table: &EnergyTable) -> f64 {
    let average = table.average_in(roughness, anisotropy);
    let colour = multiple_scatter_colour(f0, average);
    let lost = luminance(colour) * (1.0 - average).max(0.0);
    let kept = luminance(f0) * average;
    let total = lost + kept;
    if !total.is_finite() || total <= 0.0 {
        return 0.0;
    }
    (lost / total).clamp(0.0, 0.999)
}

/// The luminance of a linear colour, sRGB's own weights.
fn luminance(colour: DVec3) -> f64 {
    0.2126 * colour.x + 0.7152 * colour.y + 0.0722 * colour.z
}

/// The interface ratio `n_t / n_i` of a pane: the material's index on the way in, its reciprocal on the
/// way out.
///
/// The ratio is not a property of the material alone, which is why it is computed per event from the
/// side the ray is travelling on: a beam leaving glass meets the interface from the dense side, and
/// that is where total internal reflection lives.
pub fn interface_ratio(material: Material, inside: bool) -> f64 {
    let ior = f64::from(material.ior.max(1.0));
    if inside { 1.0 / ior } else { ior }
}

/// The probability each lobe of one scattering event is drawn with.
///
/// A draw probability is not a reflectance: it decides *what* is sampled, and the estimator divides by
/// the drawn lobe's own density, which is why the weights below are `f |cos| / pdf` of one lobe and
/// never of the sum. The probabilities of one event add up to one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Probabilities {
    /// The diffuse lobe of a board.
    pub diffuse: f64,
    /// The bounded-diffusion subsurface lobe of a board (Y34).
    pub subsurface: f64,
    /// The microfacet reflection of a conductor.
    pub specular: f64,
    /// The multiple-scattering completion of a conductor.
    pub completion: f64,
    /// The dielectric specular lobe of an opaque base.
    pub dielectric: f64,
    /// The sheen lobe of a base.
    pub sheen: f64,
    /// The clear layer's own reflection.
    pub coat: f64,
    /// A pane's transmitted beam, below the surface: a smooth delta at zero roughness and a microfacet
    /// lobe above it, so the split is always the interface's one Fresnel.
    pub transmitted: f64,
}

/// The draw probabilities of a surface under `wo`.
pub fn probabilities(material: Material, wo: DVec3, inside: bool) -> Probabilities {
    let material = material.sanitised();
    if material.is_pane() {
        // A pane is its own interface and is never a coat (ADR 0243): what is not reflected is crossed.
        let reflectance = fresnel_dielectric(wo.z, interface_ratio(material, inside));
        return Probabilities {
            diffuse: 0.0,
            subsurface: 0.0,
            specular: reflectance,
            completion: 0.0,
            dielectric: 0.0,
            sheen: 0.0,
            coat: 0.0,
            transmitted: 1.0 - reflectance,
        };
    }
    let metal = f64::from(material.metallic);
    let multiple = if metal > 0.0 {
        let f0 = DVec3::from_array(material.albedo.map(f64::from));
        multiple_scatter_probability(
            f0,
            f64::from(material.roughness),
            f64::from(material.anisotropy),
            EnergyTable::get(),
        )
    } else {
        0.0
    };
    // The coat takes the share of the draws its own reflectance names and leaves the base the rest,
    // which is the very transmittance the base's lobe is scaled by (ADR 0243). A weight of zero
    // multiplies to a zero here, so the base keeps the share it always had.
    let coat = material.coat.reflectance(wo.z);
    let base = 1.0 - coat;
    let nonmetal = (1.0 - metal) * base;
    let spec_share = material.dielectric_specular();
    let after_spec = 1.0 - spec_share;
    let sheen = material.sheen_share().min(1.0);
    let diffuse_share = nonmetal * after_spec * (1.0 - sheen);
    let subsurface = diffuse_share * f64::from(material.subsurface);
    Probabilities {
        diffuse: diffuse_share - subsurface,
        subsurface,
        specular: metal * (1.0 - multiple) * base,
        completion: metal * multiple * base,
        dielectric: nonmetal * spec_share,
        sheen: nonmetal * after_spec * sheen,
        coat,
        transmitted: 0.0,
    }
}

/// The value of the surface's continuous lobes at `(wo, wi)`, without the cosine.
///
/// Only the lobes above the surface are here: a light sample is a direction towards an emitter, and an
/// emitter below the surface is a lamp the beam reaches and not one a shadow ray finds. A pane's
/// transmitted lobe lives below, and [`sample`] carries its weight.
pub fn eval(material: Material, wo: DVec3, wi: DVec3, inside: bool) -> DVec3 {
    let material = material.sanitised();
    if wo.z <= 0.0 || wi.z <= 0.0 || !wo.is_finite() || !wi.is_finite() {
        return DVec3::ZERO;
    }
    let alpha = material.alpha();
    if material.is_pane() {
        if material.dispersion > 0.0 {
            let reflectance = fresnel_dielectric_rgb;
            return ggx_eval(wo, wi, alpha, |cos| reflectance(cos, material, inside));
        }
        let ratio = interface_ratio(material, inside);
        return ggx_eval(wo, wi, alpha, |cos| DVec3::splat(fresnel_dielectric(cos, ratio)));
    }
    let metal = f64::from(material.metallic);
    let f0 = DVec3::from_array(material.albedo.map(f64::from));
    // The base is seen through the coat, so every base term carries the layer's transmittance.
    let transmittance = material.transmittance(wo.z);
    let nonmetal = (1.0 - metal) * transmittance;
    let spec_share = material.dielectric_specular();
    let after_spec = 1.0 - spec_share;
    let sheen = material.sheen_share().min(1.0);
    let mut total = DVec3::ZERO;
    if metal > 0.0 {
        if material.anisotropy > 0.0 {
            let (alpha_t, alpha_b) = material.alpha_pair();
            total += ggx_eval_anisotropic(wo, wi, material.axis, alpha_t, alpha_b, |cos| fresnel_schlick(cos, f0))
                * (metal * transmittance);
        } else {
            total += ggx_eval(wo, wi, alpha, |cos| fresnel_schlick(cos, f0)) * (metal * transmittance);
        }
        total += multiple_scatter_eval(
            f0,
            wo.z,
            wi.z,
            EnergyTable::get(),
            f64::from(material.roughness),
            f64::from(material.anisotropy),
        ) * (metal * transmittance);
    }
    if metal < 1.0 {
        let scatter_share = f64::from(material.subsurface).clamp(0.0, 1.0);
        let diffuse_share = nonmetal * after_spec * (1.0 - sheen);
        if scatter_share <= 0.0 {
            total += f0 * (diffuse_share / PI);
        } else {
            total += f0 * (diffuse_share * (1.0 - scatter_share) / PI);
            let subsurface = subsurface_reflectance(
                f0,
                DVec3::from_array(material.absorption.map(f64::from)),
                f64::from(material.subsurface_radius),
            );
            total += subsurface * (diffuse_share * scatter_share / PI);
        }
        if spec_share > 0.0 {
            let ior = f64::from(material.ior.max(1.0));
            let specular = f64::from(material.specular);
            total += ggx_eval(wo, wi, alpha, |cos| DVec3::splat(fresnel_dielectric(cos, ior) * specular)) * nonmetal;
        }
        if sheen > 0.0 {
            let tint = DVec3::from_array(material.sheen_tint.map(f64::from));
            let g = material.sheen_weight(wo.z) * material.sheen_weight(wi.z);
            total += tint * (sheen * g * nonmetal / PI);
        }
    }
    // The coat's own reflection, at its own width and with one Fresnel for the whole event — the
    // same number the transmittance above took out, so what the layer reflects and what it passes is
    // one split of the beam (ADR 0243). A weight of zero draws nothing here, which is what keeps a
    // bare surface the picture it was.
    if material.coat.weight > 0.0 {
        let coat = material.coat;
        let reflectance = coat.reflectance_rgb(wo.z);
        if coat.anisotropy > 0.0 {
            let (alpha_t, alpha_b) = material.coat_alpha_pair();
            total += ggx_eval_anisotropic(wo, wi, material.axis, alpha_t, alpha_b, |_| reflectance);
        } else {
            total += ggx_eval(wo, wi, coat.alpha(), |_| reflectance);
        }
    }
    total
}

/// The surface's above-plane response split into its diffuse part (Lambertian and subsurface) and
/// its specular/glossy part (metal, dielectric specular, sheen and coat), for lights that carry
/// Blender-like diffuse and specular factors (`Y99`).
pub fn eval_parts(material: Material, wo: DVec3, wi: DVec3, inside: bool) -> (DVec3, DVec3) {
    let material = material.sanitised();
    if wo.z <= 0.0 || wi.z <= 0.0 || !wo.is_finite() || !wi.is_finite() {
        return (DVec3::ZERO, DVec3::ZERO);
    }
    let alpha = material.alpha();
    if material.is_pane() {
        let value = if material.dispersion > 0.0 {
            let reflectance = fresnel_dielectric_rgb;
            ggx_eval(wo, wi, alpha, |cos| reflectance(cos, material, inside))
        } else {
            let ratio = interface_ratio(material, inside);
            ggx_eval(wo, wi, alpha, |cos| DVec3::splat(fresnel_dielectric(cos, ratio)))
        };
        return (DVec3::ZERO, value);
    }
    let metal = f64::from(material.metallic);
    let f0 = DVec3::from_array(material.albedo.map(f64::from));
    let transmittance = material.transmittance(wo.z);
    let nonmetal = (1.0 - metal) * transmittance;
    let spec_share = material.dielectric_specular();
    let after_spec = 1.0 - spec_share;
    let sheen = material.sheen_share().min(1.0);
    let mut diffuse = DVec3::ZERO;
    let mut specular = DVec3::ZERO;
    if metal > 0.0 {
        if material.anisotropy > 0.0 {
            let (alpha_t, alpha_b) = material.alpha_pair();
            specular += ggx_eval_anisotropic(wo, wi, material.axis, alpha_t, alpha_b, |cos| fresnel_schlick(cos, f0))
                * (metal * transmittance);
        } else {
            specular += ggx_eval(wo, wi, alpha, |cos| fresnel_schlick(cos, f0)) * (metal * transmittance);
        }
        specular += multiple_scatter_eval(
            f0,
            wo.z,
            wi.z,
            EnergyTable::get(),
            f64::from(material.roughness),
            f64::from(material.anisotropy),
        ) * (metal * transmittance);
    }
    if metal < 1.0 {
        let scatter_share = f64::from(material.subsurface).clamp(0.0, 1.0);
        let diffuse_share = nonmetal * after_spec * (1.0 - sheen);
        if scatter_share <= 0.0 {
            diffuse += f0 * (diffuse_share / PI);
        } else {
            diffuse += f0 * (diffuse_share * (1.0 - scatter_share) / PI);
            let subsurface = subsurface_reflectance(
                f0,
                DVec3::from_array(material.absorption.map(f64::from)),
                f64::from(material.subsurface_radius),
            );
            diffuse += subsurface * (diffuse_share * scatter_share / PI);
        }
        if spec_share > 0.0 {
            let ior = f64::from(material.ior.max(1.0));
            let specular_level = f64::from(material.specular);
            specular +=
                ggx_eval(wo, wi, alpha, |cos| DVec3::splat(fresnel_dielectric(cos, ior) * specular_level * nonmetal));
        }
        if sheen > 0.0 {
            let tint = DVec3::from_array(material.sheen_tint.map(f64::from));
            let g = material.sheen_weight(wo.z) * material.sheen_weight(wi.z);
            specular += tint * (sheen * g * nonmetal / PI);
        }
    }
    if material.coat.weight > 0.0 {
        let coat = material.coat;
        let reflectance = coat.reflectance_rgb(wo.z);
        if coat.anisotropy > 0.0 {
            let (alpha_t, alpha_b) = material.coat_alpha_pair();
            specular += ggx_eval_anisotropic(wo, wi, material.axis, alpha_t, alpha_b, |_| reflectance);
        } else {
            specular += ggx_eval(wo, wi, coat.alpha(), |_| reflectance);
        }
    }
    (diffuse, specular)
}

/// The surface response with one light's diffuse and specular factors applied (`Y99`). A neutral
/// pair answers [`eval`] directly so the legacy arithmetic is byte-identical.
pub fn eval_factored(
    material: Material,
    wo: DVec3,
    wi: DVec3,
    inside: bool,
    diffuse_factor: f64,
    specular_factor: f64,
) -> DVec3 {
    if diffuse_factor == 1.0 && specular_factor == 1.0 {
        return eval(material, wo, wi, inside);
    }
    let (diffuse, specular) = eval_parts(material, wo, wi, inside);
    diffuse * diffuse_factor.clamp(0.0, 1.0) + specular * specular_factor.clamp(0.0, 1.0)
}

/// The mixture density of the surface's continuous lobes at `(wo, wi)`.
///
/// A light sample is weighted by this density, and a light sample that would have to divide by a delta
/// lobe's zero gets nothing to weight against: a clear pane's transmitted beam is simply not part of
/// the sum. A frosted pane's lobe is below the surface and so is not a light sample's direction either;
/// the density of the direction [`sample`] draws is what [`Scatter::pdf`] carries.
pub fn pdf(material: Material, wo: DVec3, wi: DVec3, inside: bool) -> f64 {
    let material = material.sanitised();
    if wo.z <= 0.0 || wi.z <= 0.0 || !wo.is_finite() || !wi.is_finite() {
        return 0.0;
    }
    let probabilities = probabilities(material, wo, inside);
    let alpha = material.alpha();
    if material.is_pane() {
        let density = probabilities.specular * ggx_pdf_heitz(wo, wi, alpha);
        return if density.is_finite() { density.max(0.0) } else { 0.0 };
    }
    let cosine =
        (probabilities.diffuse + probabilities.subsurface + probabilities.completion + probabilities.sheen) * wi.z / PI;
    // The dielectric lobe shares the base's roughness; the metal and the coat have their own axis and
    // width when anisotropy is on, and keep the isotropic arithmetic bit for bit when it is zero.
    let metal_pdf = if material.metallic > 0.0 && material.anisotropy > 0.0 {
        let (alpha_t, alpha_b) = material.alpha_pair();
        probabilities.specular * ggx_pdf_anisotropic(wo, wi, material.axis, alpha_t, alpha_b)
            + probabilities.dielectric * ggx_pdf(wo, wi, alpha)
    } else {
        (probabilities.specular + probabilities.dielectric) * ggx_pdf(wo, wi, alpha)
    };
    let coat_pdf = if material.coat.anisotropy > 0.0 {
        let (alpha_t, alpha_b) = material.coat_alpha_pair();
        probabilities.coat * ggx_pdf_anisotropic(wo, wi, material.axis, alpha_t, alpha_b)
    } else {
        probabilities.coat * ggx_pdf(wo, wi, material.coat.alpha())
    };
    let density = metal_pdf + coat_pdf + cosine;
    if density.is_finite() { density.max(0.0) } else { 0.0 }
}

/// The cosine-weighted distribution, which is the diffuse lobe's own sampler and the completion's.
fn sample_cosine(u: DVec2) -> Option<DVec3> {
    let radius = u.x.sqrt();
    let phi = 2.0 * PI * u.y;
    let direction = DVec3::new(radius * phi.cos(), radius * phi.sin(), (1.0 - u.x).max(0.0).sqrt());
    direction.try_normalize()
}

/// The dispersed pane's sample: one of the three channels chosen uniformly inside its lobe.
///
/// The returned weight carries only that channel (the strategy's channel probability of one third
/// cancels the factor three), and its density is the lobe's conditional density for that channel so
/// the light sample's MIS weight continues to balance one path.
fn sample_pane_dispersed(material: Material, wo: DVec3, u: DVec2, pick: f64, inside: bool) -> Option<Scatter> {
    let alpha = material.alpha();
    let probabilities = probabilities(material, wo, inside);
    let reflected = pick < probabilities.specular;
    let fixed = material.channel < 3;
    let channel = if fixed {
        usize::from(material.channel)
    } else {
        let relative = if reflected {
            pick / probabilities.specular.max(1.0e-9)
        } else {
            (pick - probabilities.specular) / probabilities.transmitted.max(1.0e-9)
        };
        ((relative * 3.0).floor().clamp(0.0, 2.0)) as usize
    };
    let factor = if fixed { 1.0 } else { 3.0 };
    let unit = |value: f64| match channel {
        0 => DVec3::new(value, 0.0, 0.0),
        1 => DVec3::new(0.0, value, 0.0),
        _ => DVec3::new(0.0, 0.0, value),
    };
    let ratio = interface_ratio_channel(material, inside, channel);
    if reflected {
        let h = sample_visible_normal_heitz(wo, alpha, u)?;
        let dot = wo.dot(h);
        if dot <= 0.0 {
            return None;
        }
        let wi = h * (2.0 * dot) - wo;
        if wi.z <= 0.0 {
            return None;
        }
        let reflectance = fresnel_dielectric(dot.clamp(0.0, 1.0), ratio);
        let keep = masking(wo.z, wi.z, alpha) * (1.0 + lambda(wo.z, alpha));
        let weight = unit(factor * reflectance * keep / probabilities.specular.max(1.0e-9));
        let pdf = probabilities.specular * ggx_pdf_heitz(wo, wi, alpha);
        return Some(Scatter { direction: wi, weight, pdf, transmitted: false, channel: channel as u8 });
    }
    let transmission = f64::from(material.transmission);
    if material.roughness <= 0.0 {
        let wi = refract(wo, ratio)?;
        let weight = unit(factor * transmission * ratio * ratio);
        let pdf = probabilities.transmitted.max(1.0e-9);
        return Some(Scatter { direction: wi, weight, pdf, transmitted: true, channel: channel as u8 });
    }
    let h = sample_visible_normal_heitz(wo, alpha, u)?;
    let cos_h = wo.dot(h);
    if cos_h <= 0.0 {
        return None;
    }
    let wi = refract_about(wo, h, ratio)?;
    if wi.z >= 0.0 {
        return None;
    }
    let crossing = 1.0 - fresnel_dielectric(cos_h.clamp(0.0, 1.0), ratio);
    let keep = masking(wo.z, wi.z, alpha) * (1.0 + lambda(wo.z, alpha));
    let weight = unit(factor * transmission * crossing * ratio * ratio * keep / probabilities.transmitted.max(1.0e-9));
    let pdf = probabilities.transmitted * transmission_pdf(wo, wi, alpha, ratio);
    Some(Scatter { direction: wi, weight, pdf, transmitted: true, channel: channel as u8 })
}

/// Draws one scattering direction for `wo`, or `None` when the draw is impossible.
///
/// `u` is the pair the microfacet or the cosine lobe is drawn with, `pick` the number that decides
/// which lobe is drawn — one uniform number in `[0, 1)` per event, which is why the estimator spends
/// three numbers a bounce and not two — and `inside` says whether the beam travels inside the glass of
/// a pane.
pub fn sample(material: Material, wo: DVec3, u: DVec2, pick: f64, inside: bool) -> Option<Scatter> {
    let material = material.sanitised();
    if wo.z <= 0.0 || !wo.is_finite() || !(0.0..1.0).contains(&pick) || !u.is_finite() {
        return None;
    }
    let alpha = material.alpha();
    let probabilities = probabilities(material, wo, inside);
    let f0 = DVec3::from_array(material.albedo.map(f64::from));
    let channel = material.channel;
    if material.is_pane() {
        if material.dispersion > 0.0 {
            return sample_pane_dispersed(material, wo, u, pick, inside);
        }
        let ratio = interface_ratio(material, inside);
        if pick < probabilities.specular {
            let h = sample_visible_normal_heitz(wo, alpha, u)?;
            let dot = wo.dot(h);
            if dot <= 0.0 {
                return None;
            }
            let wi = h * (2.0 * dot) - wo;
            if wi.z <= 0.0 {
                return None;
            }
            // `f |cos| / pdf` of one dielectric reflection: `F(h) G2 / (G1 P_r)`.
            let reflectance = fresnel_dielectric(dot.clamp(0.0, 1.0), ratio);
            let keep = masking(wo.z, wi.z, alpha) * (1.0 + lambda(wo.z, alpha));
            let weight = DVec3::splat(reflectance * keep / probabilities.specular.max(1.0e-9));
            let pdf = probabilities.specular * ggx_pdf_heitz(wo, wi, alpha);
            return Some(Scatter { direction: wi, weight, pdf, transmitted: false, channel });
        }
        // A clear pane is the smooth interface it always was: a roughness of zero draws no normal, so
        // the picture is yesterday's, sample for sample (ADR 0243 keeps a pane off the coat's path).
        let transmission = f64::from(material.transmission);
        if material.roughness <= 0.0 {
            let wi = refract(wo, ratio)?;
            // Radiance changes by `eta^2` across an interface; the two crossings of a pane are one
            // factor of one, so a window carries the room and does not light it.
            let weight = DVec3::splat(transmission * ratio * ratio);
            let pdf = probabilities.transmitted.max(1.0e-9);
            return Some(Scatter { direction: wi, weight, pdf, transmitted: true, channel });
        }
        // A frosted pane meets the same visible normal the reflection lobe draws and refracts about it
        // (Walter et al. 2007, §4). The event is still split by the one Fresnel the material's own
        // angle gives, so the weight carries the face's Fresnel over that split's — `(1 - F(h))` over
        // `(1 - F(wo.z))` — and the microfacet's own `G2 / G1`; the Jacobian of the refraction cancels
        // against the density the normal is drawn with, leaving the `eta²` radiance gain a clear pane
        // has. A microfacet past the critical angle crosses nothing and the draw is dropped, which is
        // total internal reflection at a surface the macro angle does not see.
        let h = sample_visible_normal_heitz(wo, alpha, u)?;
        let cos_h = wo.dot(h);
        if cos_h <= 0.0 {
            return None;
        }
        let wi = refract_about(wo, h, ratio)?;
        if wi.z >= 0.0 {
            return None;
        }
        let crossing = 1.0 - fresnel_dielectric(cos_h.clamp(0.0, 1.0), ratio);
        let keep = masking(wo.z, wi.z, alpha) * (1.0 + lambda(wo.z, alpha));
        let share = probabilities.transmitted.max(1.0e-9);
        let weight = DVec3::splat(transmission * crossing * ratio * ratio * keep / share);
        let pdf = probabilities.transmitted * transmission_pdf(wo, wi, alpha, ratio);
        return Some(Scatter { direction: wi, weight, pdf, transmitted: true, channel });
    }
    let metal = f64::from(material.metallic);
    // The shares the base lobes are drawn from before the coat takes its own, which are the divisors
    // the weights are taken with: the transmittance scales a lobe's value and its draw probability
    // alike, so it cancels out of `f |cos| / pdf` and only decides how often the lobe is drawn.
    let multiple = if metal > 0.0 {
        multiple_scatter_probability(
            f0,
            f64::from(material.roughness),
            f64::from(material.anisotropy),
            EnergyTable::get(),
        )
    } else {
        0.0
    };
    let after_spec = (1.0 - material.dielectric_specular()).max(1.0e-9);
    if pick < probabilities.diffuse {
        let wi = sample_cosine(u)?;
        // `f |cos| / pdf` of the diffuse lobe is its albedo, whatever the draw probability was.
        let albedo = f0 * (1.0 - metal);
        let pdf = probabilities.diffuse * wi.z / PI;
        return Some(Scatter { direction: wi, weight: albedo, pdf, transmitted: false, channel });
    }
    let after_diffuse = probabilities.diffuse + probabilities.subsurface;
    if probabilities.subsurface > 0.0 && pick < after_diffuse {
        let wi = sample_cosine(u)?;
        let reflectance = subsurface_reflectance(
            f0,
            DVec3::from_array(material.absorption.map(f64::from)),
            f64::from(material.subsurface_radius),
        );
        let pdf = probabilities.subsurface * wi.z / PI;
        return Some(Scatter { direction: wi, weight: reflectance, pdf, transmitted: false, channel });
    }
    if pick < after_diffuse + probabilities.completion {
        let wi = sample_cosine(u)?;
        let value = multiple_scatter_eval(
            f0,
            wo.z,
            wi.z,
            EnergyTable::get(),
            f64::from(material.roughness),
            f64::from(material.anisotropy),
        );
        let pdf = probabilities.completion * wi.z / PI;
        let share = metal * multiple;
        let weight = value * (PI / share.max(1.0e-9));
        return Some(Scatter { direction: wi, weight, pdf, transmitted: false, channel });
    }
    if pick < after_diffuse + probabilities.completion + probabilities.sheen {
        let wi = sample_cosine(u)?;
        let tint = DVec3::from_array(material.sheen_tint.map(f64::from));
        let g = material.sheen_weight(wo.z) * material.sheen_weight(wi.z);
        let weight = tint * (g / after_spec);
        let pdf = probabilities.sheen * wi.z / PI;
        return Some(Scatter { direction: wi, weight, pdf, transmitted: false, channel });
    }
    if pick < after_diffuse + probabilities.completion + probabilities.sheen + probabilities.dielectric {
        let (h, bounded) = sample_bounded_vndf(wo, alpha, alpha, u)?;
        let dot = wo.dot(h);
        if dot <= 0.0 {
            return None;
        }
        let wi = h * (2.0 * dot) - wo;
        if wi.z <= 0.0 {
            return None;
        }
        let ior = f64::from(material.ior.max(1.0));
        let fresnel = fresnel_dielectric(dot.clamp(0.0, 1.0), ior) * f64::from(material.specular);
        let keep = masking(wo.z, wi.z, alpha) * (1.0 + lambda(wo.z, alpha));
        let share = material.dielectric_specular();
        let weight = DVec3::splat(fresnel * keep * bounded / share.max(1.0e-9));
        let pdf = probabilities.dielectric * ggx_pdf(wo, wi, alpha);
        return Some(Scatter { direction: wi, weight, pdf, transmitted: false, channel });
    }
    let base = metal * (1.0 - multiple);
    let coat_turn = after_diffuse
        + probabilities.completion
        + probabilities.sheen
        + probabilities.dielectric
        + probabilities.specular;
    if probabilities.coat > 0.0 && pick >= coat_turn {
        // The layer's own reflection, at its own width: the same visible-normal draw and the same
        // masking the conductor uses, weighted by the layer's Fresnel and the share it covers.
        let coat = material.coat;
        let (h, axis, bounded) = if coat.anisotropy > 0.0 {
            let (alpha_t, alpha_b) = material.coat_alpha_pair();
            let (h, bounded) = sample_bounded_visible_normal_anisotropic(wo, material.axis, alpha_t, alpha_b, u)?;
            (h, Some((alpha_t, alpha_b)), bounded)
        } else {
            let coat_alpha = coat.alpha();
            let (h, bounded) = sample_bounded_vndf(wo, coat_alpha, coat_alpha, u)?;
            (h, None, bounded)
        };
        let dot = wo.dot(h);
        if dot <= 0.0 {
            return None;
        }
        let wi = h * (2.0 * dot) - wo;
        if wi.z <= 0.0 {
            return None;
        }
        let (keep, pdf) = match axis {
            Some((alpha_t, alpha_b)) => (
                anisotropic_keep(wo, wi, material.axis, alpha_t, alpha_b),
                probabilities.coat * ggx_pdf_anisotropic(wo, wi, material.axis, alpha_t, alpha_b),
            ),
            None => {
                let coat_alpha = coat.alpha();
                (
                    masking(wo.z, wi.z, coat_alpha) * (1.0 + lambda(wo.z, coat_alpha)),
                    probabilities.coat * ggx_pdf(wo, wi, coat_alpha),
                )
            }
        };
        // One Fresnel for the whole event, which is the share the draw was taken with, so the weight
        // is the microfacet's own `G2 / G1` and a lacquer draws no fireflies.
        let weight = coat.reflectance_rgb(wo.z) * (keep * bounded / probabilities.coat.max(1.0e-9));
        return Some(Scatter { direction: wi, weight, pdf, transmitted: false, channel });
    }
    if material.anisotropy > 0.0 {
        let (alpha_t, alpha_b) = material.alpha_pair();
        let (h, bounded) = sample_bounded_visible_normal_anisotropic(wo, material.axis, alpha_t, alpha_b, u)?;
        let dot = wo.dot(h);
        if dot <= 0.0 {
            return None;
        }
        let wi = h * (2.0 * dot) - wo;
        if wi.z <= 0.0 {
            return None;
        }
        let fresnel = fresnel_schlick(dot.clamp(0.0, 1.0), f0);
        let keep = anisotropic_keep(wo, wi, material.axis, alpha_t, alpha_b);
        let weight = fresnel * (keep * bounded * metal / base.max(1.0e-9));
        let pdf = probabilities.specular * ggx_pdf_anisotropic(wo, wi, material.axis, alpha_t, alpha_b);
        return Some(Scatter { direction: wi, weight, pdf, transmitted: false, channel });
    }
    let (h, bounded) = sample_bounded_vndf(wo, alpha, alpha, u)?;
    let dot = wo.dot(h);
    if dot <= 0.0 {
        return None;
    }
    let wi = h * (2.0 * dot) - wo;
    if wi.z <= 0.0 {
        return None;
    }
    // `f |cos| / pdf` of one microfacet reflection: `F(h) G2 metal / (G1 P_s)` times the bounded
    // proposal's constant density ratio.
    let fresnel = fresnel_schlick(dot.clamp(0.0, 1.0), f0);
    let keep = masking(wo.z, wi.z, alpha) * (1.0 + lambda(wo.z, alpha));
    let weight = fresnel * (keep * bounded * metal / base.max(1.0e-9));
    let pdf = probabilities.specular * ggx_pdf(wo, wi, alpha);
    Some(Scatter { direction: wi, weight, pdf, transmitted: false, channel })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    /// The mean of `f |cos| / pdf` over the hemisphere at `cos_o`, which is the directional albedo.
    fn albedo_by_sampling(material: Material, cos_o: f64) -> DVec3 {
        let sin = (1.0 - cos_o * cos_o).max(0.0).sqrt();
        let wo = DVec3::new(sin, 0.0, cos_o);
        let samples = 1u32 << 16;
        let seed = 0x51ed_2701;
        let mut total = DVec3::ZERO;
        for index in 0..samples {
            let u = crate::sampler::sample_2d(0, index, seed);
            let pick = f64::from(crate::sampler::sample_1d(2, index, seed));
            let Some(scatter) = sample(material, wo, DVec2::new(f64::from(u[0]), f64::from(u[1])), pick, false) else {
                continue;
            };
            total += scatter.weight;
        }
        total / f64::from(samples)
    }

    /// The same albedo by integrating [`eval`] over the hemisphere on a coarse but deterministic grid,
    /// which is an independent reading of the lobes: no sampler turns up in this number.
    fn albedo_by_quadrature(material: Material, cos_o: f64) -> DVec3 {
        let sin = (1.0 - cos_o * cos_o).max(0.0).sqrt();
        let wo = DVec3::new(sin, 0.0, cos_o);
        let steps = 128;
        let mut total = DVec3::ZERO;
        for i in 0..steps {
            // Cosine-weighted quadrants of the hemisphere: theta from the normal, uniform in cos.
            let cos_i = (i as f64 + 0.5) / steps as f64;
            let sin_i = (1.0 - cos_i * cos_i).max(0.0).sqrt();
            for j in 0..steps {
                let phi = 2.0 * PI * (j as f64 + 0.5) / steps as f64;
                let wi = DVec3::new(sin_i * phi.cos(), sin_i * phi.sin(), cos_i);
                total += eval(material, wo, wi, false) * (cos_i * 2.0 * PI / (steps * steps) as f64);
            }
        }
        total
    }

    #[test]
    fn bounded_vndf_removes_below_horizon_rejections_and_keeps_the_density() {
        // Y79: bounded VNDF draws only normals whose reflection stays above the horizon. On a rough
        // grazing lobe Heitz's visible-normal draw spends a large share on below-horizon
        // reflections; the bounded draw spends none, and its weight/pdf product stays finite and
        // positive on every accepted direction.
        let alpha = 1.0;
        let wo = DVec3::new((1.0f64 - 0.25f64).sqrt(), 0.0, 0.5);
        let draws = 4096u32;
        let mut heitz_valid = 0u32;
        let mut bounded_valid = 0u32;
        for index in 0..draws {
            let u = crate::sampler::sample_2d(0, index, 0xbeef_0001);
            let u = DVec2::new(f64::from(u[0]), f64::from(u[1]));
            if let Some(h) = sample_visible_normal_heitz(wo, alpha, u) {
                let dot = wo.dot(h);
                if dot > 0.0 && (h * (2.0 * dot) - wo).z > 0.0 {
                    heitz_valid += 1;
                }
            }
            let (h, ratio) = sample_bounded_vndf(wo, alpha, alpha, u).expect("a bounded draw");
            let dot = wo.dot(h);
            assert!(dot > 0.0, "a bounded normal faces away at {index}");
            let wi = h * (2.0 * dot) - wo;
            assert!(wi.z > 0.0, "a bounded reflection fell below the horizon at {index}");
            assert!(ratio > 0.0 && ratio.is_finite(), "ratio {ratio} at {index}");
            let pdf = ggx_pdf(wo, wi, alpha);
            assert!(pdf > 0.0 && pdf.is_finite(), "pdf {pdf} at {index}");
            bounded_valid += 1;
        }
        assert_eq!(bounded_valid, draws, "every bounded draw is valid");
        assert!(
            heitz_valid * 4 < draws * 3,
            "the rough grazing fixture must reject some Heitz draws ({heitz_valid}/{draws})"
        );
    }

    #[test]
    fn a_white_metal_at_full_roughness_keeps_its_energy() {
        // The clause Y2 owes: the multiple-scattering completion puts back what the single-scattering
        // lobe loses, so a white metal is 100% of white at every angle. The table's own value is
        // asserted too, so a completion that quietly does nothing cannot pass.
        let material = Material::metal([1.0, 1.0, 1.0], 1.0);
        let table = EnergyTable::get();
        let mut worst = 0.0f64;
        for cos in [0.15, 0.35, 0.6, 0.9] {
            let measured = albedo_by_sampling(material, cos);
            let value = 0.2126 * measured.x + 0.7152 * measured.y + 0.0722 * measured.z;
            worst = worst.max((value - 1.0).abs());
            let single = table.directional(cos, 1.0);
            assert!(single < 0.8, "the single-scattering lobe loses a third of its energy: {single} at cos {cos}");
        }
        assert!(worst < 0.01, "the completed metal is within one percent of white: {worst}");
    }

    #[test]
    fn a_dark_metal_returns_less_than_a_white_one_and_never_more() {
        let table = EnergyTable::get();
        let white = multiple_scatter_colour(DVec3::ONE, table.average(1.0));
        let dark = multiple_scatter_colour(DVec3::splat(0.2), table.average(1.0));
        assert!(white.x > 0.9, "a white metal returns nearly everything: {white:?}");
        assert!(dark.x < 0.2 && dark.x > 0.0, "a dark metal returns less and still some: {dark:?}");
        assert!(dark.x < white.x);
    }

    #[test]
    fn the_sampler_and_the_evaluated_lobes_agree_on_what_a_surface_returns() {
        // The one test the shader's correctness rests on: the directions [`sample`] draws, weighted the
        // way the integrator weights them, must converge to the integral of [`eval`] — which knows
        // nothing about the sampler. A lost or doubled weight shows up here, not in a picture.
        let cases = [
            ("a board", Material::diffuse([0.8, 0.6, 0.4])),
            ("a satin handle", Material::metal([0.9, 0.8, 0.3], 0.4)),
            ("a rough handle", Material::metal([0.9, 0.8, 0.3], 1.0)),
        ];
        for (name, material) in cases {
            for cos in [0.3, 0.8] {
                let sampled = albedo_by_sampling(material, cos);
                let integrated = albedo_by_quadrature(material, cos);
                let distance = (sampled - integrated).length();
                assert!(distance < 0.01, "{name} at cos {cos}: sampled {sampled:?}, integrated {integrated:?}");
            }
        }
        // A board's albedo is the number it was made of, which is the one case with a closed form.
        let board = albedo_by_sampling(Material::diffuse([0.8, 0.6, 0.4]), 0.5);
        assert!((board - DVec3::new(0.8, 0.6, 0.4)).length() < 1.0e-6, "{board:?}");
    }

    /// The directional albedo of one GGX lobe at `cos_o`, by a quadrature that resolves the lobe
    /// however narrow the gloss makes it.
    ///
    /// A grid laid out uniformly over the hemisphere misses a near-mirror lobe entirely — at 99 %
    /// gloss the layer is a tenth of a milliradian wide — so the grid is drawn in the half vector's
    /// own tangent angle, one `alpha` per step, and run out to fifty widths, where the distribution
    /// is a millionth of its peak. `dwi = 4 (wo·h) dh` and the cosine of the outgoing direction
    /// cancels, so what is integrated is `F D G2 (wo·h) / cos_o` over the half vector's hemisphere.
    fn lobe_albedo_by_quadrature(alpha: f64, cos_o: f64, reflectance: impl Fn(f64) -> f64) -> f64 {
        let sin_o = (1.0 - cos_o * cos_o).max(0.0).sqrt();
        let wo = DVec3::new(sin_o, 0.0, cos_o);
        let width = 50.0;
        let angular = 512;
        let around = 64;
        let step = width / angular as f64;
        let mut total = 0.0;
        for i in 0..angular {
            let tangent = (i as f64 + 0.5) * step * alpha;
            let theta = tangent.atan();
            // `θ = atan(alpha x)`, so `dθ = alpha dx / (1 + alpha² x²)`.
            let d_theta = alpha * step / (1.0 + tangent * tangent);
            let (sin_h, cos_h) = theta.sin_cos();
            for j in 0..around {
                let phi = 2.0 * PI * (j as f64 + 0.5) / around as f64;
                let h = DVec3::new(sin_h * phi.cos(), sin_h * phi.sin(), cos_h);
                let dot = wo.dot(h);
                if dot <= 0.0 {
                    continue;
                }
                let wi = h * (2.0 * dot) - wo;
                if wo.z <= 0.0 || wi.z <= 0.0 {
                    continue;
                }
                let value =
                    reflectance(dot.clamp(0.0, 1.0)) * distribution(cos_h, alpha) * masking(wo.z, wi.z, alpha) * dot
                        / wo.z;
                total += value * sin_h * d_theta * (2.0 * PI / around as f64);
            }
        }
        total
    }

    #[test]
    fn the_coat_returns_what_its_own_fresnel_lobe_says_it_should() {
        // The clause Y9 owes: the layer's lobe is drawn by the sampler and evaluated by [`eval`], and
        // the two readings of one integral must be the same number at every gloss and every angle.
        // A black base keeps the coat alone in the sum, so what is measured is the layer and nothing
        // else. The second reading is an independent quadrature: no sampler, no visible normals, and
        // no energy table turn up in it.
        for gloss in [99.0f32, 70.0, 20.0] {
            let coat = Coat {
                weight: 1.0,
                alpha: (1.0 - gloss / 100.0).powi(2),
                ior: Coat::IOR,
                tint: [1.0; 3],
                anisotropy: 0.0,
            };
            let alpha = coat.alpha();
            // The quadrature is the single-scattering albedo when the layer reflects everything,
            // which is the number the energy table measured: two independent readings of one lobe.
            for cos in [0.1f64, 0.5, 1.0] {
                let table = EnergyTable::get().directional(cos, alpha.sqrt());
                let full = lobe_albedo_by_quadrature(alpha, cos, |_| 1.0);
                assert!(
                    (full - table).abs() < 0.02,
                    "the quadrature reads {full:.4} and the table {table:.4} at gloss {gloss}"
                );
            }
            let base = Material::diffuse([0.0; 3]).with_coat(coat);
            for cos in [0.1f64, 0.5, 1.0] {
                let sampled = albedo_by_sampling(base, cos).x;
                let quadrature = lobe_albedo_by_quadrature(alpha, cos, |_| coat.reflectance(cos));
                // Two percent of the value: the sampler's own standard error is about half a percent
                // at this count, and the quadrature's is a tenth of one.
                assert!(
                    (sampled - quadrature).abs() < 0.02 * quadrature,
                    "gloss {gloss} at cos {cos}: sampled {sampled:.5}, quadrature {quadrature:.5}"
                );
                assert!(sampled > 0.0, "a coated surface reflects something at gloss {gloss}, cos {cos}");
            }
        }
    }

    #[test]
    fn the_lobes_of_one_coated_surface_share_the_draws_exactly_once() {
        // A probability that does not add up loses or doubles energy, and no picture says which. The
        // coat takes its share and the base keeps the rest, under every weight and every angle,
        // whether the base is a board, a handle or a pane.
        for weight in [0.0f32, 0.25, 0.5, 1.0] {
            let coat = Coat { weight, alpha: 0.25, ior: Coat::IOR, tint: [1.0; 3], anisotropy: 0.0 };
            for material in [
                Material::diffuse([0.7, 0.5, 0.3]).with_coat(coat),
                Material::metal([0.9, 0.8, 0.3], 0.6).with_coat(coat),
                Material::glass(1.5, 0.0, [0.0; 3]).with_coat(coat),
            ] {
                for cos in [0.0f64, 0.01, 0.1, 0.5, 0.9, 1.0] {
                    let wo = DVec3::new((1.0 - cos * cos).max(0.0).sqrt(), 0.0, cos);
                    let p = probabilities(material, wo, false);
                    let total = p.diffuse + p.specular + p.completion + p.dielectric + p.sheen + p.coat + p.transmitted;
                    assert!((0.0..=1.0 + 1.0e-12).contains(&total), "{material:?} at cos {cos}: {p:?}");
                    assert!((total - 1.0).abs() < 1.0e-12, "{material:?} at cos {cos} sums to {total}");
                    assert!(
                        p.diffuse >= 0.0
                            && p.specular >= 0.0
                            && p.coat >= 0.0
                            && p.completion >= 0.0
                            && p.dielectric >= 0.0
                            && p.sheen >= 0.0
                    );
                }
            }
        }
    }

    #[test]
    fn a_lacquered_white_board_neither_gains_nor_loses_light() {
        // The energy the coat takes it also returns, so a full coat over a white board is the board
        // it was, within the single scattering the layer itself loses. A model that adds a lobe
        // without taking the share out of the base is brighter than white here.
        let coat = Coat { weight: 1.0, alpha: (1.0 - 0.5f32).powi(2), ior: Coat::IOR, tint: [1.0; 3], anisotropy: 0.0 };
        let board = Material::diffuse([1.0; 3]).with_coat(coat);
        for cos in [0.1f64, 0.5, 1.0] {
            let measured = albedo_by_sampling(board, cos);
            let luminance = 0.2126 * measured.x + 0.7152 * measured.y + 0.0722 * measured.z;
            assert!(luminance <= 1.0 + 0.005, "a coated white board returns {luminance:.4} at cos {cos}");
            assert!(luminance >= 0.9, "and not less than nine tenths of it: {luminance:.4} at cos {cos}");
        }
    }

    #[test]
    fn a_coat_of_zero_weight_is_the_picture_without_the_layer() {
        // ADR 0243's promise, sample for sample: a weight of zero draws no lobe and takes no number
        // from the sampler, so a surface with such a coat is bit for bit the surface it was — even
        // when every other field of the layer is nonsense, which proves the layer is never read.
        let materials = [Material::diffuse([0.8, 0.6, 0.4]), Material::metal([0.9, 0.8, 0.3], 0.4)];
        let nonsense = [
            Coat { weight: 0.0, alpha: 0.0, ior: 0.0, tint: [1.0; 3], anisotropy: 0.0 },
            Coat { weight: -3.0, alpha: f32::NAN, ior: f32::INFINITY, tint: [1.0; 3], anisotropy: 0.0 },
            Coat { weight: 0.0, alpha: 1.0, ior: Coat::IOR, tint: [1.0; 3], anisotropy: 0.0 },
        ];
        for material in materials {
            for cos in [0.1f64, 0.5, 1.0] {
                let sin = (1.0 - cos * cos).max(0.0).sqrt();
                let wo = DVec3::new(sin, 0.0, cos);
                let plain = probabilities(material, wo, false);
                for coat in nonsense {
                    let coated = material.with_coat(coat);
                    let p = probabilities(coated, wo, false);
                    assert_eq!(p.diffuse.to_bits(), plain.diffuse.to_bits(), "{coat:?}");
                    assert_eq!(p.specular.to_bits(), plain.specular.to_bits());
                    assert_eq!(p.completion.to_bits(), plain.completion.to_bits());
                    assert_eq!(p.dielectric, plain.dielectric);
                    assert_eq!(p.sheen, plain.sheen);
                    assert_eq!(p.coat, 0.0);
                    for step in 0..16 {
                        let u = DVec2::new(0.1 + 0.05 * f64::from(step), 0.2 + 0.03 * f64::from(step));
                        let pick = f64::from(step) / 16.0;
                        let before = sample(material, wo, u, pick, false).expect("a scatter");
                        let after = sample(coated, wo, u, pick, false).expect("a scatter");
                        assert_eq!(before, after, "a zero-weight coat changed {material:?} at cos {cos}");
                    }
                    for wi in [DVec3::new(0.0, 0.0, 1.0), DVec3::new(0.4, 0.0, 0.9).normalize()] {
                        assert_eq!(eval(coated, wo, wi, false), eval(material, wo, wi, false));
                        assert_eq!(pdf(coated, wo, wi, false), pdf(material, wo, wi, false));
                    }
                }
            }
        }
    }

    #[test]
    fn the_mixture_density_is_the_density_the_sampler_draws_from() {
        // A density is the other half of a sampler: the mass the mixture puts on the directions above
        // the surface must be the fraction of draws that land there. A lobe whose density and sampler
        // disagree biases every bounce that uses it, and no picture would say so.
        let lacquer = Coat { weight: 1.0, alpha: 0.25, ior: Coat::IOR, tint: [1.0; 3], anisotropy: 0.0 };
        for material in [
            Material::diffuse([0.5; 3]),
            Material::metal([0.7, 0.6, 0.5], 0.6),
            Material::metal([0.9, 0.8, 0.3], 1.0),
            Material::diffuse([0.5; 3]).with_coat(lacquer),
            Material::metal([0.7, 0.6, 0.5], 0.6).with_coat(lacquer),
        ] {
            let wo = DVec3::new(0.3, 0.0, 1.0).normalize();
            let steps = 96;
            let mut integrated = 0.0;
            for i in 0..steps {
                let cos_i = (i as f64 + 0.5) / steps as f64;
                let sin_i = (1.0 - cos_i * cos_i).max(0.0).sqrt();
                for j in 0..steps {
                    let phi = 2.0 * PI * (j as f64 + 0.5) / steps as f64;
                    let wi = DVec3::new(sin_i * phi.cos(), sin_i * phi.sin(), cos_i);
                    integrated += pdf(material, wo, wi, false) * (2.0 * PI / (steps * steps) as f64);
                }
            }
            let mut above = 0u32;
            let draws = 1u32 << 14;
            for index in 0..draws {
                let u = crate::sampler::sample_2d(0, index, 3);
                let pick = f64::from(crate::sampler::sample_1d(2, index, 3));
                if let Some(scatter) = sample(material, wo, DVec2::new(f64::from(u[0]), f64::from(u[1])), pick, false)
                    && scatter.direction.z > 0.0
                {
                    above += 1;
                }
            }
            let measured = f64::from(above) / f64::from(draws);
            assert!((integrated - measured).abs() < 0.01, "{material:?}: density {integrated}, draws {measured}");
        }
    }

    #[test]
    fn a_glass_pane_refracts_by_snells_law_and_reflects_what_fresnel_says() {
        let glass = Material::glass(1.5, 0.0, [0.0; 3]);
        let wo = DVec3::new(0.6, 0.0, 0.8);
        let reflectance = fresnel_dielectric(0.8, 1.5);
        let reflected = sample(glass, wo, DVec2::new(0.5, 0.5), reflectance * 0.5, false).expect("a reflection");
        assert!(!reflected.transmitted);
        assert!((reflected.direction - DVec3::new(-0.6, 0.0, 0.8)).length() < 5.0e-3, "{:?}", reflected.direction);
        let crossed = sample(glass, wo, DVec2::new(0.5, 0.5), (reflectance + 1.0) * 0.5, false).expect("a refraction");
        assert!(crossed.transmitted);
        // Snell's law: sin θ_t = sin θ_i / eta, and the beam continues on the same side of the normal.
        let sin_t = (1.0 - crossed.direction.z * crossed.direction.z).sqrt();
        assert!((sin_t - 0.6 / 1.5).abs() < 1.0e-9, "sin θ_t = {sin_t}");
        assert!(crossed.direction.x < 0.0, "the beam keeps its side of the normal");
    }

    #[test]
    fn total_internal_reflection_is_one_inside_the_glass() {
        // Beyond the critical angle the interface reflects everything, which is why a thick pane's edge
        // is bright and a glass shelf sparkles.
        let critical = (1.0 / 1.5f64).asin();
        assert!(fresnel_dielectric(critical.cos() * 0.999, 0.667) > 0.9);
        // At normal incidence glass reflects 4% whichever side the beam arrives from.
        assert!((fresnel_dielectric(1.0, 1.0 / 1.5) - 0.04).abs() < 1.0e-9);
        assert!((fresnel_dielectric(1.0, 1.5) - 0.04).abs() < 1.0e-9);
        assert!((fresnel_dielectric(0.0, 1.5) - 1.0).abs() < 1.0e-12, "edge on it is a mirror");
        let glass = Material::glass(1.5, 0.0, [0.0; 3]);
        let grazing = DVec3::new(0.9999, 0.0, 0.01).normalize();
        // Entering a denser medium is always possible, however grazing the beam.
        assert!(refract(grazing, 1.5).is_some(), "a grazing beam still enters glass");
        assert!(fresnel_dielectric(grazing.z, 1.5) > 0.9, "and almost all of it reflects");
        // Leaving is the case that reflects: from inside the same beam finds no way out.
        assert!(refract(grazing, 1.0 / 1.5).is_none(), "a grazing beam cannot leave");
        assert_eq!(fresnel_dielectric(grazing.z, 1.0 / 1.5), 1.0);
        // Straight on from inside, four percent reflects back into the glass and the rest escapes —
        // which is the number the same interface shows on the way in.
        let escaping = DVec3::Z;
        let crossed = sample(glass, escaping, DVec2::new(0.5, 0.5), 0.5, true).expect("the beam leaves");
        assert!(crossed.transmitted);
        let bounced = sample(glass, escaping, DVec2::new(0.5, 0.5), 0.02, true).expect("a reflection inside");
        assert!(!bounced.transmitted);
    }

    #[test]
    fn a_pane_carries_the_radiance_it_saw_back_out() {
        // Entering glass multiplies the radiance by the index squared and leaving divides it back, so a
        // pane does not glow: the two crossings are one factor of one.
        let glass = Material::glass(1.5, 0.0, [0.0; 3]);
        let wo = DVec3::Z;
        let entering = sample(glass, wo, DVec2::new(0.5, 0.5), 0.5, false).expect("the beam enters");
        assert!(entering.transmitted);
        assert!((entering.weight.x - 2.25).abs() < 1.0e-9, "{:?}", entering.weight);
        // Inside the pane the hit's normal is flipped to face the ray, so the view direction is
        // above the local surface again and only the interface ratio says which side the beam is on.
        let leaving = sample(glass, wo, DVec2::new(0.5, 0.5), 0.5, true).expect("the beam leaves");
        assert!(leaving.transmitted);
        assert!(
            (leaving.weight.x * entering.weight.x - 1.0).abs() < 1.0e-9,
            "{} × {}",
            entering.weight.x,
            leaving.weight.x
        );
    }

    #[test]
    fn a_material_that_arrived_broken_is_repaired_rather_than_traced() {
        let broken = Material {
            albedo: [f32::NAN, 2.0, -1.0],
            roughness: f32::NAN,
            metallic: 3.0,
            ior: 0.2,
            transmission: -4.0,
            absorption: [f32::INFINITY, -1.0, 0.5],
            specular: f32::NAN,
            emission: [f32::INFINITY, -1.0, 0.5],
            emission_strength: f32::NAN,
            sheen: f32::NAN,
            sheen_roughness: f32::INFINITY,
            sheen_tint: [f32::NAN, -1.0, 2.0],
            bump: f32::NAN,
            coat: Coat { weight: 4.0, alpha: f32::NAN, ior: 0.5, tint: [f32::NAN, -1.0, 2.0], anisotropy: 0.0 },
            subsurface: f32::NAN,
            subsurface_radius: f32::INFINITY,
            anisotropy: f32::NAN,
            dispersion: -1.0,
            axis: [0.0, 0.0],
            channel: 3,
        }
        .sanitised();
        assert_eq!(broken.albedo, [0.0, 1.0, 0.0]);
        assert_eq!(broken.roughness, 0.0);
        assert_eq!(broken.metallic, 1.0);
        assert_eq!(broken.ior, 1.0, "an index below one is not a dielectric");
        assert_eq!(broken.transmission, 0.0);
        assert_eq!(broken.absorption, [0.0, 0.0, 0.5]);
        assert_eq!(
            broken.coat,
            Coat { weight: 1.0, alpha: 1.0, ior: 1.0, tint: [1.0, 0.0, 1.0], anisotropy: 0.0 },
            "a coat outside its range is repaired"
        );
        let none =
            Coat { weight: f32::NAN, alpha: f32::INFINITY, ior: f32::NAN, tint: [1.0; 3], anisotropy: 0.0 }.sanitised();
        assert_eq!(none, Coat::NONE, "a coat nobody can read is no coat at all");
        assert_eq!(
            Coat { weight: 0.5, alpha: 0.25, ior: -2.0, tint: [1.0; 3], anisotropy: 0.0 }.sanitised().ior,
            1.0,
            "an index below one is no interface"
        );
        assert!(
            sample(broken, DVec3::Z, DVec2::new(0.5, 0.5), 0.5, false).is_some(),
            "a repaired material still shades"
        );
        assert!(sample(Material::diffuse([1.0; 3]), -DVec3::Z, DVec2::ZERO, 0.5, false).is_none());
        assert!(
            sample(Material::diffuse([1.0; 3]), DVec3::Z, DVec2::ZERO, 1.5, false).is_none(),
            "a pick out of range"
        );
        assert!(sample(Material::diffuse([1.0; 3]), DVec3::Z, DVec2::new(f64::NAN, 0.0), 0.5, false).is_none());
    }

    #[test]
    fn the_frame_maps_a_direction_round_trip() {
        let frame = Frame::new(DVec3::new(0.0, 0.0, 2.0)).expect("a normal");
        let world = DVec3::new(1.0, 2.0, 3.0);
        let back = frame.to_world(frame.to_local(world));
        assert!((back - world).length() < 1.0e-12, "{back:?}");
        assert!(Frame::new(DVec3::ZERO).is_none());
        assert!(Frame::new(DVec3::new(f64::NAN, 0.0, 1.0)).is_none());
        // The normal of a hit is normalized, whatever length it arrived with.
        assert!((frame.normal - DVec3::Z).length() < 1.0e-12);
    }

    #[test]
    fn the_energy_table_is_measured_and_ordered() {
        let table = EnergyTable::get();
        assert!(table.directional(0.5, 0.0) > 0.99, "a smooth lobe keeps its energy");
        assert!(table.directional(0.5, 1.0) < table.directional(0.5, 0.0));
        assert!(table.average(0.0) > table.average(1.0));
        for step in 0..=20 {
            let roughness = step as f64 / 20.0;
            let value = table.directional(0.5, roughness);
            assert!((0.0..=1.0).contains(&value), "{roughness}: {value}");
            let average = table.average(roughness);
            assert!((0.0..=1.0).contains(&average), "{roughness}: {average}");
        }
        // The table is the device's layout too: sixteen rows of sixteen cells and sixteen averages.
        assert_eq!(table.values().len(), ENERGY_STEPS);
        assert_eq!(table.averages().len(), ENERGY_STEPS);
    }

    /// The direction from the surface towards a viewer at `cos_o`, in the shading frame.
    fn viewing(cos_o: f64) -> DVec3 {
        DVec3::new((1.0 - cos_o * cos_o).max(0.0).sqrt(), 0.0, cos_o)
    }

    /// Every transmitted draw of one pane at `cos_o`: its direction, its weight and the microfacet the
    /// beam met, which is what names the lobe it was drawn from.
    fn transmitted_draws(roughness: f32, cos_o: f64, samples: u32) -> Vec<(DVec3, f64, DVec3)> {
        let pane = Material::glass(1.5, roughness, [0.0; 3]);
        let wo = viewing(cos_o);
        let mut draws = Vec::new();
        for index in 0..samples {
            let u = crate::sampler::sample_2d(0, index, 0x9e37_79b9);
            let pick = f64::from(crate::sampler::sample_1d(2, index, 0x9e37_79b9));
            let Some(scatter) = sample(pane, wo, DVec2::new(f64::from(u[0]), f64::from(u[1])), pick, false) else {
                continue;
            };
            if !scatter.transmitted {
                continue;
            }
            let Some(h) = transmissive_normal(wo, scatter.direction, 1.5) else { continue };
            draws.push((scatter.direction, scatter.weight.x, h));
        }
        draws
    }

    /// The share of one pane's transmitted draws whose microfacet lies inside `tangent` widths.
    ///
    /// The directions are conditioned on the beam crossing, which is the only thing besides the lobe
    /// that decides where it goes: the sampling rejects a normal whose refraction leaves the far side or
    /// crosses nothing, so the reference distribution is the visible-normal density over the normals
    /// that do cross — integrated here over the normals themselves, with no sampler in it and the
    /// masking, which is the same for every normal of one view, divided out.
    fn transmitted_normal_cdf(cos_o: f64, alpha: f64, eta: f64, tangent: f64) -> (f64, f64) {
        let wo = viewing(cos_o);
        let angular = 2048usize;
        let around = 128usize;
        let width = 50.0f64.max(tangent);
        let step = width / angular as f64;
        let mut inside = 0.0;
        let mut total = 0.0;
        for i in 0..angular {
            let x = (i as f64 + 0.5) * step;
            let theta = (alpha * x).atan();
            let d_theta = alpha * step / (1.0 + (alpha * x) * (alpha * x));
            let (sin_h, cos_h) = theta.sin_cos();
            for j in 0..around {
                let phi = 2.0 * PI * (j as f64 + 0.5) / around as f64;
                let h = DVec3::new(sin_h * phi.cos(), sin_h * phi.sin(), cos_h);
                let dot = wo.dot(h);
                if dot <= 0.0 {
                    continue;
                }
                let Some(wi) = refract_about(wo, h, eta) else { continue };
                if wi.z >= 0.0 {
                    continue;
                }
                let mass = distribution(cos_h, alpha) * (dot / cos_o) * sin_h * d_theta * (2.0 * PI / around as f64);
                total += mass;
                if x < tangent {
                    inside += mass;
                }
            }
        }
        (inside, total)
    }

    #[test]
    fn a_frosted_pane_scatters_the_beam_it_transmits_about_the_normals_its_roughness_names() {
        // A clear pane's beam is Snell's refraction exactly, and a frosted one's is that beam carried
        // through the microfacet normals the roughness draws. The clause is that the beam lies in the
        // lobe the roughness names, so the normals behind the transmitted directions are compared with
        // the visible-normal density the same width gives, read by quadrature over the normals.
        let ratio = 1.5f64;
        let wo = DVec3::new(0.6, 0.0, 0.8);
        let mirror = refract(wo, ratio).expect("the smooth beam");
        let clear = Material::glass(1.5, 0.0, [0.0; 3]);
        let exact = sample(clear, wo, DVec2::new(0.37, 0.61), 0.9, false).expect("a transmitted beam");
        assert_eq!(exact.direction, mirror, "a roughness of zero is today's refraction, bit for bit");
        assert!((exact.weight.x - ratio * ratio).abs() < 1.0e-12, "and today's weight");

        let mut spread = 0.0f64;
        for roughness in [0.1f32, 0.5, 1.0] {
            let draws = transmitted_draws(roughness, wo.z, 1 << 15);
            let alpha = Material::glass(1.5, roughness, [0.0; 3]).alpha();
            let rms = draws
                .iter()
                .map(|(direction, _, _)| {
                    let deviation = mirror.dot(*direction).clamp(-1.0, 1.0).acos();
                    deviation * deviation
                })
                .sum::<f64>()
                / draws.len() as f64;
            let rms = rms.sqrt();
            assert!(!draws.is_empty(), "a frosted pane transmits at roughness {roughness}");
            assert!(rms > spread, "the beam is wider than at the narrower lobe: {rms} after {spread}");
            spread = rms;
            for widths in [1.0f64, 2.0, 4.0, 8.0] {
                let crossed = draws
                    .iter()
                    .filter(|(_, _, h)| (1.0 - h.z * h.z).max(0.0).sqrt() / h.z.max(1.0e-9) < widths * alpha)
                    .count() as f64
                    / draws.len() as f64;
                let (inside, total) = transmitted_normal_cdf(wo.z, alpha, ratio, widths);
                let named = inside / total;
                println!(
                    "roughness {roughness} (alpha {alpha:.3}): {:.1}% of the normals inside {widths} widths, the lobe names {:.1}%, beam rms {rms:.4} rad",
                    crossed * 100.0,
                    named * 100.0
                );
                assert!(
                    (crossed - named).abs() < 0.01,
                    "roughness {roughness}, {widths} widths: the sampler reads {crossed:.4}, the lobe {named:.4}"
                );
            }
        }
    }

    /// The power one transmitted interface passes, integrated over the microfacet normals themselves.
    ///
    /// The estimator draws a visible normal, refracts about it and weights the crossing; this integral
    /// is the same statement written over the normal instead, with no `wi`-space density and no
    /// Jacobian in it, so the two readings of one number are independent of each other's algebra.
    fn transmitted_power_by_quadrature(cos_o: f64, alpha: f64, eta: f64) -> f64 {
        let wo = viewing(cos_o);
        let angular = 1024usize;
        let around = 128usize;
        let width = 50.0;
        let step = width / angular as f64;
        let mut total = 0.0;
        for i in 0..angular {
            let tangent = (i as f64 + 0.5) * step * alpha;
            let theta = tangent.atan();
            // `theta = atan(alpha x)`, so `dtheta = alpha dx / (1 + alpha² x²)`.
            let d_theta = alpha * step / (1.0 + tangent * tangent);
            let (sin_h, cos_h) = theta.sin_cos();
            for j in 0..around {
                let phi = 2.0 * PI * (j as f64 + 0.5) / around as f64;
                let h = DVec3::new(sin_h * phi.cos(), sin_h * phi.sin(), cos_h);
                let dot = wo.dot(h);
                if dot <= 0.0 {
                    continue;
                }
                let Some(wi) = refract_about(wo, h, eta) else { continue };
                if wi.z >= 0.0 {
                    continue;
                }
                let crossing = 1.0 - fresnel_dielectric(dot.clamp(0.0, 1.0), eta);
                // `D` weighted by `wo·h / cos_o` is the visible-normal density without its `G1`; the
                // masking `G2` is what the pair of directions shares, and the `G1` cancels.
                let value = distribution(cos_h, alpha) * (dot / cos_o) * crossing * masking(cos_o, wi.z, alpha);
                total += value * sin_h * d_theta * (2.0 * PI / around as f64);
            }
        }
        total
    }

    #[test]
    fn a_pane_reflects_and_transmits_what_the_model_alters_and_never_more() {
        // The energy a pane owes: what it reflects plus what it lets through, in the measure of the side
        // it arrived from, is what the masking the model already has leaves. At zero roughness that is
        // one exactly — a clear pane neither gains nor loses light — and a frosted one answers the same
        // integral read over the microfacet normals instead of over the directions.
        let draws = 1u32 << 17;
        for (roughness, cos_o) in [(0.0f32, 0.8f64), (0.1, 0.8), (0.5, 0.8), (1.0, 0.8), (0.5, 0.2)] {
            let pane = Material::glass(1.5, roughness, [0.0; 3]);
            let alpha = pane.alpha();
            let ratio = 1.5f64;
            let wo = viewing(cos_o);
            let mut reflected = 0.0;
            let mut transmitted = 0.0;
            for index in 0..draws {
                let u = crate::sampler::sample_2d(0, index, 0x1234_5678);
                let pick = f64::from(crate::sampler::sample_1d(2, index, 0x1234_5678));
                let Some(scatter) = sample(pane, wo, DVec2::new(f64::from(u[0]), f64::from(u[1])), pick, false) else {
                    continue;
                };
                if scatter.transmitted {
                    transmitted += scatter.weight.x;
                } else {
                    reflected += scatter.weight.x;
                }
            }
            let count = f64::from(draws);
            // The transmitted weight carries the radiance gain of entering a denser medium; the power
            // that crossed is that gain divided back out.
            let measured = reflected / count + transmitted / count / (ratio * ratio);
            let predicted = transmitted_power_by_quadrature(cos_o, alpha, ratio);
            let through = transmitted / count / (ratio * ratio);
            println!(
                "roughness {roughness} at cos {cos_o}: reflected {:.4}, transmitted {:.4}, sum {:.4}; \
                 quadrature reads {:.4}",
                reflected / count,
                through,
                measured,
                predicted
            );
            assert!(measured <= 1.0 + 5.0e-3, "a pane never gains light: {measured} at roughness {roughness}");
            assert!(
                (through - predicted).abs() < 0.01,
                "the sampler reads {through:.4} and the half-vector quadrature {predicted:.4}"
            );
            if roughness == 0.0 {
                assert!((measured - 1.0).abs() < 2.0e-4, "a clear pane is one: {measured}");
            } else {
                // The only light a frosted pane loses is the masking the single-scattering lobe already
                // pays for, the same loss the conductor's completion puts back: a fraction of a percent
                // until the surface is as rough as a sandblasted pane, and a sixth there.
                assert!(measured > 0.8, "a frosted pane keeps four fifths: {measured} at roughness {roughness}");
            }
        }
    }
    #[test]
    fn the_transmission_density_is_the_density_the_sampler_draws_from() {
        // A frosted pane's density carries the Jacobian of the refraction, and a Jacobian that is
        // missing or doubled would still shade a picture — it would only bias the noise a path carries
        // into an emitter. The mass the density puts on the transmitted hemisphere is the frequency the
        // sampler crosses, read on a grid of the transmitted directions themselves.
        let ratio = 1.5f64;
        let steps = 1024usize;
        for roughness in [0.5f32, 1.0] {
            let pane = Material::glass(1.5, roughness, [0.0; 3]);
            let alpha = pane.alpha();
            let wo = viewing(0.6);
            let share = probabilities(pane, wo, false).transmitted;
            let mut integrated = 0.0;
            for i in 0..steps {
                let cos_i = (i as f64 + 0.5) / steps as f64;
                let sin_i = (1.0 - cos_i * cos_i).max(0.0).sqrt();
                for j in 0..steps {
                    let phi = 2.0 * PI * (j as f64 + 0.5) / steps as f64;
                    let wi = DVec3::new(sin_i * phi.cos(), sin_i * phi.sin(), -cos_i);
                    integrated += transmission_pdf(wo, wi, alpha, ratio);
                }
            }
            integrated *= 2.0 * PI / (steps * steps) as f64;
            let draws = 1u32 << 16;
            let mut crossed = 0u32;
            for index in 0..draws {
                let u = crate::sampler::sample_2d(0, index, 0x0f0f_0f0f);
                let pick = f64::from(crate::sampler::sample_1d(2, index, 0x0f0f_0f0f));
                if let Some(scatter) = sample(pane, wo, DVec2::new(f64::from(u[0]), f64::from(u[1])), pick, false)
                    && scatter.transmitted
                {
                    crossed += 1;
                }
            }
            // The density is one lobe of the draw, so its mass over the transmitted hemisphere is the
            // share of the transmission draws that crossed, not the share of every draw.
            let measured = f64::from(crossed) / f64::from(draws) / share;
            println!("roughness {roughness}: density mass {integrated:.4}, sampler crosses {measured:.4}");
            assert!((integrated - measured).abs() < 0.01, "density {integrated} against draws {measured}");
        }
    }
    #[test]
    fn the_sheen_and_specular_levels_are_lobes_the_sampler_and_eval_agree_on() {
        // Both new levels are part of the same probability split, and the sampled albedo must equal
        // the integrated one, exactly as the three original lobes did.
        let mut board = Material::diffuse([0.6, 0.45, 0.25]);
        board.specular = 1.0;
        let mut velvet = Material::diffuse([0.6, 0.45, 0.25]);
        velvet.sheen = 0.8;
        velvet.sheen_tint = [0.9, 0.8, 0.7];
        for (name, material) in [("a glossy board", board), ("a velvet board", velvet)] {
            for cos in [0.25f64, 0.75] {
                let wo = DVec3::new((1.0 - cos * cos).sqrt(), 0.0, cos);
                let p = probabilities(material, wo, false);
                let total = p.diffuse + p.specular + p.completion + p.dielectric + p.sheen + p.coat + p.transmitted;
                assert!((total - 1.0).abs() < 1.0e-12, "{name} at cos {cos} sums to {total}");
                let sampled = albedo_by_sampling(material, cos);
                let integrated = albedo_by_quadrature(material, cos);
                assert!(
                    (sampled - integrated).length() < 0.02,
                    "{name} at cos {cos}: sampled {sampled:?}, integrated {integrated:?}"
                );
            }
        }
        let plain = albedo_by_sampling(Material::diffuse([0.6, 0.45, 0.25]), 0.25);
        let glazed = albedo_by_sampling(board, 0.25);
        assert!(glazed.x >= plain.x, "the dielectric specular lobe adds reflection instead of taking it");
        let velvet_lit = albedo_by_sampling(velvet, 0.25);
        assert!(velvet_lit.x > 0.0 && velvet_lit.x != plain.x, "the sheen layer changes the grazing response");
    }

    #[test]
    fn subsurface_scattering_is_bounded_diffusion_and_a_white_furnace() {
        // White with no absorption returns exactly one whatever the radius: the two-stream diffusion
        // is normalised, so nothing is gained and nothing is lost.
        let white = Material::diffuse([1.0; 3]).with_subsurface(1.0, 4.0);
        for cos in [0.25, 0.7, 1.0] {
            let sampled = albedo_by_sampling(white, cos);
            let integrated = albedo_by_quadrature(white, cos);
            assert!((sampled - DVec3::ONE).length() < 0.005, "white subsurface returns {sampled:?} at cos {cos}");
            assert!((integrated - DVec3::ONE).length() < 0.01, "quadrature {integrated:?} at cos {cos}");
        }
        // A coloured base diffuses through the Kubelka–Munk reflectance, and the sampler agrees with
        // the evaluated lobe and with the independent hemisphere quadrature.
        let colour = DVec3::new(0.8, 0.6, 0.4);
        let board = Material::diffuse([0.8, 0.6, 0.4]).with_subsurface(1.0, 3.0);
        let expected = subsurface_reflectance(colour, DVec3::ZERO, 3.0);
        for cos in [0.3, 0.8] {
            let sampled = albedo_by_sampling(board, cos);
            let integrated = albedo_by_quadrature(board, cos);
            assert!((sampled - expected).length() < 0.005, "sampled {sampled:?} against {expected:?}");
            assert!((integrated - expected).length() < 0.01, "quadrature {integrated:?} against {expected:?}");
        }
        assert!(expected.x < 1.0 && expected.x > 0.0, "the diffusion loses energy like multiple scattering");
        // Absorption over a larger radius darkens the diffusion, and energy never grows.
        let absorbing = |radius: f32| {
            let mut material = Material::diffuse([1.0; 3]).with_subsurface(1.0, radius);
            material.absorption = [0.4, 0.7, 1.0];
            material
        };
        let shallow = albedo_by_sampling(absorbing(2.0), 0.6);
        let deep = albedo_by_sampling(absorbing(8.0), 0.6);
        assert!(deep.x < shallow.x && deep.x > 0.0, "radius 8 {deep:?} versus radius 2 {shallow:?}");
        assert!(deep.x <= 1.0 + 1.0e-9 && deep.y <= 1.0 + 1.0e-9 && deep.z <= 1.0 + 1.0e-9);
        // The weight splits the diffuse share instead of adding a second reflection.
        let mixed = Material::diffuse([1.0; 3]).with_subsurface(0.5, 3.0);
        let cos = 0.6f64;
        let wo = DVec3::new((1.0 - cos * cos).sqrt(), 0.0, cos);
        let p = probabilities(mixed, wo, false);
        assert!((p.diffuse + p.subsurface - 1.0).abs() < 1.0e-12, "{p:?}");
        assert!((p.subsurface - 0.5).abs() < 1.0e-12);
        let half = (DVec3::ONE + subsurface_reflectance(DVec3::ONE, DVec3::ZERO, 3.0)) * 0.5;
        let mixed_albedo = albedo_by_sampling(mixed, cos);
        assert!((mixed_albedo - half).length() < 0.005, "{mixed_albedo:?} against {half:?}");
    }

    #[test]
    fn an_anisotropic_metal_keeps_its_energy_and_stretches_the_highlight_along_the_fibre() {
        let isotropic = Material::metal([1.0; 3], 0.55);
        let anisotropic = Material::metal([1.0; 3], 0.55).with_anisotropy(1.0, [1.0, 0.0]);
        for cos in [0.3, 0.8] {
            let sampled = albedo_by_sampling(anisotropic, cos);
            let integrated = albedo_by_quadrature(anisotropic, cos);
            assert!((sampled - DVec3::ONE).length() < 0.03, "anisotropic white metal returns {sampled:?} at cos {cos}");
            assert!(
                (sampled - integrated).length() < 0.02,
                "anisotropic sampled {sampled:?} against quadrature {integrated:?} at cos {cos}"
            );
        }
        // At normal viewing, two outgoing directions at the same polar angle differ only in azimuth:
        // the isotropic lobe reads them equal, while the anisotropic one is wider along the fibre X.
        let wo = DVec3::Z;
        let theta = 0.22f64;
        let along_x = DVec3::new(theta.sin(), 0.0, theta.cos());
        let across_y = DVec3::new(0.0, theta.sin(), theta.cos());
        let value_x = eval(anisotropic, wo, along_x, false).x;
        let value_y = eval(anisotropic, wo, across_y, false).x;
        assert!(value_x > value_y * 1.05, "along fibre {value_x:.5} against across {value_y:.5}");
        let plain_x = eval(isotropic, wo, along_x, false).x;
        let plain_y = eval(isotropic, wo, across_y, false).x;
        assert!((plain_x - plain_y).abs() < 1.0e-6, "the isotropic lobe is symmetric: {plain_x} {plain_y}");
        // The coat's anisotropic lobe is sampled and evaluated from one mixture as well.
        let coat = Coat { weight: 1.0, alpha: 0.09, ior: Coat::IOR, tint: [1.0; 3], anisotropy: 0.8 };
        let coated = Material::diffuse([0.0; 3]).with_coat(coat);
        for cos in [0.4f64, 0.8] {
            let p = probabilities(coated, DVec3::new((1.0 - cos * cos).sqrt(), 0.0, cos), false);
            assert!((p.coat - coat.reflectance(cos)).abs() < 1.0e-12);
            let sampled = albedo_by_sampling(coated, cos);
            let integrated = albedo_by_quadrature(coated, cos);
            assert!(
                (sampled - integrated).length() < 0.02,
                "anisotropic coat sampled {sampled:?}, integrated {integrated:?}"
            );
        }
        // The axis is neutral at zero: the old lobe is bit-identical.
        let plain = Material::metal([0.8, 0.7, 0.5], 0.4);
        let zero = plain.with_anisotropy(0.0, [0.0, 1.0]);
        let u = DVec2::new(0.31, 0.62);
        let pick = 0.77;
        assert_eq!(sample(plain, wo, u, pick, false), sample(zero, wo, u, pick, false));
        assert_eq!(eval(plain, wo, along_x, false), eval(zero, wo, along_x, false));
        assert_eq!(pdf(plain, wo, along_x, false), pdf(zero, wo, along_x, false));
    }

    #[test]
    fn dispersion_separates_the_glass_channels_into_an_ordered_spectrum() {
        let dispersed = Material::glass(1.6, 0.0, [0.0; 3]).with_dispersion(0.1);
        let wo = DVec3::new(0.6, 0.0, 0.8);
        let p = probabilities(dispersed, wo, false);
        assert!((p.specular + p.transmitted - 1.0).abs() < 1.0e-12);
        let mut directions = [DVec3::ZERO; 3];
        let mut weights = [DVec3::ZERO; 3];
        for channel in 0..3 {
            let pick = p.specular + p.transmitted * (channel as f64 + 0.5) / 3.0;
            let scatter = sample(dispersed, wo, DVec2::new(0.4, 0.6), pick, false).expect("a transmitted channel");
            assert!(scatter.transmitted);
            directions[channel] = scatter.direction;
            weights[channel] = scatter.weight;
            // Only the chosen channel carries a weight, and it is that channel's Fresnel/eta factor.
            let mut expected = DVec3::ZERO;
            expected[channel] = scatter.weight[channel];
            assert_eq!(scatter.weight, expected, "channel {channel} carries only its own weight");
        }
        // The red channel has the lowest index and bends furthest from the normal; blue bends least.
        let offset = |direction: DVec3| (1.0 - direction.z * direction.z).max(0.0).sqrt();
        assert!(
            offset(directions[0]) > offset(directions[1]) && offset(directions[1]) > offset(directions[2]),
            "red {} > green {} > blue {} offsets",
            offset(directions[0]),
            offset(directions[1]),
            offset(directions[2])
        );
        assert!((offset(directions[0]) - 0.6 / 1.5).abs() < 1.0e-6, "red uses the 1.5 index");
        assert!((offset(directions[1]) - 0.6 / 1.6).abs() < 1.0e-6, "green uses the 1.6 index");
        assert!((offset(directions[2]) - 0.6 / 1.7).abs() < 1.0e-6, "blue uses the 1.7 index");
        assert!(weights[1].y > 1.0, "the green weight carries the eta squared gain");
        // Rough glass disperses through the same lobe and stays in its own channel.
        let frosted = Material::glass(1.6, 0.4, [0.0; 3]).with_dispersion(0.1);
        let pf = probabilities(frosted, wo, false);
        for channel in 0..3 {
            let pick = pf.specular + pf.transmitted * (channel as f64 + 0.5) / 3.0;
            let scatter = sample(frosted, wo, DVec2::new(0.3, 0.7), pick, false).expect("a frosted channel");
            for other in 0..3 {
                if other != channel {
                    assert_eq!(scatter.weight[other], 0.0, "rough glass leaves the other channels empty");
                }
            }
            assert!(scatter.weight[channel] > 0.0);
        }
        // A path that already carries a channel keeps it through the next pane crossing without
        // multiplying by three again; that is what makes a slab an ordered spectrum rather than noise.
        let fixed = dispersed.with_channel(2);
        let inside_wo = DVec3::new(0.2, 0.0, (1.0 - 0.04f64).sqrt());
        let p2 = probabilities(dispersed, inside_wo, true);
        assert!((p2.specular + p2.transmitted - 1.0).abs() < 1.0e-12);
        let pick = p2.specular + p2.transmitted * 0.5;
        let second = sample(fixed, inside_wo, DVec2::new(0.4, 0.6), pick, true).expect("a second crossing");
        assert_eq!(second.channel, 2);
        assert!(second.weight.z > 0.0 && second.weight.x == 0.0 && second.weight.y == 0.0);
        let p_out = probabilities(dispersed, wo, false);
        let pick_blue = p_out.specular + p_out.transmitted * (2.5 / 3.0);
        let first = sample(dispersed, wo, DVec2::new(0.4, 0.6), pick_blue, false).expect("a first crossing");
        assert_eq!(first.channel, 2, "the last third of the transmitted interval is the blue channel");
        assert!(first.weight.z > second.weight.z, "the first crossing carries the factor three");
        // Dispersion zero is the glass of before, bit for bit, even with a nonzero offset field.
        let zero = Material::glass(1.5, 0.0, [0.0; 3]).with_dispersion(0.0);
        let plain = Material::glass(1.5, 0.0, [0.0; 3]);
        let pick = 0.9;
        assert_eq!(
            sample(zero, wo, DVec2::new(0.4, 0.6), pick, false),
            sample(plain, wo, DVec2::new(0.4, 0.6), pick, false)
        );
        assert_eq!(eval(zero, wo, directions[1], false), eval(plain, wo, directions[1], false));
        assert_eq!(pdf(zero, wo, directions[1], false), pdf(plain, wo, directions[1], false));
    }

    #[test]
    fn the_new_record_channels_leave_the_default_material_bit_identical() {
        let wo = DVec3::new(0.6, 0.0, 0.8);
        for plain in [
            Material::diffuse([0.8, 0.6, 0.4]),
            Material::metal([0.9, 0.8, 0.3], 0.5),
            Material::glass(1.5, 0.3, [0.1, 0.2, 0.3]),
        ] {
            let neutral = plain.with_subsurface(0.0, 7.0).with_anisotropy(0.0, [0.0, 1.0]).with_dispersion(0.0);
            for (u, pick) in [(DVec2::new(0.2, 0.4), 0.1), (DVec2::new(0.7, 0.8), 0.55), (DVec2::new(0.5, 0.5), 0.95)] {
                assert_eq!(sample(plain, wo, u, pick, false), sample(neutral, wo, u, pick, false));
                assert_eq!(sample(plain, wo, u, pick, true), sample(neutral, wo, u, pick, true));
            }
            for wi in [DVec3::new(-0.6, 0.0, 0.8), DVec3::new(0.1, 0.2, 0.97).normalize()] {
                assert_eq!(eval(plain, wo, wi, false), eval(neutral, wo, wi, false));
                assert_eq!(pdf(plain, wo, wi, false), pdf(neutral, wo, wi, false));
            }
        }
    }

    #[test]
    fn a_tinted_coat_tints_what_it_reflects() {
        let plain = Coat { weight: 1.0, alpha: 0.09, ior: Coat::IOR, tint: [1.0; 3], anisotropy: 0.0 };
        let red = Coat { weight: 1.0, alpha: 0.09, ior: Coat::IOR, tint: [0.2, 0.05, 0.05], anisotropy: 0.0 };
        let board = Material::diffuse([0.0; 3]);
        let cos = 0.8f64;
        let wo = DVec3::new((1.0 - cos * cos).sqrt(), 0.0, cos);
        let wi = DVec3::new(-wo.x, 0.0, wo.z);
        let clear = eval(board.with_coat(plain), wo, wi, false);
        let tinted = eval(board.with_coat(red), wo, wi, false);
        assert!(tinted.x < clear.x && tinted.x > 0.0, "the tint absorbs red less than green");
        assert!(tinted.z < tinted.x, "and reflects red more than blue");
    }
}
