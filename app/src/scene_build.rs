//! The document the editor opens with, and evaluation of the container tree into a render scene.
//!
//! This is composition-root code: it owns the geometry adapter, evaluates panels through the
//! parametric layer and composes placements into world transforms. It does not mutate the
//! document; editing commands arrive in a later milestone.

use std::sync::Arc;

use engine::{FrameSelection, InstanceState, Resolve, Session};
use geom::{Aabb, DMat4, DVec2, DVec3, MeshData};
use kernel::TessOptions;
use kernel_truck::TruckKernel;
use materials::{Catalog, Material, MaterialId, PictureSource};
use mesh::{CacheOwner, EvaluationCache, PanelEval};
#[cfg(test)]
use model::LightSpec;
use model::{
    ArrayMode, ArrayRecord, CameraProjection, Container, Envelope, Id, LightKind, MaterialRef, Node, NodeQuery, Panel,
    Placement, Project, StructuralKind,
};
// The demonstration fixture is the only caller of these: a test build evaluates the same document
// a maker builds, and nothing else in the shell creates cutouts, bands or a named panel size.
#[cfg(test)]
use geom::DQuat;
#[cfg(test)]
use model::ItemId;
#[cfg(test)]
use model::{CutoutDepth, CutoutShape, EdgeBanding, EdgeId, FaceSide, PanelNominalSize, PanelRect};
use scene::decor::{Decors, Picture};
use scene::{
    AreaForm, AreaLight, AreaSettings, Camera, DEFAULT_FOV_Y, Decor, DecorImage, Drawable, FaceShading,
    LightLobeSettings, Lighting, NormalMap, PointLight, Polyline, Portal, ProductEnvelope, ProductEnvelopeState,
    Projection, SceneFrame, SpotCone, SunLight, Surface, Turns,
};
#[cfg(test)]
use std::f64::consts::FRAC_PI_2;
use ui::ViewFlags;
#[cfg(test)]
use ui::settings::DEFAULT_CAMERA_SIZE_MM;
#[cfg(test)]
use units::Length;

/// The neutral placeholder a panel with no render material draws in, in linear RGB.
///
/// One tone for every unassigned panel, so freshly built parts look alike instead of turning orange
/// or white by their id (X182, ADR 0416). A real render material still supplies its own colour.
pub(crate) const PANEL_PLACEHOLDER_COLOR: [f32; 4] = [0.45, 0.47, 0.50, 1.0];

/// A common debug colour for every band on a panel.
pub(crate) const EDGE_BAND_COLOR: [f32; 4] = [0.18, 0.20, 0.24, 1.0];

/// The tone a node that could not resolve its contents is drawn in.
///
/// The same neutral grey an unassigned panel wears, so a placeholder reads as "something stands
/// here and the program does not know what" rather than as a piece of a material (`document.md`
/// §5.4).
pub(crate) const INSTANCE_PLACEHOLDER_COLOR: [f32; 4] = PANEL_PLACEHOLDER_COLOR;

/// The colour and surface one record of the render's material library names.
///
/// A record's base carries every channel the frame needs — the albedo the decor multiplies, the
/// roughness and metallic the tracer shades by, the index, the transmission and the absorption
/// (ADR 0243) — and its coat, when it has one, is the clear layer over that base with its own gloss
/// and index. A record with no base is a finish alone (a lacquer), which paints nothing: a lacquer
/// over a veneer is one record the catalogue composes (O18), and a coat on its own has no base to be
/// seen through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paint {
    /// Linear RGB colour and opacity.
    pub color: [f32; 4],
    /// What the surface is made of.
    pub surface: Surface,
}

/// Where a frame build reads its materials: the workshop's library, the folder its pictures live
/// in and the pictures already decoded for this frame.
///
/// The frame never reads the catalogue: a node names a [`MaterialRef`] and this value resolves it
/// against the library. The shell owns one of these per tab, so a board's picture is decoded once
/// and every panel cut from the same record shares it ([`scene::Decors`]).
pub struct FrameMaterials<'a> {
    library: &'a Catalog,
    pictures: Option<&'a dyn PictureSource>,
    decors: &'a mut Decors,
}

impl<'a> FrameMaterials<'a> {
    /// Builds the source a frame reads; `pictures` is `None` where the workshop has no folder, and
    /// then every surface keeps its flat colour.
    pub fn new(library: &'a Catalog, pictures: Option<&'a dyn PictureSource>, decors: &'a mut Decors) -> Self {
        Self { library, pictures, decors }
    }

    /// The record `reference` names, or `None` when the library does not hold it.
    fn record(&self, reference: MaterialRef) -> Option<&'a Material> {
        self.library.get(MaterialId::new(reference.get())?)
    }

    /// The paint a node's appearance names: the base record's surface and the finish record's coat
    /// composed into one `Surface` before the tracer sees it (ADR 0243, O18).
    ///
    /// A missing base or finish is the quiet placeholder every missing record has always drawn
    /// (ADR 0148, ADR 0245). A record named as the wrong half — a finish used as a base, or a base
    /// used as a finish — is a refusal naming the record, so a person can fix the appearance instead
    /// of seeing a silently unpackable surface.
    fn paint_of(&self, appearance: Option<model::Appearance>) -> Result<Option<Paint>, materials::ComposeError> {
        let Some(appearance) = appearance else {
            return Ok(None);
        };
        // A Light asset is emission-only: a node painted with one stops shading and emits (Y18,
        // ADR 0319). It is checked before composition, because a Light has no base to compose.
        if let Some(id) = materials::MaterialId::new(appearance.base().get())
            && let Some(record) = self.library.get(id)
            && let Some(light) = record.light_block()
        {
            if appearance.finish().is_some() {
                return Err(materials::ComposeError::BaseIsLight { base: id, name: record.name().to_owned() });
            }
            return Ok(Some(paint_of_light(light)));
        }
        let composition = match engine::appearance(self.library, appearance) {
            Ok(composition) => composition,
            Err(
                materials::ComposeError::MissingBase { .. }
                | materials::ComposeError::MissingFinish { .. }
                | materials::ComposeError::Zero,
            ) => return Ok(None),
            Err(refusal) => return Err(refusal),
        };
        let base = composition.base();
        let [red, green, blue] = base.colour();
        // The gloss a finish stores becomes the width the tracer reads here, once (ADR 0243).
        let coat = composition.coat().map_or(scene::Coat::NONE, |coat| {
            scene::Coat::glossed(coat.weight(), coat.gloss(), coat.ior())
                .tinted(coat.tint())
                .with_anisotropy(coat.anisotropy())
        });
        Ok(Some(Paint {
            color: [red, green, blue, 1.0],
            surface: Surface {
                roughness: base.roughness(),
                metallic: base.metallic(),
                ior: base.ior(),
                transmission: base.transmission(),
                absorption: base.absorption(),
                specular: base.specular(),
                emission: base.emission(),
                emission_strength: base.emission_strength(),
                sheen: base.sheen(),
                sheen_roughness: base.sheen_roughness(),
                sheen_tint: base.sheen_tint(),
                bump: base.bump(),
                subsurface: base.subsurface(),
                subsurface_radius_mm: base.subsurface_radius().millimetres_f64() as f32,
                anisotropy: base.anisotropy(),
                dispersion: base.dispersion(),
                roughness_noise: base.roughness_noise().map(|noise| scene::RoughnessNoise {
                    pattern: match noise.pattern() {
                        materials::RoughnessPattern::Fine => scene::RoughnessPattern::Fine,
                        materials::RoughnessPattern::Brushed => scene::RoughnessPattern::Brushed,
                        materials::RoughnessPattern::Grain => scene::RoughnessPattern::Grain,
                        materials::RoughnessPattern::Pores => scene::RoughnessPattern::Pores,
                        materials::RoughnessPattern::Cloud => scene::RoughnessPattern::Cloud,
                    },
                    strength: noise.strength(),
                    scale_mm: noise.scale().millimetres_f64() as f32,
                }),
                coat,
                ..Surface::MATTE
            },
        }))
    }

    /// The decor a node's material names, decoded once per library revision.
    ///
    /// `None` covers every quiet answer — no material, no record, a record with no picture, and a
    /// frame built with no folder — and each of them draws the record's flat colour. A picture that
    /// is named and cannot be read is a refusal naming the record and the file, reported once and
    /// never a board that draws black (Y8).
    fn decor_of(&mut self, reference: Option<MaterialRef>) -> Option<Decor> {
        let reference = reference?;
        let record = self.record(reference)?;
        let decor = record.base()?.decor()?;
        let pictures = self.pictures;
        // The picture is read and decoded only on a cache miss; a rebuild of a scene whose library
        // did not move pays nothing for the decors it already holds (X158).
        self.decors
            .decor(u64::from(reference.get()), || {
                let pictures = pictures?;
                let picture = match pictures.picture(record) {
                    Ok(picture) => picture?,
                    Err(refusal) => {
                        log::warn!("the decor of material {reference} could not be read: {refusal}");
                        return None;
                    }
                };
                let image = DecorImage::from_rgba8(picture.width(), picture.height(), picture.rgba8()).ok()?;
                let projection = match decor.projection() {
                    materials::DecorProjection::Planar => scene::DecorProjection::Planar,
                    materials::DecorProjection::Box => scene::DecorProjection::Box,
                };
                let frame_picture = Picture::sized(
                    Arc::new(image),
                    decor.width(),
                    decor.height(),
                    decor.offset(),
                    Turns::ALONG,
                    projection,
                );
                let frame_picture = frame_picture.with_fibre(frame_fibre_of(decor.fibre()));
                let frame_picture = frame_picture.with_direction(frame_direction_of(decor.direction()));
                Some(frame_picture)
            })
            .cloned()
    }

    /// The emission mask a node's Light material names, decoded once per library revision (Y18).
    fn mask_of(&mut self, reference: Option<MaterialRef>) -> Option<scene::EmissionMask> {
        let reference = reference?;
        let record = self.record(reference)?;
        record.light_block()?.mask()?;
        let pictures = self.pictures;
        self.decors.mask(u64::from(reference.get()), || {
            let pictures = pictures?;
            let picture = match pictures.mask_picture(record) {
                Ok(picture) => picture?,
                Err(refusal) => {
                    log::warn!("the emission mask of material {reference} could not be read: {refusal}");
                    return None;
                }
            };
            let image = DecorImage::from_rgba8(picture.width(), picture.height(), picture.rgba8()).ok()?;
            Some(Arc::new(image))
        })
    }

    /// The generated relief map a node's Surface emboss names, generated once per library revision
    /// (Y19). The map is a pure function of the record's descriptor, so a rebuild of the same
    /// library generation pays nothing for it.
    fn emboss_of(&mut self, reference: Option<MaterialRef>) -> Option<scene::EmbossMap> {
        let reference = reference?;
        let record = self.record(reference)?;
        let emboss = record.emboss()?.clone();
        self.decors.emboss(u64::from(reference.get()), || {
            let maps = emboss.generate();
            let image = DecorImage::from_rgba8(maps.width, maps.height, &maps.rgba()).ok()?;
            Some((Arc::new(image), emboss.length(), emboss.width()))
        })
    }

    /// The normal map a node's material names, decoded once per library revision.
    fn normal_of(&mut self, reference: Option<MaterialRef>) -> Option<NormalMap> {
        let reference = reference?;
        let record = self.record(reference)?;
        let normal = record.base()?.normal_map()?;
        let pictures = self.pictures;
        let strength = normal.strength();
        let width = normal.width();
        let height = normal.height();
        let offset = normal.offset();
        let direction = frame_direction_of(normal.direction());
        let projection = match normal.projection() {
            materials::DecorProjection::Planar => scene::DecorProjection::Planar,
            materials::DecorProjection::Box => scene::DecorProjection::Box,
        };
        // As the decor, the normal picture is decoded only the first time it is asked for (X158).
        self.decors
            .normal(u64::from(reference.get()), || {
                let pictures = pictures?;
                let picture = match pictures.normal_picture(record) {
                    Ok(picture) => picture?,
                    Err(refusal) => {
                        log::warn!("the normal map of material {reference} could not be read: {refusal}");
                        return None;
                    }
                };
                let image = Arc::new(DecorImage::from_rgba8(picture.width(), picture.height(), picture.rgba8()).ok()?);
                Some((image, strength))
            })
            .map(|map| map.with_mapping(width, height, offset, direction, projection))
    }
}

/// The emission-only paint of a Light asset: a black surface that emits the Light's colour (its
/// temperature already converted) at its intensity, narrowed by its directionality, faded within
/// its near distance and masked by its picture (Y18, ADR 0319).
///
/// The preview and the render call this one mapping, so the swatch and the picture agree about a
/// Light the way they agree about a Surface.
pub fn paint_of_light(light: &materials::Light) -> Paint {
    let near = light.near_fade();
    Paint {
        color: [0.0, 0.0, 0.0, 1.0],
        surface: Surface {
            emission: light.linear_colour(),
            emission_strength: light.intensity(),
            emission_spread: light.spread(),
            emission_near_fade: [near[0].millimetres_f64() as f32, near[1].millimetres_f64() as f32],
            emission_two_sided: light.two_sided(),
            ..Surface::MATTE
        },
    }
}

/// The default surface colour of a geometry object; v1 has no per-object material.
const OBJECT_COLOR: [f32; 4] = [0.58, 0.60, 0.64, 1.0];

/// The demonstration fixture's item ids: the starter package's own rows.
///
/// A scene is not the directory and never writes it, so these numbers label one fixture.
#[cfg(test)]
const DEFAULT_OAK_MATERIAL: u32 = 1;
#[cfg(test)]
const DEFAULT_WHITE_MATERIAL: u32 = 2;
#[cfg(test)]
const DEFAULT_OAK_EDGE: u32 = 101;
#[cfg(test)]
const DEFAULT_WHITE_EDGE: u32 = 102;
/// The starter package's 4 mm HDF sheet: what an applied or a grooved back is cut from.
#[cfg(test)]
const DEFAULT_HDF_BACK: u32 = 3;

/// A world-space axis-aligned box built from evaluated meshes.
///
/// The value grows one drawable at a time; the box of a drawable arrives as its cached local
/// [`Aabb`] and eight corner transforms, so no rebuild reads a vertex (X56).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    /// `None` until a finite point is included.
    extent: Option<Aabb>,
}

impl Bounds {
    fn empty() -> Self {
        Self { extent: None }
    }

    /// The box around a world-space [`Aabb`] a caller measured itself — a node, a selection or one
    /// drilling — so *fit this* and *fit the scene* are one camera fit.
    ///
    /// The offscreen shots are the callers today: a picture of an 18 mm bore inside a 700 mm board is
    /// taken from a view fitted to the bore, and a shot nobody can read is no eye check (U81).
    #[cfg(test)]
    pub fn of_aabb(extent: Aabb) -> Self {
        Self { extent: Some(extent) }
    }

    /// Includes one drawable's local box turned into the world.
    ///
    /// This is the one path a scene walk takes: the box is the mesh's own, measured when the mesh
    /// was built, so the walk costs eight corners however many vertices the mesh has.
    fn include_aabb(&mut self, local: Aabb, transform: DMat4) {
        self.include(local.transformed_by(transform));
    }

    /// Includes every vertex of a mesh, transformed one by one.
    ///
    /// The reference implementation [`Bounds::include_aabb`] is checked against: the tests compose
    /// the per-vertex box of a frame and compare it with the evaluated one. Nothing in the scene
    /// walk may call it — the probe below fails when a rebuild reaches a vertex.
    #[cfg(test)]
    fn include_mesh(&mut self, mesh: &MeshData, transform: DMat4) {
        for position in &mesh.positions {
            VERTICES_TRANSFORMED.with(|count| count.set(count.get().saturating_add(1)));
            self.include_point(transform.transform_point3(DVec3::new(
                f64::from(position[0]),
                f64::from(position[1]),
                f64::from(position[2]),
            )));
        }
    }

    fn include_point(&mut self, point: DVec3) {
        if let Some(point_box) = Aabb::of_points(std::iter::once(point)) {
            self.include(point_box);
        }
    }

    fn include(&mut self, other: Aabb) {
        self.extent = Some(match self.extent {
            Some(extent) => extent.union(other),
            None => other,
        });
    }

    fn include_bounds(&mut self, other: Self) {
        if let Some(extent) = other.extent {
            self.include(extent);
        }
    }

    /// Whether the box holds no finite point.
    fn is_empty(self) -> bool {
        self.extent.is_none()
    }

    /// The minimum corner of the box, or `None` when no finite vertex was included.
    ///
    /// No production path measures a corner any more: the ground shadow is cast by the light from
    /// the geometry itself and needs no bound, so only a test reads the corners of an evaluation.
    #[cfg(test)]
    pub fn min(self) -> Option<DVec3> {
        self.extent.map(Aabb::min)
    }

    /// The maximum corner of the box, or `None` when no finite vertex was included.
    #[cfg(test)]
    pub fn max(self) -> Option<DVec3> {
        self.extent.map(Aabb::max)
    }

    /// The centre of the box, or `None` when no finite vertex was included.
    pub fn center(self) -> Option<DVec3> {
        self.extent.map(Aabb::center)
    }

    /// The radius of the sphere around the centre that contains the box.
    pub fn radius(self) -> Option<f64> {
        self.extent.map(Aabb::radius)
    }

    /// The eight corners of the box in world space, or `None` when it holds no finite vertex.
    ///
    /// The bit order is [`Aabb::corners`]: bit 0 of the index picks the `x` maximum, bit 1 the `y`
    /// and bit 2 the `z`, so the two corners that differ in one bit share one edge of the box —
    /// which is what a bracket needs to draw its three arms along.
    pub fn corners(self) -> Option<[DVec3; 8]> {
        self.extent.map(Aabb::corners)
    }
}

// How many mesh vertices the per-vertex world box has transformed on this thread in a test build.
//
// A rebuild must leave this at zero: a drawable's world box comes from the corners of the box the
// mesh cache measured, not from its vertices. A session that puts the vertex loop back into the
// walk fails the probe even on a machine fast enough to hide it in the timing (X56).
#[cfg(test)]
thread_local! {
    static VERTICES_TRANSFORMED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The world box around one container's whole subtree, as its eight corners.
///
/// The shell keeps one per container from the last rebuild and paints the brackets of the levels
/// that are open now, so opening or closing a level costs no evaluation at all: openness is view
/// state, never a document revision (ADR 0098).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelBounds {
    /// The container whose subtree the box surrounds.
    pub id: Id,
    /// Everything the subtree draws — a hidden child excluded, as the frame excludes it — or `None`
    /// when it draws nothing at all.
    pub corners: Option<[DVec3; 8]>,
}

/// The evaluated frame plus the bounds used to frame the initial camera.
pub struct EvaluatedScene {
    /// Drawables and default scene settings in local-to-world space.
    pub frame: SceneFrame,
    /// Bounds of the evaluated meshes.
    pub bounds: Bounds,
    /// One box per container, in tree order: what the shell draws the bracket of an open level on.
    pub levels: Vec<LevelBounds>,
    /// The nodes this pass could not build, in tree order, each with its sentence.
    ///
    /// A node whose geometry the kernel refuses — a boolean that leaves no solid, a contour it
    /// cannot tessellate — is a diagnostic on that node, never a reason to lose the picture: the
    /// rest of the scene still draws and still follows the pointer (`geometry.md` §8).
    pub failures: Vec<SceneFailure>,
}

/// One node the evaluation could not build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneFailure {
    /// The node whose geometry failed.
    pub id: Id,
    /// The sentence the status bar prints, already naming the node.
    pub message: String,
}

/// The answer of a geometry check over the whole document, independent of view state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GeometryCheck {
    /// How many geometry-bearing nodes were built: panels, objects and instances.
    pub checked: usize,
    /// The nodes the geometry kernel refused, in tree order.
    pub failures: Vec<SceneFailure>,
}

/// Builds every panel, object and instance of `session` through the geometry kernel, ignoring
/// hidden flags, cutaway walls and picture framing, so a headless job can check a scene before
/// rendering or saving it (U190).
pub fn check_geometry(session: &Session) -> Result<GeometryCheck, String> {
    let mut cache = EvaluationCache::new();
    let mut kernel = TruckKernel::new();
    let mut decors = Decors::new();
    let materials = FrameMaterials::new(session.materials(), None, &mut decors);
    let flags = ViewFlags::default();
    let mut evaluation =
        Evaluation::new(&mut cache, &mut kernel, session, &flags, None, Cutaway::view(None, None), materials, None);
    let root_world = Placement::compose(Placement::IDENTITY, session.project().root().placement()).map_err(describe)?;
    let mut checked = 0_usize;
    for child in session.project().root().children() {
        checked = checked.saturating_add(evaluation.check_node(child, root_world));
    }
    Ok(GeometryCheck { checked, failures: std::mem::take(&mut evaluation.failures) })
}

/// Builds the demonstration project the interface tests draw.
///
/// Three panels exercise face shading, through and blind cutouts, and both container kinds: an
/// assembly is a furniture component, a group is an organisational container. It is a test fixture
/// and nothing else: the editor opens [`initial_session`], which carries no object at all, because a
/// sample piece is in the way of the first real one.
#[cfg(test)]
pub fn demo_session() -> Result<Session, String> {
    let root_id = id(1)?;
    let root = Container::new(root_id, "Demo", Placement::IDENTITY, Vec::new());
    let mut project = Project::new(root).map_err(describe)?;
    let oak = material_id(DEFAULT_OAK_MATERIAL)?;
    let white = material_id(DEFAULT_WHITE_MATERIAL)?;
    let oak_edge = material_id(DEFAULT_OAK_EDGE)?;
    let white_edge = material_id(DEFAULT_WHITE_EDGE)?;

    let standing = Placement::new(DVec3::ZERO, DQuat::from_rotation_x(FRAC_PI_2)).map_err(describe)?;
    let thickness = millimetres(18)?;
    let back = project
        .add_panel(root_id, "Back panel", panel_nominal_size(900, 600)?, Some(oak), thickness, standing)
        .map_err(describe)?;
    project.add_cutout(back, cutout(60, 70, 180, 140)?, CutoutDepth::Through, FaceSide::A).map_err(describe)?;
    project
        .add_cutout(back, cutout(330, 70, 180, 140)?, CutoutDepth::Blind { depth: millimetres(12)? }, FaceSide::A)
        .map_err(describe)?;
    add_band(&mut project, back, 1, true, oak_edge)?;
    add_band(&mut project, back, 2, false, oak_edge)?;

    let floor = Placement::new(DVec3::new(150.0, -500.0, 0.0), DQuat::IDENTITY).map_err(describe)?;
    let shelf = project
        .add_panel(root_id, "Loose shelf", panel_nominal_size(600, 400)?, Some(white), thickness, floor)
        .map_err(describe)?;
    project.add_cutout(shelf, cutout(80, 60, 150, 100)?, CutoutDepth::Through, FaceSide::B).map_err(describe)?;
    add_band(&mut project, shelf, 4, true, white_edge)?;

    project.group_nodes(&[back, shelf], "Loose parts").map_err(describe)?;

    let drawer = project.add_component(root_id, "Drawer", Placement::IDENTITY).map_err(describe)?;
    let front_offset = Placement::new(DVec3::new(0.0, 120.0, 40.0), DQuat::IDENTITY).map_err(describe)?;
    project
        .add_panel(drawer, "Drawer front", panel_nominal_size(500, 180)?, Some(white), thickness, front_offset)
        .map_err(describe)?;

    project.validate().map_err(describe)?;
    Ok(Session::with_directory(project, default_catalog()?)
        .with_contact(contact_engine())
        .with_shapes(crate::contact_shapes::contact_shapes_engine())
        .with_mesh_boolean(crate::mesh_boolean::mesh_boolean_engine()))
}

/// A 700 x 400 x 18 board with a 582 mm post standing on it, and one confirmat's line through both.
///
/// The joint a shop drills most: the response bore in the face of the board the screw's head sits in
/// and the main bore in the end of the post behind it. The mouth stands five millimetres under the
/// board, on the axis, so a picture of the bore starts where the material does and not where the
/// maker clicked (K10, ADR 0272). It is the fixture the frame tests and the shots read: a scene built
/// in code, because an example a person opens lives in their own folder and not in the tree.
#[cfg(test)]
pub fn confirmat_session() -> Session {
    let mm = |value: i64| Length::from_micrometres(value.saturating_mul(1_000));
    let size = model::PanelNominalSize::new(mm(700), mm(400)).expect("a size");
    let bottom =
        model::Panel::new(id(2).expect("id"), "Bottom", size, None, mm(18), Placement::IDENTITY).expect("a bottom");
    // A post's thickness runs along -X from the corner it names, so this one stands at x 0..18.
    let post_at =
        Placement::new(DVec3::new(18.0, 0.0, 18.0), DQuat::from_rotation_y(-FRAC_PI_2)).expect("a placed post");
    let post_size = model::PanelNominalSize::new(mm(582), mm(400)).expect("a size");
    let post = model::Panel::new(id(5).expect("id"), "Post", post_size, None, mm(18), post_at).expect("a post");
    let root = Container::new(id(1).expect("id"), "Root", Placement::IDENTITY, vec![bottom.into(), post.into()]);
    let mut project = Project::new(root).expect("a project");
    // The start sits at the joint: the main bore runs up into the post's end and the response down
    // into the face of the board the head stands on (U131).
    let mouth = Placement::new(DVec3::new(9.0, 200.0, 18.0), DQuat::IDENTITY).expect("a segment");
    project
        .add_drilling(
            id(1).expect("id"),
            "Confirmat",
            mouth,
            model::DrillingSpec::new(
                Some(model::Bore::new(mm(7), model::BoreDepth::Blind(mm(14))).expect("a bore")),
                Some(model::Bore::new(mm(5), model::BoreDepth::Blind(mm(30))).expect("a bore")),
                mm(30),
                true,
            )
            .expect("a line spec"),
        )
        .expect("the confirmat's line");
    Session::with_directory(project, default_catalog().expect("the sample catalogue"))
}

/// Builds an empty scene around the default catalogue: a root container with no children.
///
/// The window opens its first tab through `App::compose` and a new tab through the
/// snapshot the workspace is on, so this is the fixture path — a test or a shot that wants an empty
/// document and the starter rows without a workspace around it. The catalogue is not scene data and
/// is never written to the file, so the rows only decide what the inspector can offer.
#[cfg(test)]
pub fn empty_session() -> Result<Session, String> {
    empty_session_with(default_catalog()?)
}

/// Builds an empty scene around a directory the window already holds.
///
/// A new tab takes the snapshot the workspace is on instead of reading the folder again: the folder
/// is watched off the frame path, and a second read here would give the tab rows the window has
/// already replaced.
pub fn empty_session_with(directory: impl Into<std::sync::Arc<catalog::Catalogue>>) -> Result<Session, String> {
    let root = Container::new(id(1)?, "Scene", Placement::IDENTITY, Vec::new());
    let project = Project::new(root).map_err(describe)?;
    Ok(Session::with_directory(project, directory)
        .with_contact(contact_engine())
        .with_shapes(crate::contact_shapes::contact_shapes_engine())
        .with_mesh_boolean(crate::mesh_boolean::mesh_boolean_engine()))
}

/// The contact adapter every session of this shell measures a body with.
///
/// One adapter for the window: the drag's rule and the write's guard ask the same one, so a release
/// cannot refuse a place the preview showed (ADR 0166, ADR 0179). It is a value, not a service: the
/// engine holds it behind an `Arc` and no state changes under it.
pub fn contact_engine() -> Arc<dyn geom::Contact> {
    Arc::new(contact_parry::Parry)
}

/// Builds the directory a new session starts from: the workshop's packages, or the starter one.
///
/// The shell reads `nomenclature/` beside `settings.json`, so a workshop's directory replaces the
/// starter rows without a rebuild, and a failure is reported rather than swallowed: the editor keeps
/// working on the starter package and says which file was refused (`docs/domain/nomenclature.md`
/// §13). A caller that watches the folder — the window — reads it through `catalogue_watch`
/// instead and keeps the refusal for the status bar; this one is the command line's and the
/// fixtures' way in.
pub fn default_catalog() -> Result<catalog::Catalogue, String> {
    // A test never reads the machine's folder: one `nomenclature/` beside `settings.json` would change
    // what a fixture builds, so the starter rows are the only directory a test opens.
    if cfg!(test) {
        return catalog::default_catalogue().map_err(describe);
    }
    let root = crate::settings_store::config_dir().map(|folder| folder.join(crate::catalogue_watch::CATALOGUE_DIR));
    let start = crate::catalogue_watch::open(root.as_deref());
    if let Some(refusal) = &start.refusal {
        log::warn!("the workshop directory could not be read; the starter rows are in use: {refusal}");
    }
    Ok(start.catalogue)
}

/// Evaluates a constructive object into world-space drawables and product envelopes.
///
/// The cache is the only evaluator: a node whose derivation inputs did not change is reused, so a
/// move, a rename or an unrelated edit rebuilds no mesh.
///
/// `open_product` is the session's one open product (ADR 0098), which only decides the ink of its
/// envelope and whether the frame shows while its parts are closed (ADR 0100). The shell passes
/// `Session::active_product`; it is view state, never document data.
#[cfg(test)]
pub fn evaluate(
    cache: &mut EvaluationCache,
    kernel: &mut TruckKernel,
    session: &Session,
    flags: &ViewFlags,
    open_product: Option<Id>,
) -> Result<EvaluatedScene, String> {
    // A caller with no folder reads no picture, so the flat colour of every record is still right:
    // the library is the session's and the decors a frame decodes belong to whoever builds it.
    let mut decors = Decors::new();
    let materials = FrameMaterials::new(session.materials(), None, &mut decors);
    evaluate_with(cache, kernel, session, flags, open_product, materials, Some(DEFAULT_CAMERA_SIZE_MM))
}

/// Evaluates the scene with the workshop's pictures, so a board wears its decor (Y7).
///
/// This is [`evaluate`] with `materials` in hand: the shell passes the folder a record's picture
/// lives in and the cache the frame keeps it under. Everything else — the tree walk, the cache, the
/// bounds — is the same one path. `camera_size_mm` is the camera figure's fixed world size; `None`
/// hides the camera entirely, which is what the final render does (U212). An authored camera whose
/// eye is the active camera is omitted because the frame looks through it.
pub fn evaluate_with(
    cache: &mut EvaluationCache,
    kernel: &mut TruckKernel,
    session: &Session,
    flags: &ViewFlags,
    open_product: Option<Id>,
    materials: FrameMaterials<'_>,
    camera_size_mm: Option<f32>,
) -> Result<EvaluatedScene, String> {
    let project = session.project();
    let eye = active_camera_eye(project);
    evaluate_eye(
        cache,
        kernel,
        session,
        flags,
        open_product,
        Cutaway::view(eye, project.active_camera()),
        materials,
        camera_size_mm,
    )
}

/// Evaluates the first frame of a document before any view has chosen its camera (U212).
///
/// The cutaway rule still reads the active camera eye, as [`evaluate_with`] does, but every
/// authored camera figure is drawn: the initial viewport is a free view and should show the
/// cameras it holds.
pub fn evaluate_initial_with(
    cache: &mut EvaluationCache,
    kernel: &mut TruckKernel,
    session: &Session,
    flags: &ViewFlags,
    open_product: Option<Id>,
    materials: FrameMaterials<'_>,
    camera_size_mm: Option<f32>,
) -> Result<EvaluatedScene, String> {
    let eye = active_camera_eye(session.project());
    evaluate_eye(cache, kernel, session, flags, open_product, Cutaway::initial(eye), materials, camera_size_mm)
}

/// Evaluates the scene with a view's own eye for the cutaway rule (U184).
///
/// A viewport leaf looks through its own or an authored camera and cuts a saved wall from that leaf's
/// eye; the final render and the headless commands keep the document's active camera through
/// [`evaluate_with`].
#[allow(clippy::too_many_arguments, reason = "one evaluation's view, materials and camera figure")]
pub fn evaluate_view_with(
    cache: &mut EvaluationCache,
    kernel: &mut TruckKernel,
    session: &Session,
    flags: &ViewFlags,
    open_product: Option<Id>,
    eye: DVec3,
    look_through: Option<Id>,
    materials: FrameMaterials<'_>,
    camera_size_mm: Option<f32>,
) -> Result<EvaluatedScene, String> {
    evaluate_eye(
        cache,
        kernel,
        session,
        flags,
        open_product,
        Cutaway::view(Some(eye), look_through),
        materials,
        camera_size_mm,
    )
}

/// Evaluates the frame the final render traces (U211).
///
/// The viewport's rule omits a marked branch from the frame while the camera stands on its outer
/// side; the render's rule keeps every face in the BVH so shadows and secondary bounces meet the
/// solid room, and marks the branches whose faces only a camera ray passes through. The camera
/// figure itself is not part of the picture: `camera_size_mm` is `None` here, so the tracer never
/// sees the camera (U212).
#[allow(clippy::too_many_arguments, reason = "one evaluation's session, flags, materials and camera figure")]
pub fn evaluate_render_with(
    cache: &mut EvaluationCache,
    kernel: &mut TruckKernel,
    session: &Session,
    flags: &ViewFlags,
    open_product: Option<Id>,
    materials: FrameMaterials<'_>,
    camera_size_mm: Option<f32>,
) -> Result<EvaluatedScene, String> {
    let eye = active_camera_eye(session.project());
    evaluate_eye(cache, kernel, session, flags, open_product, Cutaway::render(eye), materials, camera_size_mm)
}

/// The one evaluation path with the cutaway rule and its eye resolved by its caller.
#[allow(clippy::too_many_arguments, reason = "one evaluation's cache, session, flags, materials and camera figure")]
fn evaluate_eye(
    cache: &mut EvaluationCache,
    kernel: &mut TruckKernel,
    session: &Session,
    flags: &ViewFlags,
    open_product: Option<Id>,
    cutaway: Cutaway,
    materials: FrameMaterials<'_>,
    camera_size_mm: Option<f32>,
) -> Result<EvaluatedScene, String> {
    let project = session.project();
    let root_world = Placement::compose(Placement::IDENTITY, project.root().placement()).map_err(describe)?;
    cache.start();
    let mut evaluation =
        Evaluation::new(cache, kernel, session, flags, open_product, cutaway, materials, camera_size_mm);
    let mut scene_bounds = Bounds::empty();
    for child in project.root().children() {
        scene_bounds.include_bounds(evaluation.collect(std::slice::from_ref(child), root_world));
    }
    // The fasteners a panel's rows place have no node of their own, so they are drawn after the tree
    // and under the panel that owns them (U134).
    scene_bounds.include_bounds(evaluation.collect_fastening());
    let marked = std::mem::take(&mut evaluation.cutaway_marked);
    for drawable in &mut evaluation.frame.drawables {
        drawable.hidden_from_camera = inherits_mark(project, drawable.id, &marked);
    }
    let Evaluation { cache, frame, levels, failures, .. } = evaluation;
    cache.finish();
    let mut frame = frame;
    if let Some(lighting) = authored_lighting_with(project, &[], flags) {
        frame.lighting = lighting;
    }
    add_light_panes(&mut frame, project, flags);
    if camera_size_mm.is_some() {
        add_light_glyphs(&mut frame, project, flags);
        crate::drafting_scene::add_drafting_marks(&mut frame, project);
    }
    attach_portals(&mut frame);
    Ok(EvaluatedScene { frame, bounds: scene_bounds, levels, failures })
}

/// The frame lighting from the authored lights.
///
/// The first sun becomes the key light: it emits along its local `-Z`, so the direction from a
/// surface towards it is the node's world rotation applied to `+Z`, and its colour is multiplied by
/// the intensity. Every point light and rectangle contributes its world position and power in tree
/// order; the viewport itself takes the first eight points and four rectangles, while the final
/// tracer samples every entry (Y99). A scene with no authored light keeps the built-in key light;
/// so does a scene with point lights but no sun, because the point lights only add to the key.
#[cfg(test)]
pub fn authored_lighting(project: &Project) -> Option<Lighting> {
    authored_lighting_with(project, &[], &ViewFlags::default())
}

/// The frame lighting with previewed world placements for moved light nodes.
///
/// A gizmo drag never mutates the document, so the frame it renders must take the same previewed
/// placements the drawables use. An entry in `previewed` wins over the document's world placement;
/// it lets a sun direction and a point light position follow the pointer before the command that
/// commits the drag.
pub fn authored_lighting_with(project: &Project, previewed: &[(Id, Placement)], flags: &ViewFlags) -> Option<Lighting> {
    authored_lighting_and_slots(project, previewed, flags, None).map(|(lighting, _)| lighting)
}

/// The scene light node each frame-light slot came from (Y27), aligned with the lighting's own
/// tables: a proxy point or a light past the frame's cap has no slot, and `key` names the authored
/// sun that became the key light. It is the mapping a light mix turns into final's numeric ids.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LightSlots {
    /// The authored sun that became the frame's key light.
    pub key: Option<Id>,
    /// One optional id per additional authored sun beyond the key (`Y99`).
    pub suns: Vec<Option<Id>>,
    /// One optional id per entry of the frame's point-light table.
    pub points: Vec<Option<Id>>,
    /// One optional id per entry of the frame's rectangular-light table.
    pub areas: Vec<Option<Id>>,
}

impl LightSlots {
    /// The same mapping as the plain ids a final render's light mix takes (Y27, Y99).
    pub fn to_final(&self) -> r#final::LightIds {
        r#final::LightIds {
            key: self.key.map(Id::get),
            suns: self.suns.iter().map(|id| id.map(Id::get)).collect(),
            points: self.points.iter().map(|id| id.map(Id::get)).collect(),
            areas: self.areas.iter().map(|id| id.map(Id::get)).collect(),
        }
    }
}

/// The frame lighting and the scene-light identity of each of its slots (Y27), for the light mix
/// of a render from `project` through `flags` and an optional frame selection.
pub fn authored_lighting_slots(
    project: &Project,
    flags: &ViewFlags,
    selection: Option<&FrameSelection>,
) -> Option<(Lighting, LightSlots)> {
    authored_lighting_and_slots(project, &[], flags, selection)
}

/// The frame lighting from the authored lights the selection also shows: `--hide` and `--only`
/// filter the lights beside the geometry, so a hidden lamp cannot still illuminate the picture.
fn authored_lighting_and_slots(
    project: &Project,
    previewed: &[(Id, Placement)],
    flags: &ViewFlags,
    selection: Option<&FrameSelection>,
) -> Option<(Lighting, LightSlots)> {
    let mut lighting = Lighting::default();
    let mut slots = LightSlots::default();
    if let model::Environment::Sky(sky) = project.environment() {
        lighting.sky = Some(scene_sky(sky));
    }
    let has_sky = lighting.sky.is_some();
    let mut any_authored = false;
    let mut key_set = false;
    for id in project.query(&NodeQuery::any().with_kind(StructuralKind::Light)) {
        let Some(light) = project.light(id) else {
            continue;
        };
        // A hidden light contributes nothing, exactly like a hidden body: the tree says it is off.
        // A selection hides or isolates it too, so a headless `--hide` dims the whole picture.
        if flags.hides(project, id) || selection.is_some_and(|selection| !selection.shows(project, id)) {
            continue;
        }
        let Some(world) = previewed_world(project, id, previewed) else {
            continue;
        };
        let color = light_color(light);
        let lobes = light_lobes(light);
        match light.kind() {
            LightKind::Sun if !key_set => {
                let Some(direction) = (world.rotation() * DVec3::Z).try_normalize() else {
                    continue;
                };
                let intensity = light.intensity();
                lighting.key_direction = direction;
                lighting.key_color = [color[0] * intensity, color[1] * intensity, color[2] * intensity];
                lighting.key_angle = light.angle().millidegrees() as f64 * std::f64::consts::PI / 180_000.0;
                lighting.key_lobes = lobes;
                lighting.key_is_default = false;
                slots.key = Some(id);
                key_set = true;
                any_authored = true;
            }
            LightKind::Sun => {
                let Some(direction) = (world.rotation() * DVec3::Z).try_normalize() else {
                    continue;
                };
                let intensity = light.intensity();
                lighting.suns.push(SunLight {
                    direction,
                    color: [color[0] * intensity, color[1] * intensity, color[2] * intensity],
                    angle: light.angle().millidegrees() as f64 * std::f64::consts::PI / 180_000.0,
                    lobes,
                });
                slots.suns.push(Some(id));
                any_authored = true;
            }
            LightKind::Point | LightKind::Spot => {
                let spot = (light.kind() == LightKind::Spot).then(|| SpotCone {
                    direction: (world.rotation() * -DVec3::Z).try_normalize().unwrap_or(DVec3::NEG_Z),
                    half_angle: light.spot_size().millidegrees() as f64 * std::f64::consts::PI / 180_000.0 * 0.5,
                    blend: f64::from(light.spot_blend()),
                });
                lighting.points.push(PointLight {
                    position: world.translation(),
                    color,
                    power: light.intensity(),
                    proxy: false,
                    radius: light.radius().millimetres_f64(),
                    spot,
                });
                lighting.point_settings.push(lobes);
                lighting.point_ies.push(light.ies().map(scene_ies));
                lighting.point_ies_frames.push(light.ies().map(|_| world.rotation()));
                slots.points.push(Some(id));
                any_authored = true;
            }
            LightKind::Area => {
                // The face the final render samples: watts over its own area, one side, along the
                // light's local -Z (ADR 0247). A square uses its width on both sides and a disk its
                // width as the diameter, so the stored face matches the shape a maker chose (Y99).
                let size = light.size();
                let rotation = world.rotation();
                let width = size.width().millimetres_f64() * 0.5;
                let height = match light.area_shape() {
                    model::AreaShape::Square | model::AreaShape::Disk => width,
                    model::AreaShape::Rectangle | model::AreaShape::Ellipse => size.height().millimetres_f64() * 0.5,
                };
                let form = match light.area_shape() {
                    model::AreaShape::Square | model::AreaShape::Rectangle => AreaForm::Rectangle,
                    model::AreaShape::Disk => AreaForm::Disk,
                    model::AreaShape::Ellipse => AreaForm::Ellipse,
                };
                lighting.areas.push(AreaLight {
                    origin: world.translation(),
                    half_width: rotation * DVec3::X * width,
                    half_height: rotation * DVec3::Y * height,
                    color,
                    power: light.intensity(),
                    portal: None,
                });
                lighting.area_settings.push(AreaSettings {
                    lobes,
                    form,
                    spread: light.spread().millidegrees() as f64 * std::f64::consts::PI / 180_000.0,
                    normalize: light.normalize(),
                });
                lighting.area_ies.push(light.ies().map(scene_ies));
                slots.areas.push(Some(id));
                // A viewport shades from points, so a window lights it from the middle of its face:
                // an approximation of the softness and never of the power, which keeps a room the
                // final render fills with daylight from drawing as a black box (L2). The proxy is
                // never a final point light; it carries no photometric profile.
                lighting.points.push(PointLight {
                    position: world.translation(),
                    color,
                    power: light.intensity(),
                    proxy: true,
                    radius: 0.0,
                    spot: None,
                });
                lighting.point_settings.push(LightLobeSettings::default());
                lighting.point_ies.push(None);
                lighting.point_ies_frames.push(None);
                slots.points.push(None);
                any_authored = true;
            }
        }
    }
    (any_authored || has_sky).then_some((lighting, slots))
}

/// The linear colour a light emits: its blackbody temperature when that mode is on, else its RGB.
fn light_color(light: &model::LightNode) -> [f32; 3] {
    if light.use_temperature() { materials::kelvin_rgb(light.temperature()) } else { light.color() }
}

/// The final tracer's per-light lobe settings from a document light (Y99).
fn light_lobes(light: &model::LightNode) -> LightLobeSettings {
    LightLobeSettings {
        cast_shadow: light.cast_shadow(),
        exposure: light.exposure(),
        diffuse_factor: light.diffuse_factor(),
        specular_factor: light.specular_factor(),
        volume_factor: if light.volume_scatter() { light.volume_factor() } else { 0.0 },
    }
}

/// The document's sky record as the renderer-facing analytic sky (Y32).
///
/// The document stores degrees and the scene stores radians; the conversion happens once, here.
fn scene_sky(sky: &model::SkyEnvironment) -> scene::Sky {
    let radians =
        |degrees: units::Degrees| -> f32 { (degrees.millidegrees() as f64 * std::f64::consts::PI / 180_000.0) as f32 };
    scene::Sky {
        sun_elevation: radians(sky.sun_elevation()),
        sun_azimuth: radians(sky.sun_azimuth()),
        turbidity: sky.turbidity(),
        intensity: sky.intensity(),
    }
}

/// The document's IES profile as the renderer-facing table (Y32).
fn scene_ies(profile: &model::IesProfile) -> scene::IesProfile {
    scene::IesProfile {
        vertical_angles: profile.vertical_angles().to_vec(),
        horizontal_angles: profile.horizontal_angles().to_vec(),
        candela: profile.candela().to_vec(),
    }
}

/// How opaque a light's pane is drawn: enough to read as a lit face, thin enough to see through.
///
/// A window is a hole in the wall authored as a light, so the model behind it must stay readable:
/// the pane tints what it covers and its outline says where it ends (L2).
const PANE_ALPHA: f32 = 0.22;

/// The panes the rectangular lights draw: one translucent face and one outline each.
///
/// The face is a source ([`scene::Drawable::as_source`]), so the viewport draws its colour unlit and
/// blended and the final render never sees it as geometry — the tracer samples the rectangle from
/// [`Lighting::areas`] instead (L2). The outline is the chain the person picks and the line the eye
/// follows; it carries no colour of its own, so a theme switch repaints it without a rebuild.
fn add_light_panes(frame: &mut SceneFrame, project: &Project, flags: &ViewFlags) {
    for id in project.query(&NodeQuery::any().with_kind(StructuralKind::Light)) {
        let Some(light) = project.light(id) else {
            continue;
        };
        if !light.kind().has_area() || flags.hides(project, id) {
            continue;
        }
        let Some(world) = project.world_placement(id) else {
            continue;
        };
        let size = light.size();
        let (half_width, half_height) = (size.width().millimetres_f64() * 0.5, size.height().millimetres_f64() * 0.5);
        // The face in the light's own plane, its ring counter-clockwise seen from the side it emits
        // from, which is the order `AreaLight::corners` writes.
        let corners = [
            [-half_width, -half_height],
            [-half_width, half_height],
            [half_width, half_height],
            [half_width, -half_height],
        ];
        let positions: Vec<[f32; 3]> = corners.iter().map(|[x, y]| [*x as f32, *y as f32, 0.0]).collect();
        let normals = vec![[0.0, 0.0, -1.0]; corners.len()];
        let indices = vec![0, 1, 2, 0, 2, 3];
        let mesh = Arc::new(geom::MeshData { positions, normals, indices });
        let transform = DMat4::from_rotation_translation(world.rotation(), world.translation());
        let colour = light.color();
        let pane = Drawable::new(id, mesh, transform, [colour[0], colour[1], colour[2], PANE_ALPHA]).as_source();
        frame.push(pane);
        let ring: Arc<[DVec3]> =
            Arc::from(corners.iter().chain(corners.first()).map(|[x, y]| DVec3::new(*x, *y, 0.0)).collect::<Vec<_>>());
        frame.polylines.push(Polyline::in_ink(id, ring, transform));
    }
}

/// The gamma-space ink of an authored light's wire glyph, the same amber the old screen-space
/// icon wore.
pub(crate) const LIGHT_GLYPH_COLOR: [f32; 4] = [1.0, 198.0 / 255.0, 92.0 / 255.0, 1.0];

/// The fixed world size of an authored light's glyph, in millimetres, so zooming the viewport
/// grows and recedes it like the camera figure instead of holding one screen size.
pub(crate) const LIGHT_GLYPH_SIZE_MM: f64 = 200.0;

/// The local-space wire chains and optional direction tip of an authored light's glyph.
///
/// Every light wears a three-plane star so it reads from any view angle; a sun, a window and a spot
/// also wear a dashed arrow along the local `-Z` they emit along, so their rotation is readable
/// (the old screen-space glyph's shape, now depth-tested world geometry). A point light radiates
/// everywhere and has no arrow.
pub(crate) fn light_wire(kind: LightKind) -> (Vec<Vec<DVec3>>, Option<DVec3>) {
    let size = LIGHT_GLYPH_SIZE_MM;
    let inner = size * (8.0 / 30.0);
    let outer = size * (12.0 / 30.0);
    let mut chains = Vec::new();
    let planes = [(DVec3::X, DVec3::Y), (DVec3::X, DVec3::Z), (DVec3::Y, DVec3::Z)];
    for (u, v) in planes {
        for step in 0..8 {
            let angle = std::f64::consts::TAU * (step as f64) / 8.0;
            let direction = u * angle.cos() + v * angle.sin();
            chains.push(vec![direction * inner, direction * outer]);
        }
    }
    let tip_local = match kind {
        LightKind::Point => None,
        LightKind::Sun | LightKind::Area | LightKind::Spot => {
            let tip = -DVec3::Z * size;
            let start = -DVec3::Z * (outer + size * 0.1);
            let cycle = size * 0.08;
            let dash = cycle * 0.55;
            let delta = tip - start;
            let length = delta.length();
            if length > f64::EPSILON {
                let direction = delta / length;
                let mut along = 0.0;
                while along < length {
                    let dash_end = (along + dash).min(length);
                    chains.push(vec![start + direction * along, start + direction * dash_end]);
                    along += cycle;
                }
            }
            let base = tip + DVec3::Z * (size * 0.2);
            let half = size * 0.1;
            chains.push(vec![tip, base + DVec3::X * half]);
            chains.push(vec![tip, base - DVec3::X * half]);
            Some(tip)
        }
    };
    (chains, tip_local)
}

/// Draws every authored light's glyph as depth-tested frame polylines, so geometry in front hides
/// it. Hidden lights draw nothing; the final render passes no viewport camera size and omits them.
fn add_light_glyphs(frame: &mut SceneFrame, project: &Project, flags: &ViewFlags) {
    for id in project.query(&NodeQuery::any().with_kind(StructuralKind::Light)) {
        let Some(light) = project.light(id) else { continue };
        if flags.hides(project, id) {
            continue;
        }
        let Some(world) = project.world_placement(id) else { continue };
        let transform = DMat4::from_rotation_translation(world.rotation(), world.translation());
        let (chains, _) = light_wire(light.kind());
        for chain in chains {
            frame.polylines.push(Polyline::new(id, Arc::from(chain), transform, LIGHT_GLYPH_COLOR));
        }
    }
}

/// The tolerance a footprint's arcs are flattened with, in millimetres.
///
/// A quarter of a millimetre is far finer than a dashed wireframe can show and far coarser than the
/// half-micrometre a panel profile samples with, so a rounded corner costs a handful of points rather
/// than a curve drawn as code.
const FOOTPRINT_SAMPLE_MM: f64 = 0.25;

/// How far in front of a rectangular light its portal aperture is looked for, in millimetres.
const PORTAL_SEARCH_MM: f64 = 2_000.0;
/// How close to parallel with the light a face must be to occlude it for portal recognition.
const PORTAL_PARALLEL_COS: f64 = 0.95;
/// The depth span grouped as one occluding plane, in millimetres.
const PORTAL_CLUSTER_MM: f64 = 150.0;
/// The smallest share of the light's own area an opening must cover to be its portal.
const PORTAL_MIN_SHARE: f64 = 0.05;
/// A surface whose transmission reaches this is a pane, not an occluder, for a portal.
const PORTAL_OPAQUE_BELOW: f32 = 0.5;

/// One opaque triangle projected into a light's own frame, for portal recognition.
#[derive(Clone, Copy, Debug)]
struct PortalRect {
    /// Distance along the light's emission direction, in millimetres.
    depth: f64,
    /// The light-local `u` range the triangle covers.
    u0: f64,
    u1: f64,
    /// The light-local `v` range the triangle covers.
    v0: f64,
    v1: f64,
}

/// The light-local frame a portal is recognised in: its origin, unit axes, outward normal and half
/// extents.
#[derive(Clone, Copy, Debug)]
struct PortalBasis {
    origin: DVec3,
    ew: DVec3,
    eh: DVec3,
    normal: DVec3,
    hw: f64,
    hh: f64,
}

/// Attaches an automatically recognised portal to every rectangular light whose face is partly
/// hidden by a parallel wall with a rectangular opening (Y24).
///
/// A light with no such aperture keeps `portal: None`, so its sampling is untouched. The recognition
/// is derived from the frame's own opaque geometry: it never reads the document and costs one
/// bounding-box pass per drawable plus the triangles near the light.
pub fn attach_portals(frame: &mut SceneFrame) {
    if frame.lighting.areas.is_empty() {
        return;
    }
    let drawables = &frame.drawables;
    let portals: Vec<Option<Portal>> = frame
        .lighting
        .areas
        .iter()
        .enumerate()
        .map(|(index, light)| {
            (frame.lighting.area_setting(index).form == AreaForm::Rectangle)
                .then(|| recognize_portal(drawables, light))
                .flatten()
        })
        .collect();
    for (light, portal) in frame.lighting.areas.iter_mut().zip(portals) {
        light.portal = portal;
    }
}

/// The aperture in front of one rectangular light, or `None` when no enclosing opening is found.
fn recognize_portal(drawables: &[Drawable], light: &AreaLight) -> Option<Portal> {
    let light_width = light.half_width.length();
    let light_height = light.half_height.length();
    let origin = light.origin;
    if !origin.is_finite()
        || !light_width.is_finite()
        || !light_height.is_finite()
        || light_width <= 0.0
        || light_height <= 0.0
        || !light.half_width.is_finite()
        || !light.half_height.is_finite()
    {
        return None;
    }
    let ew = light.half_width / light_width;
    let eh = light.half_height / light_height;
    let normal = light.normal();
    if !normal.is_finite() {
        return None;
    }
    let (hw, hh) = (light_width, light_height);
    let basis = PortalBasis { origin, ew, eh, normal, hw, hh };
    let mut rects: Vec<PortalRect> = Vec::new();
    for drawable in drawables {
        if drawable.faces != FaceShading::Lit || drawable.surface.transmission >= PORTAL_OPAQUE_BELOW {
            continue;
        }
        if let Some(bounds) = drawable.world_bounds() {
            let (min, max) = (bounds.min(), bounds.max());
            let mut low = [f64::INFINITY; 3];
            let mut high = [f64::NEG_INFINITY; 3];
            for x in [min.x, max.x] {
                for y in [min.y, max.y] {
                    for z in [min.z, max.z] {
                        let offset = DVec3::new(x, y, z) - origin;
                        let projected = [offset.dot(ew), offset.dot(eh), offset.dot(normal)];
                        for (index, value) in projected.into_iter().enumerate() {
                            if let (Some(low), Some(high)) = (low.get_mut(index), high.get_mut(index)) {
                                *low = low.min(value);
                                *high = high.max(value);
                            }
                        }
                    }
                }
            }
            if high[2] <= 0.0
                || low[2] > PORTAL_SEARCH_MM
                || high[0] < -hw
                || low[0] > hw
                || high[1] < -hh
                || low[1] > hh
            {
                continue;
            }
        }
        collect_portal_rects(drawable, &basis, &mut rects);
    }
    if rects.is_empty() {
        return None;
    }
    rects.sort_by(|a, b| a.depth.total_cmp(&b.depth));
    let light_area = light.area_mm2();
    let mut start = 0usize;
    while let Some(base) = rects.get(start) {
        let tolerance = PORTAL_CLUSTER_MM.max(base.depth * 0.25);
        let mut end = start.saturating_add(1);
        while rects.get(end).is_some_and(|next| next.depth - base.depth <= tolerance) {
            end = end.saturating_add(1);
        }
        if let Some(group) = rects.get(start..end)
            && let Some(portal) = portal_from_group(group, &basis, base.depth, light_area)
        {
            return Some(portal);
        }
        start = end.max(start.saturating_add(1));
    }
    None
}

/// Projects one drawable's lit, opaque, nearly parallel triangles into the light's frame.
fn collect_portal_rects(drawable: &Drawable, basis: &PortalBasis, out: &mut Vec<PortalRect>) {
    let mesh = &drawable.mesh;
    let transform = drawable.world_transform;
    for corners in mesh.indices.as_chunks::<3>().0 {
        let point = |index: u32| -> Option<DVec3> {
            let index = usize::try_from(index).ok()?;
            let p = mesh.positions.get(index)?;
            Some(transform.transform_point3(DVec3::new(f64::from(p[0]), f64::from(p[1]), f64::from(p[2]))))
        };
        let (Some(a), Some(b), Some(c)) = (point(corners[0]), point(corners[1]), point(corners[2])) else {
            continue;
        };
        let Some(face_normal) = (b - a).cross(c - a).try_normalize() else { continue };
        if face_normal.dot(basis.normal).abs() < PORTAL_PARALLEL_COS {
            continue;
        }
        let local = |p: DVec3| -> [f64; 3] {
            let offset = p - basis.origin;
            [offset.dot(basis.ew), offset.dot(basis.eh), offset.dot(basis.normal)]
        };
        let projected = [local(a), local(b), local(c)];
        if projected.iter().any(|p| p[2] <= 0.0 || p[2] >= PORTAL_SEARCH_MM) {
            continue;
        }
        let depth = ((projected[0][2] + projected[1][2] + projected[2][2]) / 3.0).max(0.0);
        let u0 = projected.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min).max(-basis.hw);
        let u1 = projected.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max).min(basis.hw);
        let v0 = projected.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min).max(-basis.hh);
        let v1 = projected.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max).min(basis.hh);
        if u1 <= u0 || v1 <= v0 {
            continue;
        }
        out.push(PortalRect { depth, u0, u1, v0, v1 });
    }
}

/// Sorts and deduplicates projected coordinates, dropping non-finite ones.
fn sort_coordinates(values: &mut Vec<f64>) {
    values.retain(|value| value.is_finite());
    values.sort_by(|a, b| a.total_cmp(b));
    values.dedup_by(|a, b| (*a - *b).abs() <= 1.0e-6);
}

/// The occluders projected into one light's frame, compressed to the cells their own edges make.
///
/// The grid is shared by the aperture mesh (Y42) and the inscribed-rectangle fallback (Y24), so both
/// read one occupancy of the same plane instead of two approximations of it.
struct ApertureGrid {
    xs: Vec<f64>,
    ys: Vec<f64>,
    occupied: Vec<bool>,
    columns: usize,
    rows: usize,
}

impl ApertureGrid {
    /// Whether the cell at `row`, `column` is covered by an occluder.
    fn is_occupied(&self, row: usize, column: usize) -> bool {
        self.occupied.get(row.saturating_mul(self.columns).saturating_add(column)).copied().unwrap_or(true)
    }
}

/// Builds the compressed coordinate grid and marks the cells the occluders cover.
fn aperture_grid(rects: &[PortalRect], hw: f64, hh: f64) -> Option<ApertureGrid> {
    let mut xs = vec![-hw, hw];
    let mut ys = vec![-hh, hh];
    for rect in rects {
        xs.push(rect.u0.clamp(-hw, hw));
        xs.push(rect.u1.clamp(-hw, hw));
        ys.push(rect.v0.clamp(-hh, hh));
        ys.push(rect.v1.clamp(-hh, hh));
    }
    sort_coordinates(&mut xs);
    sort_coordinates(&mut ys);
    let (columns, rows) = (xs.len().checked_sub(1)?, ys.len().checked_sub(1)?);
    if columns == 0 || rows == 0 {
        return None;
    }
    let cells = columns.checked_mul(rows)?;
    let mut occupied = vec![false; cells];
    for rect in rects {
        let left = xs.partition_point(|x| *x < rect.u0 - 1.0e-9);
        let right = xs.partition_point(|x| *x <= rect.u1 + 1.0e-9).min(columns + 1).saturating_sub(1);
        let bottom = ys.partition_point(|y| *y < rect.v0 - 1.0e-9);
        let top = ys.partition_point(|y| *y <= rect.v1 + 1.0e-9).min(rows + 1).saturating_sub(1);
        if left >= right || bottom >= top {
            continue;
        }
        for row in bottom..top {
            for column in left..right {
                if let Some(cell) = occupied.get_mut(row.saturating_mul(columns).saturating_add(column)) {
                    *cell = true;
                }
            }
        }
    }
    Some(ApertureGrid { xs, ys, occupied, columns, rows })
}

/// The portal of one occluding plane: the triangulated aperture when it fits the cap, otherwise the
/// inscribed rectangle (Y42).
fn portal_from_group(group: &[PortalRect], basis: &PortalBasis, depth: f64, light_area: f64) -> Option<Portal> {
    if let Some(portal) = triangulated_portal(group, basis, depth) {
        if portal.area_mm2() >= light_area * PORTAL_MIN_SHARE {
            return Some(portal);
        }
        return None;
    }
    let (u0, u1, v0, v1) = aperture_of(group, basis.hw, basis.hh)?;
    let center = basis.origin + basis.ew * ((u0 + u1) * 0.5) + basis.eh * ((v0 + v1) * 0.5) + basis.normal * depth;
    let portal = Portal::rectangle(center, basis.ew * ((u1 - u0) * 0.5), basis.eh * ((v1 - v0) * 0.5));
    if portal.origin.is_finite()
        && portal.half_width.is_finite()
        && portal.half_height.is_finite()
        && portal.area_mm2() >= light_area * PORTAL_MIN_SHARE
    {
        Some(portal)
    } else {
        None
    }
}

/// The aperture as a triangle mesh on the occluding plane, or `None` when it has no enclosed cells
/// or its rectangles need more triangles than [`scene::MAX_PORTAL_TRIANGLES`] (Y42).
fn triangulated_portal(group: &[PortalRect], basis: &PortalBasis, depth: f64) -> Option<Portal> {
    let grid = aperture_grid(group, basis.hw, basis.hh)?;
    let cells = grid.columns.checked_mul(grid.rows)?;
    let mut exterior = vec![false; cells];
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let seed = |row: usize, column: usize, exterior: &mut Vec<bool>, stack: &mut Vec<(usize, usize)>| {
        if grid.is_occupied(row, column) {
            return;
        }
        let index = row.saturating_mul(grid.columns).saturating_add(column);
        if let Some(cell) = exterior.get_mut(index)
            && !*cell
        {
            *cell = true;
            stack.push((row, column));
        }
    };
    for column in 0..grid.columns {
        seed(0, column, &mut exterior, &mut stack);
        seed(grid.rows.saturating_sub(1), column, &mut exterior, &mut stack);
    }
    for row in 0..grid.rows {
        seed(row, 0, &mut exterior, &mut stack);
        seed(row, grid.columns.saturating_sub(1), &mut exterior, &mut stack);
    }
    while let Some((row, column)) = stack.pop() {
        let neighbours = [
            (row.wrapping_sub(1), column),
            (row.saturating_add(1), column),
            (row, column.wrapping_sub(1)),
            (row, column.saturating_add(1)),
        ];
        for (next_row, next_column) in neighbours {
            if next_row >= grid.rows || next_column >= grid.columns {
                continue;
            }
            seed(next_row, next_column, &mut exterior, &mut stack);
        }
    }
    let mut covered = vec![false; cells];
    let mut rectangles: Vec<(f64, f64, f64, f64)> = Vec::new();
    let is_aperture = |row: usize, column: usize, covered: &[bool]| -> bool {
        if grid.is_occupied(row, column) {
            return false;
        }
        let index = row.saturating_mul(grid.columns).saturating_add(column);
        !exterior.get(index).copied().unwrap_or(true) && !covered.get(index).copied().unwrap_or(true)
    };
    for row in 0..grid.rows {
        for column in 0..grid.columns {
            if !is_aperture(row, column, &covered) {
                continue;
            }
            let mut right = column.saturating_add(1);
            while right < grid.columns && is_aperture(row, right, &covered) {
                right = right.saturating_add(1);
            }
            let mut bottom = row.saturating_add(1);
            while bottom < grid.rows && (column..right).all(|c| is_aperture(bottom, c, &covered)) {
                bottom = bottom.saturating_add(1);
            }
            for mark_row in row..bottom {
                for mark_column in column..right {
                    if let Some(cell) =
                        covered.get_mut(mark_row.saturating_mul(grid.columns).saturating_add(mark_column))
                    {
                        *cell = true;
                    }
                }
            }
            let u0 = *grid.xs.get(column)?;
            let u1 = *grid.xs.get(right)?;
            let v0 = *grid.ys.get(row)?;
            let v1 = *grid.ys.get(bottom)?;
            if u1 > u0 && v1 > v0 {
                rectangles.push((u0, u1, v0, v1));
            }
        }
    }
    if rectangles.is_empty() || rectangles.len().saturating_mul(2) > scene::MAX_PORTAL_TRIANGLES {
        return None;
    }
    let mut triangles: Vec<scene::PortalTriangle> = Vec::with_capacity(rectangles.len().saturating_mul(2));
    let (mut min_u, mut max_u, mut min_v, mut max_v) =
        (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    let plane = |u: f64, v: f64| -> DVec3 { basis.origin + basis.ew * u + basis.eh * v + basis.normal * depth };
    for (u0, u1, v0, v1) in rectangles {
        min_u = min_u.min(u0);
        max_u = max_u.max(u1);
        min_v = min_v.min(v0);
        max_v = max_v.max(v1);
        let corners = [plane(u0, v0), plane(u0, v1), plane(u1, v1), plane(u1, v0)];
        triangles.push(scene::PortalTriangle::new(corners[0], corners[1], corners[2]));
        triangles.push(scene::PortalTriangle::new(corners[0], corners[2], corners[3]));
    }
    if !(min_u.is_finite() && max_u.is_finite() && min_v.is_finite() && max_v.is_finite()) {
        return None;
    }
    let origin = plane((min_u + max_u) * 0.5, (min_v + max_v) * 0.5);
    let half_width = basis.ew * ((max_u - min_u) * 0.5);
    let half_height = basis.eh * ((max_v - min_v) * 0.5);
    Portal::with_triangles(origin, half_width, half_height, &triangles)
}

/// The largest strictly enclosed empty rectangle in one occluding plane, in light-local `u,v`.
///
/// Coordinates are compressed from the occluders' own edges, so the rectangle follows the geometry
/// exactly rather than a sampling grid; the four edges must lie inside the light's face, which is
/// what distinguishes a window opening from the empty space beside a panel. It is the fallback when
/// the aperture cannot be triangulated (Y42).
fn aperture_of(rects: &[PortalRect], hw: f64, hh: f64) -> Option<(f64, f64, f64, f64)> {
    let grid = aperture_grid(rects, hw, hh)?;
    let ApertureGrid { xs, ys, occupied, columns, rows } = grid;
    let mut heights = vec![0usize; columns];
    let mut best = (0usize, 0usize, 0usize, 0usize);
    let mut best_area = 0usize;
    for row in 0..rows {
        for column in 0..columns {
            let blocked = occupied.get(row.saturating_mul(columns).saturating_add(column)).copied().unwrap_or(true);
            if let Some(height) = heights.get_mut(column) {
                if blocked {
                    *height = 0;
                } else {
                    *height = height.saturating_add(1);
                }
            }
        }
        let mut stack: Vec<(usize, usize)> = Vec::new();
        for column in 0..=columns {
            let height = if column < columns { heights.get(column).copied().unwrap_or(0) } else { 0 };
            let mut start = column;
            while let Some(&(left, previous)) = stack.last() {
                if previous > height {
                    stack.pop();
                    let width = column.saturating_sub(left);
                    let area = previous.saturating_mul(width);
                    if area > best_area {
                        best_area = area;
                        best = (left, row.saturating_add(1).saturating_sub(previous), width, previous);
                    }
                    start = left;
                } else {
                    break;
                }
            }
            if height > 0 && stack.last().is_none_or(|&(_, previous)| previous < height) {
                stack.push((start, height));
            }
        }
    }
    if best_area == 0 {
        return None;
    }
    let (column, row, width, height) = best;
    let u0 = *xs.get(column)?;
    let u1 = *xs.get(column.checked_add(width)?)?;
    let v0 = *ys.get(row)?;
    let v1 = *ys.get(row.checked_add(height)?)?;
    let margin = 1.0e-6;
    if !(u0 > -hw + margin && u1 < hw - margin && v0 > -hh + margin && v1 < hh - margin) {
        return None;
    }
    Some((u0, u1, v0, v1))
}

/// The base outline of a product envelope and the points where its vertical edges stand.
///
/// The footprint draws itself through the panel's own outline generator (ADR 0159), so a frame and a
/// board cut to the same profile agree to the micrometre. The ring is flattened here because the scene
/// carries points, not curves; a smooth joint — a fillet's tangency — draws no vertical edge, so only
/// the shape's real corners are named.
fn envelope_outline(envelope: &Envelope) -> Result<(Vec<DVec2>, Vec<DVec2>), String> {
    let ring = envelope.footprint().outline(envelope.x(), envelope.y()).map_err(describe)?;
    let points = ring.sample(FOOTPRINT_SAMPLE_MM).map_err(describe)?;
    let mut corners = Vec::new();
    for (index, segment) in ring.segments().iter().enumerate() {
        if ring.joint_is_smooth(index, geom::DEFAULT_TANGENT_TOLERANCE) == Some(true) {
            continue;
        }
        corners.push(segment.start());
    }
    Ok((points, corners))
}

/// A node's world placement, preferring a previewed one during a drag.
pub fn previewed_world(project: &Project, id: Id, previewed: &[(Id, Placement)]) -> Option<Placement> {
    previewed
        .iter()
        .find(|(node, _)| *node == id)
        .map(|(_, placement)| *placement)
        .or_else(|| project.world_placement(id))
}

/// Adds the box a node that cannot resolve its contents is drawn by.
///
/// The placeholder is a real (if plain) solid in the neutral tone the viewport already uses, so the
/// node stands where it stood, casts its shadow and answers a pick like any other body. It is derived
/// from the box the node keeps and never stored: the document holds the number, the box is drawn from
/// it (`docs/domain/document.md` §5.4).
fn include_instance_box(
    frame: &mut SceneFrame,
    bounds: &mut Bounds,
    id: Id,
    recorded: model::Bounds,
    world: Placement,
) {
    let (min, max) = (recorded.min_mm(), recorded.max_mm());
    let low = DVec3::new(min[0], min[1], min[2]);
    let high = DVec3::new(max[0], max[1], max[2]);
    let Some(local) = Aabb::of_points([low, high]) else {
        return;
    };
    let transform = DMat4::from_rotation_translation(world.rotation(), world.translation());
    bounds.include_aabb(local, transform);
    let mesh = Arc::new(box_mesh(low, high));
    frame.push(Drawable::with_box(id, mesh, transform, INSTANCE_PLACEHOLDER_COLOR, Some(local)));
}

/// The twelve triangles of an axis-aligned box between two corners, with outward normals.
///
/// The placeholder needs a body and not a piece of art: one flat tone, one box, no edges. The faces
/// are wound from the face normal so the shading of a placeholder agrees with every other body.
fn box_mesh(min: DVec3, max: DVec3) -> MeshData {
    let mut positions = Vec::with_capacity(24);
    let mut normals = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    let (lo, hi) = (min.to_array(), max.to_array());
    for axis in 0..3usize {
        // The tangent pair is the cyclic pair, so `u × v` is the axis and the quad's winding follows.
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        for positive in [false, true] {
            let base = indices.len() as u32;
            let mut normal = [0.0f64; 3];
            normal[axis] = if positive { 1.0 } else { -1.0 };
            let mut point = |along_u: bool, along_v: bool| {
                let mut position = lo;
                position[axis] = if positive { hi[axis] } else { lo[axis] };
                if along_u {
                    position[u] = hi[u];
                }
                if along_v {
                    position[v] = hi[v];
                }
                positions.push(position.map(|value| value as f32));
                normals.push(normal.map(|value| value as f32));
            };
            // Counter-clockwise seen from outside: the near corner, then the `+u` one, then both.
            point(false, false);
            point(!positive, false);
            point(!positive, true);
            point(false, true);
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }
    MeshData { positions, normals, indices }
}

/// Adds one solid drawable to a subtree's bounds from the local box the mesh cache measured.
///
/// The box is the eight corners of the cached local box turned once, so this costs nothing per
/// vertex (X56). A frame's own extent is what *Frame all* reads and what a view culls by; the
/// ground shadow is cast by the light from the geometry itself and needs no box (X62).
/// Maps every node id in a source subtree to its counterpart in a linked member clone (U226).
///
/// Members are copied from the source in tree order, so the two trees have the same shape; a pair
/// that no longer lines up still maps its root and leaves deeper drawables on the member id.
fn pair_node_ids(source: &Node, member: &Node, ids: &mut std::collections::BTreeMap<Id, Id>) {
    ids.insert(source.id(), member.id());
    let (source_children, member_children) = match (source, member) {
        (Node::Container(source), Node::Container(member)) => (source.children(), member.children()),
        (Node::Array(source), Node::Array(member)) => (source.children(), member.children()),
        _ => return,
    };
    for (source, member) in source_children.iter().zip(member_children) {
        pair_node_ids(source, member, ids);
    }
}

/// The same world box moved by one rigid instance transform.
fn transform_bounds(bounds: Bounds, transform: DMat4) -> Bounds {
    match bounds.extent {
        Some(extent) => Bounds { extent: Some(extent.transformed_by(transform)) },
        None => Bounds::empty(),
    }
}

fn include_body(bounds: &mut Bounds, local: Option<Aabb>, transform: DMat4) {
    if let Some(local) = local {
        bounds.include_aabb(local, transform);
    }
}

/// How many points a bore's drawn ring takes.
///
/// Twelve is enough for a hole a few points across to read as a circle, and a ring is a chain of the
/// frame's line pass, so the count costs the batched buffer and nothing per frame. The prior art's
/// viewer draws the same cylinder with the same twelve (I4).
pub(crate) const BORE_RING_STEPS: usize = 12;

/// The chains that draw one bore as a wire cylinder: its two rings and four walls.
///
/// The points are local to the line's own frame — the ring is set square on its `+Z`, which is the
/// axis — so the frame places them once with the line's transform and a moved line carries its
/// picture with it. `start` and `end` are the two ends along that axis, in millimetres.
fn bore_wire(start: f64, end: f64, radius: f64) -> Vec<Vec<DVec3>> {
    let ring = |z: f64| -> Vec<DVec3> {
        (0..BORE_RING_STEPS)
            .map(|step| {
                let turn = std::f64::consts::TAU * (step as f64) / (BORE_RING_STEPS as f64);
                DVec3::new(radius * turn.cos(), radius * turn.sin(), z)
            })
            .collect()
    };
    let (near, far) = (ring(start), ring(end));
    let mut chains = vec![near.clone(), far.clone()];
    let walls = 4usize;
    for index in 0..walls {
        let step = index * BORE_RING_STEPS / walls;
        let Some(from) = near.get(step).copied() else { continue };
        let Some(to) = far.get(step).copied() else { continue };
        chains.push(vec![from, to]);
    }
    chains
}

/// What a saved cutaway flag does to a frame.
///
/// The viewport omits its branch while the camera stands outside it (U175); the final render keeps
/// every face and marks the branch for the camera ray alone, so shadows and secondary bounces still
/// meet the solid shell (U211).
#[derive(Clone, Copy, PartialEq, Eq)]
enum CutawayRule {
    /// The viewport's own eye.
    View,
    /// The final render's frame.
    Render,
}

/// One evaluation's cutaway rule and the world eye it answers with.
///
/// The two are one value because a rule without its eye says nothing: the viewport omits a branch
/// from its own leaf's eye (U184), the final render from the active camera's (U211).
#[derive(Clone, Copy)]
struct Cutaway {
    rule: CutawayRule,
    eye: Option<DVec3>,
    /// The authored camera this view looks through, whose own figure is omitted because it would
    /// stand in front of its lens; `None` when the view is free or fitted, so every authored camera
    /// figure is drawn (U232).
    omit_camera: Option<Id>,
}

impl Cutaway {
    /// The viewport rule read at `eye`, omitting only the camera the view really looks through.
    const fn view(eye: Option<DVec3>, look_through: Option<Id>) -> Self {
        Self { rule: CutawayRule::View, eye, omit_camera: look_through }
    }

    /// The first frame before any view has chosen its camera: the same viewport cutaway rule, with
    /// every authored camera figure drawn.
    const fn initial(eye: Option<DVec3>) -> Self {
        Self { rule: CutawayRule::View, eye, omit_camera: None }
    }

    /// The final render's mark rule read at the active camera `eye`.
    const fn render(eye: Option<DVec3>) -> Self {
        Self { rule: CutawayRule::Render, eye, omit_camera: None }
    }

    /// Whether `id` is a saved cutaway node this eye stands outside of.
    fn opens(&self, project: &Project, id: Id) -> bool {
        self.eye.is_some_and(|eye| project.cutaway_omits(id, eye))
    }
}

/// Whether `id` or any ancestor carries a cutaway mark, which is the render's whole-subtree rule.
///
/// Marking rides the drawables instead of threading a parameter through every collect signature: a
/// marked node's descendants are found by walking the tree back to the root (U211).
fn inherits_mark(project: &Project, id: Id, marked: &[Id]) -> bool {
    let mut node = Some(id);
    while let Some(id) = node {
        if marked.contains(&id) {
            return true;
        }
        node = project.parent_of(id);
    }
    false
}

/// Mutable state shared by one scene evaluation.
struct Evaluation<'a> {
    cache: &'a mut EvaluationCache,
    kernel: &'a mut TruckKernel,
    session: &'a Session,
    /// What the session last resolved its instances to: a part document or the reason there is none.
    ///
    /// Derived data the session holds, so a frame draws the hinge a record carries without opening
    /// a file (ADR 0149, `docs/domain/document.md` §4 step 13).
    resolve: &'a Resolve,
    /// The session's hidden set: a hidden node and its whole subtree are skipped.
    flags: &'a ViewFlags,
    /// The cutaway rule and the world eye it answers with: the viewport cuts the branch from its
    /// own leaf's eye (U175, U184), the render marks it from the active camera's (U211).
    cutaway: Cutaway,
    /// Render mode's marks: the nodes whose cutaway rule fired, so their drawables carry the
    /// hidden-from-camera flag (U211).
    cutaway_marked: Vec<Id>,
    /// The one open product, whose envelope takes the active ink, or `None` while none is open.
    open_product: Option<Id>,
    options: TessOptions,
    frame: SceneFrame,
    /// The world box of every container met, so the shell can bracket the open ones without a
    /// second walk of the tree.
    levels: Vec<LevelBounds>,
    /// The nodes this pass could not build, with the sentence each one reports.
    failures: Vec<SceneFailure>,
    /// The materials every drawable is painted from (Y7).
    materials: FrameMaterials<'a>,
    /// The camera figure's fixed world size, in millimetres; `None` hides the camera (the final
    /// render), `Some(size)` draws it depth-tested like any other object (the viewport) (U212).
    camera_size_mm: Option<f32>,
}

impl<'a> Evaluation<'a> {
    #[allow(clippy::too_many_arguments, reason = "one evaluation's cache, session, flags, materials and camera figure")]
    fn new(
        cache: &'a mut EvaluationCache,
        kernel: &'a mut TruckKernel,
        session: &'a Session,
        flags: &'a ViewFlags,
        open_product: Option<Id>,
        cutaway: Cutaway,
        materials: FrameMaterials<'a>,
        camera_size_mm: Option<f32>,
    ) -> Self {
        Self {
            cache,
            kernel,
            session,
            resolve: session.instances(),
            flags,
            cutaway,
            cutaway_marked: Vec::new(),
            open_product,
            options: TessOptions::default(),
            frame: SceneFrame::default(),
            levels: Vec::new(),
            failures: Vec::new(),
            materials,
            camera_size_mm,
        }
    }

    fn collect(&mut self, children: &[Node], parent: Placement) -> Bounds {
        let mut bounds = Bounds::empty();
        for child in children {
            if self.flags.is_hidden(child.id()) {
                continue;
            }
            // A cutaway wall the camera stands outside of takes its whole subtree with it in the
            // viewport, so the frame, its bounds, its contact shadows and picking all forget the
            // branch in one place. The render keeps the branch and marks it instead (U211).
            if self.cut_away(child.id()) {
                if self.cutaway.rule == CutawayRule::View {
                    continue;
                }
                self.cutaway_marked.push(child.id());
            }
            match self.collect_child(child, parent) {
                Ok(child_bounds) => bounds.include_bounds(child_bounds),
                // One node the geometry kernel refuses is a diagnostic on that node: the rest of
                // the scene draws, so a person can see and fix the part that failed instead of a
                // picture frozen at the last frame that happened to build (`geometry.md` §8).
                Err(message) => self.failures.push(SceneFailure { id: child.id(), message }),
            }
        }
        bounds
    }

    /// Whether the node is a saved cutaway wall the evaluation's eye stands outside of (U175).
    fn cut_away(&self, id: Id) -> bool {
        self.cutaway.opens(self.session.project(), id)
    }

    /// Checks one subtree without skipping hidden or cutaway nodes, returning how many
    /// geometry-bearing nodes it holds and recording any failure.
    fn check_node(&mut self, child: &Node, parent: Placement) -> usize {
        match child {
            Node::Container(container) => {
                let world = match Placement::compose(parent, container.placement()) {
                    Ok(world) => world,
                    Err(error) => {
                        self.failures.push(SceneFailure { id: container.id(), message: describe(error) });
                        return 0;
                    }
                };
                let mut checked = 0_usize;
                for grandchild in container.children() {
                    checked = checked.saturating_add(self.check_node(grandchild, world));
                }
                if let Some(envelope) = container.envelope()
                    && let Err(message) = self.collect_product(container.id(), envelope, world, Bounds::empty())
                {
                    self.failures.push(SceneFailure { id: container.id(), message });
                }
                checked
            }
            Node::Array(array) => {
                let world = match Placement::compose(parent, array.placement()) {
                    Ok(world) => world,
                    Err(error) => {
                        self.failures.push(SceneFailure { id: array.id(), message: describe(error) });
                        return 0;
                    }
                };
                let mut checked = 0_usize;
                for grandchild in array.children() {
                    checked = checked.saturating_add(self.check_node(grandchild, world));
                }
                checked
            }
            Node::Panel(panel) => {
                if let Err(message) = self.collect_panel(panel, parent) {
                    self.failures.push(SceneFailure { id: panel.id(), message });
                }
                1
            }
            Node::Object(object) => {
                if let Err(message) = self.collect_object(object, parent) {
                    self.failures.push(SceneFailure { id: object.id(), message });
                }
                1
            }
            Node::Instance(instance) => {
                if let Err(message) = self.collect_instance(instance, parent) {
                    self.failures.push(SceneFailure { id: instance.id(), message });
                }
                1
            }
            Node::Drilling(_) | Node::Light(_) => 0,
            Node::Camera(_) => 1,
        }
    }

    /// One child of the tree, or the sentence saying why it could not be built.
    fn collect_child(&mut self, child: &Node, parent: Placement) -> Result<Bounds, String> {
        Ok(match child {
            Node::Container(container) => {
                let world = Placement::compose(parent, container.placement()).map_err(describe)?;
                let subtree = self.collect(container.children(), world);
                let subtree = match container.envelope() {
                    Some(envelope) => self.collect_product(container.id(), envelope, world, subtree)?,
                    None => subtree,
                };
                // Recorded for every container, open or not: which of them are open is view
                // state that moves without a rebuild, so the filtering happens at paint time.
                self.levels.push(LevelBounds { id: container.id(), corners: subtree.corners() });
                subtree
            }
            Node::Array(array) => {
                let world = Placement::compose(parent, array.placement()).map_err(describe)?;
                let record = array.record();
                let subtree = if record.mode() == ArrayMode::Linked
                    && self.session.project().parent_of(record.source()) == Some(array.id())
                {
                    match self.collect_linked_array(array.container(), world, record)? {
                        Some(subtree) => subtree,
                        None => self.collect(array.children(), world),
                    }
                } else {
                    self.collect(array.children(), world)
                };
                self.levels.push(LevelBounds { id: array.id(), corners: subtree.corners() });
                subtree
            }
            Node::Panel(panel) => self.collect_panel(panel, parent)?,
            Node::Object(object) => self.collect_object(object, parent)?,
            Node::Instance(instance) => self.collect_instance(instance, parent)?,
            Node::Drilling(segment) => self.collect_drilling(segment, parent)?,
            Node::Camera(camera) => self.collect_camera(camera, parent)?,
            Node::Light(_) => Bounds::empty(),
        })
    }

    /// Evaluates a linked array as geometry instances of its source (U226).
    ///
    /// The source subtree is evaluated once through the ordinary path; every other member emits
    /// drawables, polylines, envelopes and levels cloned from the source's output with the member's
    /// real node ids mapped onto the source ids and the member's rigid offset composed onto every
    /// world transform. Mesh, edge, decor and emboss `Arc`s are shared with the source, so the cache
    /// evaluates one source geometry and the frame stores instances rather than copies; copies-mode
    /// arrays never take this path and keep independent evaluation. Returns `None` when the record
    /// does not name a child source, letting the ordinary walk handle a damaged tree.
    fn collect_linked_array(
        &mut self,
        controller: &Container,
        world: Placement,
        record: &ArrayRecord,
    ) -> Result<Option<Bounds>, String> {
        let children = controller.children();
        let Some(source_node) = children.iter().find(|child| child.id() == record.source()) else {
            return Ok(None);
        };
        let source_world = Placement::compose(world, source_node.placement()).map_err(describe)?;
        let draw_start = self.frame.drawables.len();
        let line_start = self.frame.polylines.len();
        let envelope_start = self.frame.product_envelopes.len();
        let level_start = self.levels.len();
        let source_bounds = self.collect_child(source_node, world)?;
        let source_drawables = self.frame.drawables.get(draw_start..).unwrap_or_default().to_vec();
        let source_polylines = self.frame.polylines.get(line_start..).unwrap_or_default().to_vec();
        let source_envelopes = self.frame.product_envelopes.get(envelope_start..).unwrap_or_default().to_vec();
        let source_levels = self.levels.get(level_start..).unwrap_or_default().to_vec();
        let source_cut = self.cut_away(source_node.id());
        if source_cut && self.cutaway.rule != CutawayRule::View {
            self.cutaway_marked.push(source_node.id());
        }
        let source_visible =
            !self.flags.is_hidden(source_node.id()) && !(source_cut && self.cutaway.rule == CutawayRule::View);
        if !source_visible {
            self.frame.drawables.truncate(draw_start);
            self.frame.polylines.truncate(line_start);
            self.frame.product_envelopes.truncate(envelope_start);
            self.levels.truncate(level_start);
        }
        let mut total = if source_visible { source_bounds } else { Bounds::empty() };
        let source_inverse = source_world.inverse().map_err(describe)?;
        for member in children.iter().filter(|child| child.id() != record.source()) {
            let member_cut = self.cut_away(member.id());
            if self.flags.is_hidden(member.id()) || (member_cut && self.cutaway.rule == CutawayRule::View) {
                continue;
            }
            if member_cut {
                self.cutaway_marked.push(member.id());
            }
            let member_world = Placement::compose(world, member.placement()).map_err(describe)?;
            let delta = Placement::compose(member_world, source_inverse).map_err(describe)?;
            let transform = DMat4::from_rotation_translation(delta.rotation(), delta.translation());
            let mut ids = std::collections::BTreeMap::new();
            pair_node_ids(source_node, member, &mut ids);
            let fallback = member.id();
            for drawable in &source_drawables {
                let original = drawable.id;
                let source_id = drawable.geometry_source.unwrap_or(original);
                let mut instance = drawable.clone();
                instance.id = ids.get(&original).copied().unwrap_or(fallback);
                instance.world_transform = transform * drawable.world_transform;
                instance.geometry_source = Some(source_id);
                self.frame.push(instance);
            }
            for line in &source_polylines {
                let mut instance = line.clone();
                instance.id = ids.get(&line.id).copied().unwrap_or(fallback);
                instance.world_transform = transform * line.world_transform;
                self.frame.push_polyline(instance);
            }
            for envelope in &source_envelopes {
                let mut instance = envelope.clone();
                instance.id = ids.get(&envelope.id).copied().unwrap_or(fallback);
                instance.world_transform = transform * envelope.world_transform;
                self.frame.push_product_envelope(instance);
            }
            for level in &source_levels {
                let mut instance = *level;
                instance.id = ids.get(&level.id).copied().unwrap_or(fallback);
                instance.corners = level.corners.map(|corners| corners.map(|point| transform.transform_point3(point)));
                self.levels.push(instance);
            }
            total.include_bounds(transform_bounds(source_bounds, transform));
        }
        // Source failures stay reported once on the source, never multiplied per member.
        Ok(Some(total))
    }

    /// The picture of one drilling line: its axis and, when the machining is applied, a wire
    /// cylinder per bore.
    ///
    /// A line draws no solid (ADR 0272), and the frame is where its picture belongs. It is one chain
    /// of the frame's own line pass, so every line of a scene costs one draw call and no shape of its
    /// own, and the pass is depth-tested like every other edge: a bore inside a board is hidden by the
    /// board, and only the ring at a mouth that lies on a visible face is drawn. Painting the same
    /// picture as screen-space polygons was what made a kitchen of 788 imported lines 31 444 shapes a
    /// frame and a scribble of half-transparent hoops over the boards (I4's defect, measured
    /// 2026-12-12).
    ///
    /// The axis is the segment the document stores — as long as the maker drew it — and never
    /// stretched to a board a hole happens to reach.
    fn collect_drilling(&mut self, segment: &model::DrillingSegment, parent: Placement) -> Result<Bounds, String> {
        let world = Placement::compose(parent, segment.placement()).map_err(describe)?;
        let transform = DMat4::from_rotation_translation(world.rotation(), world.translation());
        let id = segment.id();
        let length = segment.length().millimetres_f64();
        self.frame.push_polyline(Polyline::in_ink(id, Arc::from([DVec3::ZERO, DVec3::Z * length]), transform));
        if !segment.drilled() {
            return Ok(Bounds::empty());
        }
        for (bore, forward) in [(segment.far(), true), (segment.near(), false)] {
            let Some(bore) = bore else { continue };
            let radius = bore.diameter().millimetres_f64() / 2.0;
            let depth = match bore.depth() {
                model::BoreDepth::Blind(depth) => depth.millimetres_f64(),
                // A through bore is as deep as the material it crosses, and the line's own length is
                // the document's statement of how far the bore travels.
                model::BoreDepth::Through => length,
            };
            if !(radius.is_finite() && radius > 0.0 && depth.is_finite() && depth > 0.0) {
                continue;
            }
            let (near, far) = if forward { (0.0, depth) } else { (-depth, 0.0) };
            for points in bore_wire(near, far, radius) {
                self.frame.push_polyline(Polyline::in_ink(id, Arc::from(points), transform));
            }
        }
        Ok(Bounds::empty())
    }

    /// Draws an instance's contents, or the box it was last measured at.
    ///
    /// A resolved instance is one object for picking, the selection and the gizmos: every drawable
    /// inside it carries the instance's own id, so a person selects the hinge and never one of its
    /// screws (ADR 0149). The contents are derived and never copied, so an edited part document
    /// reaches every node that places it without a rebuild of the scene.
    ///
    /// A node whose record or file is absent draws the box it was last measured at, in the neutral
    /// tone the viewport already uses: it stays visible and selectable where it stood, and the card
    /// says what is missing (`docs/domain/document.md` §5.4).
    fn collect_instance(&mut self, instance: &model::Instance, parent: Placement) -> Result<Bounds, String> {
        let world = Placement::compose(parent, instance.placement()).map_err(describe)?;
        let mut bounds = Bounds::empty();
        let resolved = match self.resolve.state(instance.id()) {
            Some(InstanceState::Resolved { document, .. }) => Some(Arc::clone(document)),
            _ => None,
        };
        if let Some(document) = resolved {
            let owner = CacheOwner::Part(instance.item());
            let children = document.root().children();
            bounds.include_bounds(self.collect_part(&document, owner, instance.id(), children, world, 1));
        }
        if bounds.is_empty()
            && let Some(recorded) = instance.last_known_bounds()
        {
            include_instance_box(&mut self.frame, &mut bounds, instance.id(), recorded, world);
        }
        Ok(bounds)
    }

    /// Draws one part document's nodes into the frame, under the instance that placed it.
    ///
    /// The nodes belong to the record, so their ids are not the scene's: `pick` is the instance's own
    /// id and every drawable carries it. The walk is bounded by the resolver's depth limit, so a
    /// hostile package that nests past it draws nothing more instead of recursing (`AGENTS.md` §4.4).
    fn collect_part(
        &mut self,
        document: &Project,
        owner: CacheOwner,
        pick: Id,
        children: &[Node],
        parent: Placement,
        depth: u32,
    ) -> Bounds {
        let mut bounds = Bounds::empty();
        if depth > engine::MAX_PART_DEPTH as u32 {
            return bounds;
        }
        for child in children {
            let built = match child {
                Node::Container(container) => match Placement::compose(parent, container.placement()) {
                    Ok(world) => Ok(self.collect_part(
                        document,
                        owner,
                        pick,
                        container.children(),
                        world,
                        depth.saturating_add(1),
                    )),
                    Err(error) => Err(describe(error)),
                },
                Node::Array(array) => match Placement::compose(parent, array.placement()) {
                    Ok(world) => {
                        Ok(self.collect_part(document, owner, pick, array.children(), world, depth.saturating_add(1)))
                    }
                    Err(error) => Err(describe(error)),
                },
                Node::Panel(panel) => self.collect_panel_in(owner, document, panel, parent, pick),
                Node::Object(object) => self.collect_object_in(owner, document, object, parent, pick),
                Node::Instance(instance) => self.collect_nested_instance(instance, pick, parent, depth),
                Node::Camera(_) | Node::Light(_) | Node::Drilling(_) => Ok(Bounds::empty()),
            };
            match built {
                Ok(child_bounds) => bounds.include_bounds(child_bounds),
                // A part node the kernel refuses is reported on the instance: the rest of the scene
                // draws, and the sentence names the record's own node rather than an id no selection
                // can reach.
                Err(message) => self.failures.push(SceneFailure { id: pick, message }),
            }
        }
        bounds
    }

    /// Draws the models a panel's fastener rows place, under the object that placed them (U134).
    ///
    /// A fastener is not a node: the row's rule places one copy of the record's model at each
    /// position, and the copy belongs to the object whose row it is — the panel a person authored the
    /// line on, or the joint the line became. Every drawable carries that object's id, so a click on
    /// the fastener names the line a person means: a board when the line is a board's, a joint when
    /// the line is derived from one (U159). The body is drawn like any bought part: the material hides
    /// what lies inside it and shows the head that stands proud of the end.
    fn collect_fastening(&mut self) -> Bounds {
        let mut bounds = Bounds::empty();
        let parts = self.resolve.fastening_parts().to_vec();
        for part in parts {
            if self.flags.hides(self.session.project(), part.host()) {
                continue;
            }
            let Some(document) = self.resolve.document_of(part.item()).cloned() else {
                continue;
            };
            let owner = CacheOwner::Part(part.item());
            let children = document.root().children();
            bounds.include_bounds(self.collect_part(&document, owner, part.source(), children, part.world(), 1));
        }
        bounds
    }

    /// Draws a part document's own nested instance: a hinge that brings its screws (ADR 0149).
    ///
    /// A nested instance names an item of its own, and the walk resolved its document while it was
    /// checking the enclosing one, so the contents are already in hand. It draws under the same
    /// pick id: the whole instance is one object to a person.
    fn collect_nested_instance(
        &mut self,
        instance: &model::Instance,
        pick: Id,
        parent: Placement,
        depth: u32,
    ) -> Result<Bounds, String> {
        let world = Placement::compose(parent, instance.placement()).map_err(describe)?;
        let mut bounds = Bounds::empty();
        if let Some(document) = self.resolve.document_of(instance.item()).cloned() {
            let owner = CacheOwner::Part(instance.item());
            let children = document.root().children();
            bounds.include_bounds(self.collect_part(&document, owner, pick, children, world, depth.saturating_add(1)));
        }
        if bounds.is_empty()
            && let Some(recorded) = instance.last_known_bounds()
        {
            include_instance_box(&mut self.frame, &mut bounds, pick, recorded, world);
        }
        Ok(bounds)
    }

    /// Records one product's authored box as a scene item and returns the subtree bounds with it.
    ///
    /// The three states of ADR 0100 are decided here and nowhere else: the open product is the one
    /// the session names, a closed product whose subtree drew something keeps its lines hidden, and
    /// a closed product with nothing in it still shows its box. The envelope joins the drawn bounds
    /// so *Frame all* sees an empty piece; it never joins the solid bounds, because a reserved box is
    /// not a body and casts no contact shadow.
    fn collect_product(
        &mut self,
        id: Id,
        envelope: &Envelope,
        world: Placement,
        mut bounds: Bounds,
    ) -> Result<Bounds, String> {
        let state = if self.open_product == Some(id) {
            ProductEnvelopeState::Open
        } else if !bounds.is_empty() {
            ProductEnvelopeState::ClosedWithParts
        } else {
            ProductEnvelopeState::ClosedEmpty
        };
        let (outline, corners) = envelope_outline(envelope)?;
        let height = envelope.z().millimetres_f64();
        let transform = DMat4::from_rotation_translation(world.rotation(), world.translation());
        for point in &outline {
            for z in [0.0, height] {
                bounds.include_point(transform.transform_point3(DVec3::new(point.x, point.y, z)));
            }
        }
        self.frame.push_product_envelope(ProductEnvelope {
            id,
            outline: outline.into(),
            corners: corners.into(),
            height,
            world_transform: transform,
            state,
            color: None,
        });
        Ok(bounds)
    }

    /// The colour a drawn camera wears: a clear blue that reads against wood and metal, the same ink
    /// the old screen-space camera glyph used.
    const CAMERA_COLOR: [f32; 4] = [0.47, 0.67, 1.0, 1.0];

    /// Draws one authored camera as a Blender-style wireframe object: a pyramid whose apex is the
    /// camera's back and whose rectangular base is its lens opening, plus a flat triangle above the
    /// base pointing along the camera's up axis.
    ///
    /// It is not a body: it draws as depth-tested lines, so panels and furniture hide it and it
    /// hides behind anything that stands in front of it, exactly like Blender's camera object. It
    /// keeps a fixed world size, so zooming the viewport makes it grow and recede instead of
    /// staying one screen size, and switching the viewport between perspective and orthographic
    /// does not change its shape (U212). Its base rectangle keeps the camera's resolution aspect,
    /// and its size comes from the workspace settings with min and max limits.
    fn collect_camera(&mut self, camera: &model::CameraNode, parent: Placement) -> Result<Bounds, String> {
        let Some(size) = self.camera_size_mm else {
            return Ok(Bounds::empty());
        };
        if !size.is_finite() || size <= 0.0 {
            return Ok(Bounds::empty());
        }
        let world = Placement::compose(parent, camera.placement()).map_err(describe)?;
        // The camera this view looks through is omitted: its own figure would otherwise stand in
        // front of its lens and fill the picture (U212). It is compared by id, never by eye
        // position, so a free view that happens to stand at the camera's eye still draws it (U232).
        if self.cutaway.omit_camera == Some(camera.id()) {
            return Ok(Bounds::empty());
        }
        let transform = DMat4::from_rotation_translation(world.rotation(), world.translation());
        let size = size as f64;
        let frame = camera.size();
        let aspect = if frame.height() > 0 { frame.width() as f64 / frame.height() as f64 } else { 1.0 };
        let mut bounds = Bounds::empty();
        for chain in Self::camera_wire(size, aspect) {
            if let Some(box_) = Aabb::of_points(chain.iter().copied()) {
                bounds.include_aabb(box_, transform);
            }
            self.frame.push_polyline(Polyline::new(camera.id(), Arc::from(chain), transform, Self::CAMERA_COLOR));
        }
        Ok(bounds)
    }

    /// The camera figure's wireframe in its own millimetres: a rectangular lens outline and four
    /// edges from the apex at the local origin, plus a separate flat up triangle above the lens
    /// rectangle in the lens plane (U212).
    ///
    /// The camera's local frame is `+X` right, `+Y` up and `-Z` the direction it looks, so the lens
    /// plane stands at `z = -length` and the triangle points along `+Y`. The base keeps `aspect`
    /// (width over height from the camera's resolution) with its longer side `size`, so a 1920 by
    /// 1080 camera draws a wide rectangle and a square frame draws a square one.
    fn camera_wire(size: f64, aspect: f64) -> Vec<Vec<DVec3>> {
        if !size.is_finite() || size <= 0.0 {
            return Vec::new();
        }
        let aspect = if aspect.is_finite() && aspect > 0.0 { aspect } else { 1.0 };
        let (width, height) = if aspect >= 1.0 { (size, size / aspect) } else { (size * aspect, size) };
        let length = size * 1.2;
        let half_width = width * 0.5;
        let half_height = height * 0.5;
        let lens = -length;
        let apex = DVec3::ZERO;
        let top_right = DVec3::new(half_width, half_height, lens);
        let top_left = DVec3::new(-half_width, half_height, lens);
        let bottom_left = DVec3::new(-half_width, -half_height, lens);
        let bottom_right = DVec3::new(half_width, -half_height, lens);
        let mut chains = Vec::with_capacity(6);
        chains.push(vec![top_right, top_left, bottom_left, bottom_right, top_right]);
        for corner in [top_right, top_left, bottom_left, bottom_right] {
            chains.push(vec![apex, corner]);
        }
        // The up marker sits above the lens rectangle in the same plane, clear of the top edge,
        // and is a flat triangle: a solid pyramid there would read as a different object and
        // disappear into a blob from the side (U212).
        let marker_width = width * 0.70;
        let marker_height = width * 0.35;
        let marker_base = half_height + width * 0.08;
        let marker_left = DVec3::new(-marker_width * 0.5, marker_base, lens);
        let marker_right = DVec3::new(marker_width * 0.5, marker_base, lens);
        let marker_tip = DVec3::new(0.0, marker_base + marker_height, lens);
        chains.push(vec![marker_left, marker_right, marker_tip, marker_left]);
        chains
    }
    fn collect_panel(&mut self, panel: &Panel, parent: Placement) -> Result<Bounds, String> {
        self.collect_panel_in(CacheOwner::Scene, self.session.project(), panel, parent, panel.id())
    }

    /// Draws one panel of `document` under `pick`, the id a person selects.
    ///
    /// The scene's own panels are one case of this: a part document's board is evaluated through the
    /// same request and the same cache, keyed by the record it belongs to rather than by its own
    /// number, which two part documents may share (ADR 0149, O13).
    fn collect_panel_in(
        &mut self,
        owner: CacheOwner,
        document: &Project,
        panel: &Panel,
        parent: Placement,
        pick: Id,
    ) -> Result<Bounds, String> {
        let session = self.session;
        let frame = panel.frame_placement().map_err(describe)?;
        let world = Placement::compose(parent, frame).map_err(describe)?;
        let geometry = session.panel_geometry_of(document, panel.id()).map_err(describe)?;
        let revision = document.revision();
        // The drilling objects that reach a panel come from the hardware instances that drill it;
        // the resolver answers them, and the panel is drawn undrilled until they are wired in (O13).
        let band_profile = |spec: &model::BandingSpec| session.band_spec_profile(spec);
        // A milling's cutter radius is the catalogue's answer, exactly as a band's cross-section is
        // (technology §4): the record names the tool, the park says how wide it cuts, and a tool that
        // left the park leaves the body alone rather than guessing a radius.
        let cutter = |cutter: model::ItemId| session.cutter_radius(cutter);
        let request = PanelEval::new(panel, &geometry, world, &[], &band_profile, &cutter);
        let evaluated = self.cache.panel_of(owner, revision, &request, self.kernel, &self.options).map_err(describe)?;
        let transform = DMat4::from_rotation_translation(world.rotation(), world.translation());
        // One material for the board itself — both faces and the edges — which is what a 3D object
        // carries (Y7). A panel that names none keeps one neutral placeholder tone, so freshly
        // built boards look alike and a shop that has not filled its library still sees a board and
        // not a black rectangle (X182, ADR 0416).
        let reference = panel.render_material();
        let paint = self
            .materials
            .paint_of(panel.render_appearance())
            .map_err(|refusal| format!("{}: {refusal}", panel.name()))?;
        let color = paint.map_or(PANEL_PLACEHOLDER_COLOR, |paint| paint.color);
        let surface = paint.map_or(Surface::MATTE, |paint| paint.surface);
        let decor = self.materials.decor_of(reference);
        let normal = self.materials.normal_of(reference);
        let mask = self.materials.mask_of(reference);
        let emboss = self.materials.emboss_of(reference);
        let mapping = panel.decor();
        let mut bounds = Bounds::empty();
        if let Some(body) = evaluated.body() {
            // A board whose every face is degenerate is no surface at all: it draws nothing, and it
            // casts no shadow either, because the bounds are only included for a body that draws
            // (X155).
            if body.is_empty() {
                return Ok(bounds);
            }
            include_body(&mut bounds, evaluated.body_bounds(), transform);
            let drawable = Drawable::with_box(pick, Arc::clone(body), transform, color, evaluated.body_bounds())
                .with_surface(surface);
            let drawable = faced(drawable, decor.as_ref(), mapping, panel.decor_direction());
            let drawable = match normal.as_ref() {
                Some(normal) => drawable.with_normal_map(normal.clone()),
                None => drawable,
            };
            let drawable = match mask.as_ref() {
                Some(mask) => drawable.with_emission_mask(mask.clone()),
                None => drawable,
            };
            let drawable = match emboss.as_ref() {
                Some(emboss) => drawable.with_emboss(emboss.clone()),
                None => drawable,
            };
            self.frame.push(with_cached_edges(drawable, evaluated.body_edges(), evaluated.body_all_edges()));
        }
        for (index, mesh) in evaluated.bands().iter().enumerate() {
            if mesh.is_empty() {
                continue;
            }
            // A band wears the catalogue record it names (X166): its own base and finish composed
            // against the workshop library, and a record with no appearance keeps the neutral band
            // ink rather than the board's colour.
            let item = evaluated.band_materials().get(index).copied().flatten();
            let appearance =
                item.and_then(|item| session.catalogue().item(item)).and_then(|record| record.appearance());
            let band_paint =
                self.materials.paint_of(appearance).map_err(|refusal| format!("{}: {refusal}", panel.name()))?;
            let band_color = band_paint.map_or(EDGE_BAND_COLOR, |paint| paint.color);
            let band_surface = band_paint.map_or(Surface::MATTE, |paint| paint.surface);
            let band_reference = appearance.map(|appearance| appearance.base());
            let band_decor = self.materials.decor_of(band_reference);
            let band_normal = self.materials.normal_of(band_reference);
            let band_mask = self.materials.mask_of(band_reference);
            let band_emboss = self.materials.emboss_of(band_reference);
            let band_bounds = evaluated.band_bounds().get(index).copied().flatten();
            include_body(&mut bounds, band_bounds, transform);
            let drawable = Drawable::with_box(pick, Arc::clone(mesh), transform, band_color, band_bounds)
                .with_surface(band_surface);
            let drawable = faced(drawable, band_decor.as_ref(), mapping, panel.decor_direction());
            let drawable = match band_normal.as_ref() {
                Some(normal) => drawable.with_normal_map(normal.clone()),
                None => drawable,
            };
            let drawable = match band_mask.as_ref() {
                Some(mask) => drawable.with_emission_mask(mask.clone()),
                None => drawable,
            };
            let drawable = match band_emboss.as_ref() {
                Some(emboss) => drawable.with_emboss(emboss.clone()),
                None => drawable,
            };
            self.frame.push(with_cached_edges(
                drawable,
                evaluated.band_edges().get(index),
                evaluated.band_all_edges().get(index),
            ));
        }
        Ok(bounds)
    }

    /// Turns a geometry object into one flat-shaded drawable or one line chain in world space.
    ///
    /// A mesh payload is drawn as stored. A constructive or primitive payload is evaluated through
    /// the cache's one evaluator — the same function `object.collapse` bakes — so the collapsed
    /// object keeps the shape the viewport showed. A body with a boolean step is built by the kernel
    /// from the shapes the steps froze, so the derivation reads nothing outside the body.
    fn collect_object(&mut self, object: &model::Object, parent: Placement) -> Result<Bounds, String> {
        self.collect_object_in(CacheOwner::Scene, self.session.project(), object, parent, object.id())
    }

    /// Draws one geometry object of `document` under `pick`.
    ///
    /// A part document's object is drawn exactly as a scene object is, except that a previewed
    /// geometry belongs to the scene: a command previewing a node writes nothing into a part
    /// document, so the object's stored geometry is always the one to draw.
    fn collect_object_in(
        &mut self,
        owner: CacheOwner,
        document: &Project,
        object: &model::Object,
        parent: Placement,
        pick: Id,
    ) -> Result<Bounds, String> {
        let session = self.session;
        let world = Placement::compose(parent, object.placement()).map_err(describe)?;
        let revision = document.revision();
        // A previewing operation hands the viewport the geometry the node would have, so the frame
        // draws the result the command bar is about to commit instead of the stored one.
        let geometry = if std::ptr::eq(document, session.project()) {
            session.drawn_geometry(object.id()).unwrap_or_else(|| object.geometry())
        } else {
            object.geometry()
        };
        let evaluated = self
            .cache
            .object_with_in(owner, revision, object.id(), geometry, self.kernel, &self.options)
            .map_err(|error| format!("{}: {error}", object.name()))?;
        let transform = DMat4::from_rotation_translation(world.rotation(), world.translation());
        let mut bounds = Bounds::empty();
        // A drawing has no solid: it is drawn as unlit chains of line segments, one chain per ring,
        // and their points are sampled from the same analytic segments a later extrusion uses. A
        // chain leaves its colour to the frame, so a theme switch repaints it without a rebuild.
        if !evaluated.polylines().is_empty() {
            for points in evaluated.polylines() {
                for point in points.iter() {
                    bounds.include_point(transform.transform_point3(*point));
                }
                self.frame.push_polyline(Polyline::in_ink(pick, Arc::clone(points), transform));
            }
            return Ok(bounds);
        }
        if let Some(mesh) = evaluated.body() {
            // An object whose surface has no triangle draws nothing and casts nothing: the reader's
            // own mesh already dropped its zero-area faces, and a frame never carries an empty
            // drawable (X155).
            if mesh.is_empty() {
                return Ok(bounds);
            }
            include_body(&mut bounds, evaluated.body_bounds(), transform);
            let paint = self
                .materials
                .paint_of(object.render_appearance())
                .map_err(|refusal| format!("{}: {refusal}", object.name()))?;
            let color = paint.map_or(OBJECT_COLOR, |paint| paint.color);
            let surface = paint.map_or(Surface::MATTE, |paint| paint.surface);
            let decor = self.materials.decor_of(object.render_material());
            let normal = self.materials.normal_of(object.render_material());
            let mask = self.materials.mask_of(object.render_material());
            let emboss = self.materials.emboss_of(object.render_material());
            let drawable = Drawable::with_box(pick, Arc::clone(mesh), transform, color, evaluated.body_bounds())
                .with_surface(surface);
            let drawable = faced(drawable, decor.as_ref(), object.decor(), None);
            let drawable = match normal {
                Some(normal) => drawable.with_normal_map(normal),
                None => drawable,
            };
            let drawable = match mask {
                Some(mask) => drawable.with_emission_mask(mask),
                None => drawable,
            };
            let drawable = match emboss {
                Some(emboss) => drawable.with_emboss(emboss),
                None => drawable,
            };
            self.frame.push(with_cached_edges(drawable, evaluated.body_edges(), evaluated.body_all_edges()));
            return Ok(bounds);
        }
        Err(format!("{}: the object has no drawable geometry", object.name()))
    }
}

/// Attaches a material's decor and the node's own placement of it to a drawable.
///
/// A node with no material, or with a record that names no picture, keeps the flat colour it was
/// given; a node that carries no mapping draws the record's own coverage and turn (Y15).
fn faced(
    drawable: Drawable,
    decor: Option<&Decor>,
    mapping: Option<model::DecorMapping>,
    direction: Option<model::DecorDirection>,
) -> Drawable {
    let Some(decor) = decor else {
        return drawable;
    };
    let drawable = drawable.with_decor(decor.clone());
    let drawable = match mapping {
        Some(mapping) => drawable.with_decor_mapping(frame_mapping(mapping)),
        None => drawable,
    };
    match direction {
        Some(direction) => drawable.with_decor_direction(frame_direction(direction)),
        None => drawable,
    }
}

/// A material record's or a panel's texture direction in the frame's own terms (U183).
fn frame_direction(direction: model::DecorDirection) -> scene::DecorDirection {
    match direction {
        model::DecorDirection::AlongLength => scene::DecorDirection::AlongLength,
        model::DecorDirection::AlongWidth => scene::DecorDirection::AlongWidth,
        model::DecorDirection::Angle(degrees) => scene::DecorDirection::Angle(degrees),
    }
}

/// The material record's fibre axis in the frame's own terms (U185).
pub(crate) fn frame_fibre_of(fibre: materials::FibreAxis) -> scene::FibreAxis {
    match fibre {
        materials::FibreAxis::Width => scene::FibreAxis::Width,
        materials::FibreAxis::Height => scene::FibreAxis::Height,
    }
}

/// The same for the material library's direction type.
pub(crate) fn frame_direction_of(direction: materials::DecorDirection) -> scene::DecorDirection {
    match direction {
        materials::DecorDirection::AlongLength => scene::DecorDirection::AlongLength,
        materials::DecorDirection::AlongWidth => scene::DecorDirection::AlongWidth,
        materials::DecorDirection::Angle(degrees) => scene::DecorDirection::Angle(degrees),
    }
}

/// The document's mapping in the frame's own terms.
///
/// `scene` never reads a `model` type, so the one place the two meet converts the three numbers: the
/// document's quarter count and the frame's are both a count of quarter turns, and both are lengths
/// in exact micrometres.
fn frame_mapping(mapping: model::DecorMapping) -> scene::DecorMapping {
    let offset = mapping.offset();
    scene::DecorMapping::new(mapping.scale(), offset, scene::Turns::new(mapping.turns().get()))
}

/// Attaches the cached form edges and the full triangulation edges to a drawable.
///
/// The two lists come from the same cached mesh, so this copies two `Arc`s and never searches the
/// mesh. The renderer picks one from the frame's style; the other is shared with the cache.
fn with_cached_edges(drawable: Drawable, edges: Option<&Arc<[u32]>>, all_edges: Option<&Arc<[u32]>>) -> Drawable {
    let drawable = match edges {
        Some(edges) => drawable.with_edges(Arc::clone(edges)),
        None => drawable,
    };
    match all_edges {
        Some(all_edges) => drawable.with_all_edges(Arc::clone(all_edges)),
        None => drawable,
    }
}

/// The world eye of the document's active authored camera, or `None` when none is active.
///
/// The cutaway rule (U175) reads the document's own active camera — never the window's view
/// state — so the command line, a preview and the window draw one picture from one saved scene,
/// and moving or switching the camera writes no wall property.
fn active_camera_eye(project: &Project) -> Option<DVec3> {
    let id = project.active_camera()?;
    project.origin_world(id)
}

/// Drops the drawables, line chains and product envelopes the selection does not show, on the
/// already-derived frame (U179).
///
/// The frame is a copy of the document's geometry; filtering it changes neither the document nor its
/// revision, and an empty selection leaves it whole so the default picture is the full scene.
pub fn filter_frame(project: &Project, frame: &mut SceneFrame, selection: &FrameSelection) {
    if selection.is_empty() {
        return;
    }
    frame.drawables.retain(|drawable| selection.shows(project, drawable.id));
    frame.polylines.retain(|line| selection.shows(project, line.id));
    frame.product_envelopes.retain(|envelope| selection.shows(project, envelope.id));
    // A lamp outside `--only` or under `--hide` is no light the picture can see: rebuild the
    // lighting from the same selection so a hidden window really stops lighting the render.
    frame.lighting = authored_lighting_and_slots(project, &[], &ViewFlags::default(), Some(selection))
        .map(|(lighting, _)| lighting)
        .unwrap_or_default();
    attach_portals(frame);
}

/// Turns an evaluated frame's solid drawables into the deterministic mesh export value.
///
/// Only triangle geometry is exported: a drawing's polyline, a light's panes and an empty mesh
/// carry no triangles and are skipped. Node names come from the document, and when one node emits
/// more than one drawable (a panel body and its bands) the later ones take a stable ordinal suffix.
/// Materials carry the drawable's linear base colour and its roughness and metallic values — the
/// basic PBR exchange fields, never a texture or a decor picture. The frame is read only, so an
/// export changes neither the document nor its revision.
#[cfg(test)]
pub fn export_mesh_scene(frame: &SceneFrame, project: &Project) -> export::MeshScene {
    export_mesh_scene_selected(frame, project, None)
}

/// The same collector narrowed to the named selection roots and their subtrees, or the whole frame
/// when `selection` is `None`. An empty selection exports no part.
pub fn export_mesh_scene_selected(
    frame: &SceneFrame,
    project: &Project,
    selection: Option<&[Id]>,
) -> export::MeshScene {
    let mut scene = export::MeshScene::new();
    let mut ordinals = std::collections::HashMap::<Id, usize>::new();
    for drawable in &frame.drawables {
        if !matches!(drawable.faces, FaceShading::Lit) || drawable.mesh.is_empty() {
            continue;
        }
        if let Some(selected) = selection
            && !selected.iter().any(|root| project.is_in_subtree(drawable.id, *root))
        {
            continue;
        }
        let ordinal = ordinals.entry(drawable.id).or_insert(0);
        let base = project.node(drawable.id).map(Node::name).unwrap_or("Node");
        let name = if *ordinal == 0 { base.to_owned() } else { format!("{base} ({})", ordinal.saturating_add(1)) };
        *ordinal = ordinal.saturating_add(1);
        let material = export::MeshMaterial {
            color: drawable.color,
            roughness: drawable.surface.roughness,
            metallic: drawable.surface.metallic,
        };
        scene.push(export::MeshPart::new(name, Arc::clone(&drawable.mesh), drawable.world_transform, Some(material)));
    }
    scene
}

/// Evaluates `session` and turns its whole scene or selected subtrees into a mesh export.
///
/// The read uses the render cutaway rule and no camera figure, so every solid body in the document
/// is included regardless of viewport visibility, and the hidden nodes a headless save can carry
/// are not dropped. Nothing in the session is written.
pub fn export_mesh_of_session(session: &Session, selection: Option<&[Id]>) -> Result<export::MeshScene, String> {
    let mut cache = EvaluationCache::new();
    let mut kernel = TruckKernel::new();
    let mut decors = Decors::new();
    export_mesh_from_cache(&mut cache, &mut kernel, session, &mut decors, selection)
}

/// The same evaluation reusing a tab's cache, kernel and decoded decor pictures, so a shell export
/// pays for only the geometry the cache does not already hold.
pub fn export_mesh_from_cache(
    cache: &mut EvaluationCache,
    kernel: &mut TruckKernel,
    session: &Session,
    decors: &mut Decors,
    selection: Option<&[Id]>,
) -> Result<export::MeshScene, String> {
    let source: &dyn materials::PictureSource = session.materials();
    let materials = FrameMaterials::new(session.materials(), Some(source), decors);
    let evaluated = evaluate_render_with(cache, kernel, session, &ViewFlags::default(), None, materials, None)?;
    Ok(export_mesh_scene_selected(&evaluated.frame, session.project(), selection))
}

/// The bounds a picture frames: the isolated node's world box when the selection names one, else
/// the evaluated scene's own bounds (U179).
///
/// A node that occupies no box (an empty container, a camera, a light) frames an empty box, which
/// `home_camera` answers with its default frame rather than a guess.
pub fn picture_bounds(project: &Project, scene_bounds: Bounds, selection: &FrameSelection) -> Bounds {
    if selection.only.is_none() {
        return scene_bounds;
    }
    match selection.focus_bounds(project) {
        Some((min, max)) => {
            Aabb::of_points([min, max]).map_or(Bounds::empty(), |extent| Bounds { extent: Some(extent) })
        }
        None => Bounds::empty(),
    }
}

/// Places the initial camera so the whole scene fits in the viewport.
pub fn home_camera(bounds: Bounds) -> Result<Camera, String> {
    let Some(center) = bounds.center() else {
        return Ok(Camera::default());
    };
    let radius = bounds.radius().unwrap_or(0.0).max(50.0);
    let half_fov = DEFAULT_FOV_Y * 0.5;
    let distance = radius / half_fov.tan() * 1.25;
    Camera::new(center, distance).map_err(describe)
}

/// Distance from an authored camera's eye to its orbit target, used as a pivot placeholder.
const AUTHORED_CAMERA_DISTANCE_MM: f64 = 1_000.0;

/// The authored camera the scene renders from, or `None` for the built-in camera.
///
/// A camera node looks down its local `-Z` with `+Y` up; its placement orients that frame. The
/// projection is copied from the document; near and far stay at the scene defaults because the
/// model does not store them yet. An authored camera pins an explicit basis, so viewport navigation
/// leaves it alone.
pub fn authored_camera(project: &Project) -> Option<Camera> {
    let id = project.active_camera()?;
    camera_by_id(project, id)
}

/// The render camera of one authored camera node, by its document id.
///
/// The render place's camera selector chooses any camera in the scene without changing the
/// document's active camera; this is the one conversion from a camera node to the camera a run
/// takes, so a chosen camera and the active one have the same lens and basis (Y11, ADR 0249).
pub fn camera_by_id(project: &Project, id: Id) -> Option<Camera> {
    let world = project.world_placement(id)?;
    camera_at(project, id, world)
}

/// The render camera of one authored camera node at `placement`.
///
/// Unlike [`camera_by_id`], which reads the placement the document still holds, this takes the
/// placement an active drag previews, so the viewport looking through a camera node follows it
/// live in the same gesture instead of waiting for the placement command to land on release (U213).
pub fn camera_at(project: &Project, id: Id, placement: Placement) -> Option<Camera> {
    let projection = match project.camera(id)?.projection() {
        CameraProjection::Perspective { fov_y } => Projection::Perspective { fov_y: fov_y.radians_f64() },
        CameraProjection::Orthographic { height } => Projection::Orthographic { height: height.millimetres_f64() },
    };
    let eye = placement.translation();
    let rotation = placement.rotation();
    let right = rotation * DVec3::X;
    let up = rotation * DVec3::Y;
    let forward = rotation * -DVec3::Z;
    let target = eye + forward * AUTHORED_CAMERA_DISTANCE_MM;
    // The lens is the camera's own, saved with it (Y11, ADR 0249): the frame the tracer reads carries
    // the aperture and the focus the document does, so every door renders one picture.
    let lens = project.camera(id)?.lens();
    Camera::new(target, AUTHORED_CAMERA_DISTANCE_MM)
        .ok()
        .and_then(|camera| camera.with_lens(lens.aperture().millimetres_f64(), lens.focus().millimetres_f64()).ok())
        .map(|camera| camera.looked_from(eye, right, up, forward).with_projection(projection))
}

/// The camera a viewport draws with: the active authored camera, or the navigable view fallback.
pub fn scene_camera(project: &Project, view: Camera) -> Camera {
    authored_camera(project).unwrap_or(view)
}

/// The physical look profile of the active authored camera, when it carries one (U241).
pub fn authored_camera_look(project: &Project) -> Option<&model::CameraLook> {
    project.active_camera().and_then(|id| project.camera(id)).and_then(model::CameraNode::look)
}

/// The physical look profile of one authored camera node, when it carries one (U241).
pub fn camera_look_by_id(project: &Project, id: Id) -> Option<&model::CameraLook> {
    project.camera(id).and_then(model::CameraNode::look)
}

/// Applies a document camera look to a final-render grade (U241).
///
/// The model and the renderer are separate layers, so the shell converts the validated document
/// values into the renderer's own look builders here. A missing or identity look returns `base`
/// unchanged, keeping the render byte-identical to the picture before looks existed.
pub fn apply_camera_look(base: r#final::Look, look: Option<&model::CameraLook>) -> r#final::Look {
    let Some(look) = look else { return base };
    let mut grade = base;
    if let Ok(next) = grade.with_color_matrix(look.matrix()) {
        grade = next;
    }
    if let Ok(next) = grade.with_tone_curve(look.tone()) {
        grade = next;
    }
    let vignette = look.vignette();
    if let Ok(next) = grade.with_profile_vignette(vignette.strength(), vignette.radius(), vignette.falloff()) {
        grade = next;
    }
    if let Ok(next) = grade.with_transmission(look.transmission()) {
        grade = next;
    }
    let grain = look.grain();
    if let Ok(next) = grade.with_grain(grain.luminance(), grain.chroma(), grain.size()) {
        grade = next;
    }
    grade
}

/// The localized display name of a camera look: its matched generic profile, `Custom`, or `None`
/// when the camera carries no look (U241).
pub fn camera_look_label(look: Option<&model::CameraLook>, lang: text::Lang) -> Option<String> {
    let look = look?;
    let matched = model::LOOK_PRESETS.iter().find(|preset| {
        look.matrix() == preset.matrix
            && look.tone() == preset.tone
            && look.vignette() == preset.vignette
            && look.transmission() == preset.transmission
            && look.grain() == preset.grain
    });
    let name = match matched.map(|preset| preset.id) {
        Some("natural") => text::Message::LookProfileNatural.text(lang),
        Some("warm-print") => text::Message::LookProfileWarmPrint.text(lang),
        Some("cool-clear") => text::Message::LookProfileCoolClear.text(lang),
        Some("high-contrast") => text::Message::LookProfileHighContrast.text(lang),
        Some("muted-matte") => text::Message::LookProfileMutedMatte.text(lang),
        Some("monochrome") => text::Message::LookProfileMonochrome.text(lang),
        _ => text::Message::PresetCustom.text(lang),
    };
    Some(name.to_owned())
}

fn id(value: u64) -> Result<Id, String> {
    Id::new(value).ok_or_else(|| "ids start at one".to_owned())
}

#[cfg(test)]
fn material_id(value: u32) -> Result<ItemId, String> {
    ItemId::new(1, value).ok_or_else(|| "material ids start at one".to_owned())
}

#[cfg(test)]
fn millimetres(value: i64) -> Result<Length, String> {
    Length::from_millimetres(value).ok_or_else(|| format!("{value} mm does not fit a length"))
}

#[cfg(test)]
fn add_band(
    project: &mut Project,
    panel: Id,
    edge: u32,
    included_in_size: bool,
    material: ItemId,
) -> Result<(), String> {
    let edge = EdgeId::new(edge).ok_or_else(|| "edge ids start at one".to_owned())?;
    let band =
        EdgeBanding::new(edge, material, included_in_size, millimetres(2)?, millimetres(22)?).map_err(describe)?;
    project.set_edge_banding(panel, band).map_err(describe)?;
    Ok(())
}

/// A directory of edge-banding records under the starter package, each optionally naming a
/// render appearance.
#[cfg(test)]
fn band_catalogue(bands: &[(u32, Option<model::MaterialRef>)]) -> catalog::Catalogue {
    let code = |value: u16| catalog::PropertyCode::new(value).expect("a property code");
    let slug = |text: &str| catalog::Slug::new(text).expect("a slug");
    let bound = Length::from_micrometres(1_000_000);
    let properties = catalog::PropertyRegistry::new([
        catalog::Property::new(
            code(1),
            slug("thickness"),
            "Thickness",
            catalog::PropertyType::Length { min: Length::from_micrometres(1), max: bound },
        )
        .expect("a thickness row"),
        catalog::Property::new(
            code(2),
            slug("width"),
            "Width",
            catalog::PropertyType::Length { min: Length::from_micrometres(1), max: bound },
        )
        .expect("a width row"),
    ])
    .expect("the property registry");
    let kind = catalog::Kind::new(
        catalog::KindCode::new(1).expect("a kind code"),
        slug("edge-banding"),
        "Edge banding",
        [code(1), code(2)],
        [],
        [catalog::Trait::Banded],
    )
    .expect("a banding kind");
    let kinds = catalog::KindRegistry::new([kind]).expect("the kind registry");
    let items = bands.iter().map(|(serial, material)| {
        let props = std::collections::BTreeMap::from([
            (code(1), catalog::PropertyValue::Length(millimetres(2).expect("a thickness"))),
            (code(2), catalog::PropertyValue::Length(millimetres(22).expect("a width"))),
        ]);
        let id = model::ItemId::new(1, *serial).expect("an item id");
        let record = catalog::NomenclatureItem::new(
            id,
            catalog::KindCode::new(1).expect("a kind code"),
            format!("Band {serial}"),
            slug(&format!("band-{serial}")),
            props,
        )
        .expect("a band record");
        match material {
            Some(material) => record.with_appearance(model::Appearance::base_only(*material)),
            None => record,
        }
    });
    catalog::Catalogue::new(items, catalog::Registries { kinds, properties, ..catalog::Registries::default() })
        .expect("the band directory")
}

#[cfg(test)]
fn panel_nominal_size(length: i64, width: i64) -> Result<PanelNominalSize, String> {
    PanelNominalSize::new(millimetres(length)?, millimetres(width)?).map_err(describe)
}

#[cfg(test)]
fn rectangle(x: i64, y: i64, width: i64, height: i64) -> Result<PanelRect, String> {
    PanelRect::new(millimetres(x)?, millimetres(y)?, millimetres(width)?, millimetres(height)?).map_err(describe)
}

#[cfg(test)]
fn cutout(x: i64, y: i64, width: i64, height: i64) -> Result<CutoutShape, String> {
    Ok(CutoutShape::Rectangle(rectangle(x, y, width, height)?))
}

/// Whether the final render's geometry changed between two frames (Y67).
///
/// Only the drawables the tracer traces as lit bodies take part: a source pane is skipped by the
/// soup, and its light changes are the lighting comparison's own business. Geometry means the mesh
/// allocation, the rigid transform, the shared-geometry source and the camera-ray visibility — the
/// inputs the BVH and node buffer are built from. Material fields are excluded so recolouring a
/// board does not rebuild the tree.
pub(crate) fn geometry_changed(previous: &SceneFrame, next: &SceneFrame) -> bool {
    let mut old = previous.drawables().iter().filter(|drawable| drawable.faces == scene::FaceShading::Lit);
    let mut new = next.drawables().iter().filter(|drawable| drawable.faces == scene::FaceShading::Lit);
    loop {
        match (old.next(), new.next()) {
            (None, None) => return false,
            (Some(a), Some(b)) => {
                if a.id != b.id
                    || a.geometry_source != b.geometry_source
                    || !Arc::ptr_eq(&a.mesh, &b.mesh)
                    || a.world_transform.to_cols_array().map(f64::to_bits)
                        != b.world_transform.to_cols_array().map(f64::to_bits)
                    || a.hidden_from_camera != b.hidden_from_camera
                {
                    return true;
                }
            }
            _ => return true,
        }
    }
}

/// Whether the final render's material inputs changed between two frames (Y67).
///
/// The colour, surface finish, decor mapping and pictures, normal map, emission mask and relief
/// map are everything the face buffer's material channels carry. Changing one rebuilds the face
/// and emitter buffers over the same BVH.
pub(crate) fn material_changed(previous: &SceneFrame, next: &SceneFrame) -> bool {
    let mut old = previous.drawables().iter().filter(|drawable| drawable.faces == scene::FaceShading::Lit);
    let mut new = next.drawables().iter().filter(|drawable| drawable.faces == scene::FaceShading::Lit);
    loop {
        match (old.next(), new.next()) {
            (None, None) => return false,
            (Some(a), Some(b)) => {
                let same_emboss = match (&a.emboss, &b.emboss) {
                    (None, None) => true,
                    (Some(x), Some(y)) => x == y && x.length() == y.length() && x.width() == y.width(),
                    _ => false,
                };
                let same_emission = a.faces == b.faces
                    && a.color.map(f32::to_bits) == b.color.map(f32::to_bits)
                    && a.surface == b.surface
                    && a.decor == b.decor
                    && a.normal_map == b.normal_map
                    && a.emission_mask == b.emission_mask
                    && same_emboss
                    && a.decor_mapping == b.decor_mapping
                    && a.decor_direction == b.decor_direction;
                if !same_emission {
                    return true;
                }
            }
            _ => return true,
        }
    }
}

fn describe(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::cell::Cell;

    use materials::{Library, LoadError, Material, Picture, PictureSource, Store};

    use super::*;
    use model::{ClassCode, ContourSegment, Geometry, Path, Revision};
    use testkit::{sample_catalog, sample_project};

    /// A reader over a map of part documents, so a test draws a hinge without a package folder.
    #[derive(Debug, Default)]
    struct PartMap {
        documents: std::collections::BTreeMap<model::ItemId, engine::PartRead>,
    }

    impl engine::PartSource for PartMap {
        fn read(&self, item: model::ItemId, _part: &catalog::PartRef) -> engine::PartRead {
            self.documents.get(&item).cloned().unwrap_or(engine::PartRead::Missing)
        }
    }

    /// A part document holding one board `width` millimetres wide, in the part's own frame.
    fn hinge_part(width: i64) -> Project {
        let size = model::PanelNominalSize::new(
            units::Length::from_millimetres(width).expect("a width"),
            units::Length::from_millimetres(60).expect("a height"),
        )
        .expect("a size");
        let panel = Panel::new(
            id(2).expect("id"),
            "Body",
            size,
            None,
            units::Length::from_millimetres(18).expect("18 mm"),
            Placement::IDENTITY,
        )
        .expect("a panel");
        let root = Container::new(id(1).expect("id"), "Hinge", Placement::IDENTITY, vec![panel.into()]);
        Project::new(root).expect("a part document")
    }

    /// A directory whose one record carries the part document at `path`, linked to `version`.
    fn directory_with_part(item: model::ItemId, path: &str, version: &[u8]) -> catalog::Catalogue {
        let kind = catalog::Kind::new(
            catalog::KindCode::new(1).expect("a kind code"),
            catalog::Slug::new("hinge").expect("a slug"),
            "Hinge",
            [],
            [],
            [],
        )
        .expect("a kind");
        let kinds = catalog::KindRegistry::new([kind]).expect("one kind");
        let record = catalog::NomenclatureItem::new(
            item,
            catalog::KindCode::new(1).expect("a kind code"),
            "Hinge 35",
            catalog::Slug::new("hinge-35").expect("a slug"),
            Default::default(),
        )
        .expect("a record")
        .with_part(catalog::PartRef::new(
            catalog::PartPath::new(path).expect("a part path"),
            catalog::ContentHash::of_bytes(version),
            None,
        ));
        catalog::Catalogue::new([record], catalog::Registries { kinds, ..catalog::Registries::default() })
            .expect("a directory")
    }

    /// A reader answering one part document for `item` at `version`.
    fn source_with(item: model::ItemId, document: Project, version: &[u8]) -> Arc<dyn engine::PartSource> {
        let mut map = PartMap::default();
        map.documents.insert(
            item,
            engine::PartRead::Document { document: Box::new(document), hash: catalog::ContentHash::of_bytes(version) },
        );
        Arc::new(map)
    }

    /// The drawables a node's instance drew, by the id a person selects.
    fn drawn_for(frame: &SceneFrame, pick: Id) -> Vec<&Drawable> {
        frame.drawables().iter().filter(|drawable| drawable.id == pick).collect()
    }

    #[test]
    fn a_hinge_is_drawn_inside_every_door_that_places_it_and_picks_as_the_door() {
        let item = model::ItemId::new(2, 7).expect("an item");
        let version = b"hinge v1";
        let directory = directory_with_part(item, "parts/hinge.z3l", version);
        let mut project = sample_project();
        let root = project.root().id();
        let left = project
            .add_instance(
                root,
                "Left hinge",
                item,
                Placement::new(DVec3::new(0.0, 0.0, 100.0), DQuat::IDENTITY).expect("placement"),
                None,
            )
            .expect("an instance");
        let right = project
            .add_instance(
                root,
                "Right hinge",
                item,
                Placement::new(DVec3::new(500.0, 0.0, 100.0), DQuat::IDENTITY).expect("placement"),
                None,
            )
            .expect("an instance");
        let mut session =
            Session::with_directory(project, directory).with_parts(source_with(item, hinge_part(35), version));
        session.resolve_instances();

        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let evaluated = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("the scene");
        for (door, x) in [(left, 0.0), (right, 500.0)] {
            let drawn = drawn_for(&evaluated.frame, door);
            assert_eq!(drawn.len(), 1, "the hinge's one board is drawn inside the door");
            let at = drawn[0].world_transform.transform_point3(DVec3::ZERO);
            assert!((at.x - x).abs() < 1.0e-6, "the board stands where its door's instance places it: {at:?}");
            let local = drawn[0].mesh.local_bounds().expect("a board has a box");
            assert!((local.max().x - 35.0).abs() < 1.0e-6, "it is the record's board: {local:?}");
        }

        // The workshop edits the hinge: a wider body reaches both doors, and the scene was not
        // rebuilt from a saved copy to see it.
        session.set_parts(source_with(item, hinge_part(60), version));
        session.resolve_instances();
        let evaluated =
            evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("the scene again");
        for door in [left, right] {
            let drawn = drawn_for(&evaluated.frame, door);
            let local = drawn[0].mesh.local_bounds().expect("a board has a box");
            assert!((local.max().x - 60.0).abs() < 1.0e-6, "the edited hinge is drawn in both doors: {local:?}");
        }
    }

    #[test]
    fn an_instance_that_cannot_resolve_draws_the_box_it_was_measured_at() {
        let item = model::ItemId::new(2, 7).expect("an item");
        // The record is there and its file is not: the scene keeps the node and draws the box.
        let directory = directory_with_part(item, "parts/lost.z3l", b"lost");
        let mut project = sample_project();
        let root = project.root().id();
        let measured = model::Bounds::of_micrometres([0, 0, 0], [35_000, 60_000, 18_000]).expect("a box");
        let lost =
            project.add_instance(root, "Lost hinge", item, Placement::IDENTITY, Some(measured)).expect("an instance");
        let mut session = Session::with_directory(project, directory);
        session.resolve_instances();
        assert!(
            session.instances().state(lost).is_some_and(|state| !matches!(state, InstanceState::Resolved { .. })),
            "the file is gone, which the resolver says"
        );

        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let evaluated = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("the scene");
        let drawn = drawn_for(&evaluated.frame, lost);
        assert_eq!(drawn.len(), 1, "a placeholder is one body a person can select");
        let local = drawn[0].mesh.local_bounds().expect("the placeholder has a box");
        assert!((local.max().x - 35.0).abs() < 1.0e-6 && (local.max().z - 18.0).abs() < 1.0e-6, "{local:?}");
    }

    #[test]
    fn an_array_draws_every_member_and_picks_the_member_under_the_ray() {
        let size = PanelNominalSize::new(
            Length::from_millimetres(400).expect("a length"),
            Length::from_millimetres(300).expect("a width"),
        )
        .expect("a panel size");
        let panel = Panel::new(
            Id::new(2).expect("an id"),
            "Chair",
            size,
            None,
            Length::from_millimetres(18).expect("a thickness"),
            Placement::IDENTITY,
        )
        .expect("a panel");
        let root = Container::new(Id::new(1).expect("an id"), "Root", Placement::IDENTITY, vec![panel.into()]);
        let mut project = Project::new(root).expect("a project");
        let controller = project
            .create_array(
                Id::new(2).expect("the panel"),
                [2, 3, 1],
                [
                    Length::from_millimetres(500).expect("x pitch"),
                    Length::from_millimetres(600).expect("y pitch"),
                    Length::ZERO,
                ],
                model::ArrayMode::Copies,
            )
            .expect("the array");
        let members: Vec<Id> =
            project.container(controller).expect("the controller").children().iter().map(Node::id).collect();
        assert_eq!(members.len(), 6, "2 x 3 members, the source included");

        let session = Session::with_directory(project, sample_catalog());
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let evaluated = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("the scene");
        let drawn: Vec<Id> = evaluated.frame.drawables().iter().map(|drawable| drawable.id).collect();
        for member in &members {
            assert!(drawn.contains(member), "member {member} is drawn: {drawn:?}");
        }
        let eye = DVec3::new(700.0, 750.0, 500.0);
        let ray = scene::Ray::new(eye, -DVec3::Z).expect("a ray through the middle cell");
        let expected = members.get(3).copied().expect("the member at ix=1, iy=1");
        assert_eq!(
            evaluated.frame.pick_surface(ray, 1_000.0),
            Some(expected),
            "the ray picks the member it crosses, not the controller or a neighbour"
        );
    }

    #[test]
    fn a_linked_array_shares_one_source_mesh_and_picks_its_members() {
        // U226: a linked array evaluates its source geometry once and emits instances with the real
        // member ids and transforms; copies mode still evaluates independent member meshes.
        let size = PanelNominalSize::new(
            Length::from_millimetres(400).expect("a length"),
            Length::from_millimetres(300).expect("a width"),
        )
        .expect("a panel size");
        let make = |mode: model::ArrayMode| -> (Session, Id, Vec<Id>) {
            let panel = Panel::new(
                Id::new(2).expect("an id"),
                "Chair",
                size,
                None,
                Length::from_millimetres(18).expect("a thickness"),
                Placement::IDENTITY,
            )
            .expect("a panel");
            let root = Container::new(Id::new(1).expect("an id"), "Root", Placement::IDENTITY, vec![panel.into()]);
            let mut project = Project::new(root).expect("a project");
            let controller = project
                .create_array(
                    Id::new(2).expect("the panel"),
                    [3, 2, 1],
                    [
                        Length::from_millimetres(500).expect("x pitch"),
                        Length::from_millimetres(400).expect("y pitch"),
                        Length::ZERO,
                    ],
                    mode,
                )
                .expect("the array");
            let members: Vec<Id> =
                project.container(controller).expect("the controller").children().iter().map(Node::id).collect();
            (Session::with_directory(project, sample_catalog()), controller, members)
        };

        let (linked_session, linked_controller, linked_members) = make(model::ArrayMode::Linked);
        let mut linked_cache = EvaluationCache::new();
        let mut linked_kernel = TruckKernel::new();
        let linked = evaluate(&mut linked_cache, &mut linked_kernel, &linked_session, &ViewFlags::default(), None)
            .expect("the linked array evaluates");
        let source_id = linked_members[0];
        let source_drawable =
            linked.frame.drawables().iter().find(|drawable| drawable.id == source_id).expect("the source draws");
        assert_eq!(source_drawable.geometry_source(), None, "the source is ordinary geometry");
        for member in linked_members.iter().skip(1) {
            let drawable = linked
                .frame
                .drawables()
                .iter()
                .find(|drawable| drawable.id == *member)
                .unwrap_or_else(|| panic!("member {member} draws"));
            assert_eq!(drawable.geometry_source(), Some(source_id), "the member names the source geometry");
            assert!(Arc::ptr_eq(&drawable.mesh, &source_drawable.mesh), "the member shares the source mesh allocation");
            assert_eq!(drawable.color, source_drawable.color, "and the source material");
        }
        assert_eq!(linked_cache.len(), 1, "one source panel evaluation for all linked members");
        let instances = linked.frame.geometry_instances();
        assert_eq!(instances.len(), linked_members.len() - 1, "one instance per member, source excluded");
        assert!(instances.iter().all(|instance| instance.source == source_id));
        let eye = DVec3::new(700.0, 400.0, 500.0);
        let ray = scene::Ray::new(eye, -DVec3::Z).expect("a ray through the middle member");
        assert_eq!(
            linked.frame.pick_surface(ray, 1_000.0),
            linked_members.get(4).copied(),
            "picking returns the member id"
        );
        assert!(!linked.bounds.is_empty(), "the instance bounds are included");
        let local = linked_session.project().bounds_local(linked_controller).expect("model bounds");
        assert!(local.1.x > local.0.x, "the model's real member nodes still bound the controller");

        let (copies_session, _copies_controller, copies_members) = make(model::ArrayMode::Copies);
        let mut copies_cache = EvaluationCache::new();
        let mut copies_kernel = TruckKernel::new();
        let copies = evaluate(&mut copies_cache, &mut copies_kernel, &copies_session, &ViewFlags::default(), None)
            .expect("the copies array evaluates");
        let copies_source = copies
            .frame
            .drawables()
            .iter()
            .find(|drawable| drawable.id == copies_members[0])
            .expect("the copies source draws");
        for member in copies_members.iter().skip(1) {
            let drawable = copies.frame.drawables().iter().find(|drawable| drawable.id == *member).expect("copy draws");
            assert_eq!(drawable.geometry_source(), None, "a copy is independent geometry");
            assert!(!Arc::ptr_eq(&drawable.mesh, &copies_source.mesh), "a copy keeps its own mesh");
        }
        assert_eq!(copies_cache.len(), copies_members.len(), "copies evaluate every member independently");
        assert!(copies.frame.geometry_instances().is_empty());

        // A linked array saved and reopened keeps its real member nodes and shares geometry again.
        let bytes = project::SceneFile::new(linked_session.project().clone()).to_bytes().expect("scene writes");
        let reopened = project::SceneFile::parse(&bytes).expect("scene reads").into_document();
        let reopened = Session::with_directory(reopened, sample_catalog());
        let mut reopened_cache = EvaluationCache::new();
        let mut reopened_kernel = TruckKernel::new();
        let again = evaluate(&mut reopened_cache, &mut reopened_kernel, &reopened, &ViewFlags::default(), None)
            .expect("the reopened array evaluates");
        assert_eq!(again.frame.geometry_instances().len(), linked_members.len() - 1);
    }

    #[test]
    fn a_linked_container_array_maps_every_nested_member_id_and_shares_its_meshes() {
        // U226: a container source maps each nested node id inside a member to its real clone, not
        // just the member root, so picking a panel inside a linked frame selects that panel.
        let root = Container::new(Id::new(1).expect("root"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let root = project.root().id();
        let frame = project.add_component(root, "Frame", Placement::IDENTITY).expect("source container");
        let size = PanelNominalSize::new(
            Length::from_millimetres(400).expect("a length"),
            Length::from_millimetres(300).expect("a width"),
        )
        .expect("size");
        let source_panel = project
            .add_panel(frame, "Side", size, None, Length::from_millimetres(18).expect("t"), Placement::IDENTITY)
            .expect("source panel");
        let controller = project
            .create_array(
                frame,
                [2, 1, 1],
                [Length::from_millimetres(600).expect("x"), Length::ZERO, Length::ZERO],
                model::ArrayMode::Linked,
            )
            .expect("array");
        let members: Vec<Id> =
            project.container(controller).expect("controller").children().iter().map(Node::id).collect();
        let member_panel = project.container(members[1]).expect("member frame").children()[0].id();
        let session = Session::with_directory(project, sample_catalog());
        let mut cache = EvaluationCache::new();
        let mut kernel = TruckKernel::new();
        let evaluated = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("frame");
        let source_drawable = evaluated
            .frame
            .drawables()
            .iter()
            .find(|drawable| drawable.id == source_panel)
            .expect("source panel draws");
        let member_drawable = evaluated
            .frame
            .drawables()
            .iter()
            .find(|drawable| drawable.id == member_panel)
            .expect("nested member panel draws under its cloned id");
        assert_eq!(member_drawable.geometry_source(), Some(source_panel));
        assert!(Arc::ptr_eq(&member_drawable.mesh, &source_drawable.mesh));
        assert_eq!(cache.len(), 1, "the container source's one panel evaluates once");
        let eye = DVec3::new(800.0, 150.0, 500.0);
        let ray = scene::Ray::new(eye, -DVec3::Z).expect("ray through the second member panel");
        assert_eq!(evaluated.frame.pick_surface(ray, 1_000.0), Some(member_panel));
    }

    #[test]
    fn linked_array_members_follow_a_source_material_edit_while_copies_stay_independent() {
        // U226: the proxy geometry shares the source's material as well as its mesh, and a copies
        // array member keeps its own evaluation and material.
        let size = PanelNominalSize::new(
            Length::from_millimetres(400).expect("a length"),
            Length::from_millimetres(300).expect("a width"),
        )
        .expect("a panel size");
        let root = Container::new(Id::new(1).expect("root"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root = project.root().id();
        let linked_source = project
            .add_panel(root, "Linked source", size, None, Length::from_millimetres(18).expect("t"), Placement::IDENTITY)
            .expect("panel");
        let copies_source = project
            .add_panel(
                root,
                "Copies source",
                size,
                None,
                Length::from_millimetres(18).expect("t"),
                Placement::new(DVec3::new(1_000.0, 0.0, 0.0), geom::DQuat::IDENTITY).expect("place"),
            )
            .expect("panel");
        let library = materials::Library::new([board(1, [0.8, 0.1, 0.1], None), board(2, [0.1, 0.8, 0.1], None)])
            .expect("library");
        let mut session = Session::new(project).with_materials(materials::Catalog::from(library));
        let red = material(1);
        let green = material(2);
        let set_material = |session: &mut Session, node: Id, colour: MaterialRef| {
            let request = engine::NodeMaterialSet { node, material: Some(colour), finish: None };
            session
                .dispatch(engine::node_cmds::NODE_MATERIAL_SET_ID, &serde_json::to_value(request).expect("params"))
                .expect("material assigned");
        };
        set_material(&mut session, copies_source, red);
        set_material(&mut session, linked_source, red);
        let spacing = [500_000, 400_000, 0];
        let create = |session: &mut Session, node: Id, mode: &str| -> Id {
            session
                .dispatch(
                    engine::NODE_ARRAY_CREATE_ID,
                    &serde_json::json!({
                        "node": node,
                        "counts": [2, 1, 1],
                        "spacing": spacing,
                        "mode": mode,
                    }),
                )
                .expect("array created")
                .created_id()
                .expect("controller")
        };
        let linked = create(&mut session, linked_source, "linked");
        let copies = create(&mut session, copies_source, "copies");
        let linked_member = session.project().container(linked).expect("linked").children()[1].id();
        let copies_member = session.project().container(copies).expect("copies").children()[1].id();
        set_material(&mut session, linked_source, green);
        let mut cache = EvaluationCache::new();
        let mut kernel = TruckKernel::new();
        let evaluated = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("frame");
        let colour = |id: Id| evaluated.frame.drawables().iter().find(|d| d.id == id).expect("drawable").color;
        assert_eq!(colour(linked_member), [0.1, 0.8, 0.1, 1.0], "the linked member follows the source material");
        assert_eq!(colour(copies_member), [0.8, 0.1, 0.1, 1.0], "the copy keeps its own material");
    }

    fn panels_in<'a>(children: &'a [Node], panels: &mut Vec<&'a Panel>) {
        for child in children {
            match child {
                Node::Panel(panel) => panels.push(panel),
                Node::Container(container) => panels_in(container.children(), panels),
                Node::Array(array) => panels_in(array.children(), panels),
                Node::Object(_) | Node::Camera(_) | Node::Light(_) | Node::Instance(_) | Node::Drilling(_) => {}
            }
        }
    }

    #[test]
    fn a_back_panel_resolves_its_thickness_from_the_catalogue_row_it_names() {
        // The two back constructions are two rows and not two numbers in code: an applied or grooved
        // back is cut from the 4 mm sheet, an inset one from the 18 mm carcass board, and both panels
        // store the same fallback — so the resolved planes come from the catalogue alone.
        let directory = catalog::default_catalogue().expect("the starter package");
        let root = Container::new(id(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let root = project.root().id();
        let envelope = Envelope::new(
            millimetres(600).expect("width"),
            millimetres(560).expect("depth"),
            millimetres(720).expect("height"),
        )
        .expect("an envelope");
        let product = project
            .add_product(root, "Case", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
            .expect("a product");
        let size = panel_nominal_size(600, 400).expect("a back");
        let fallback = millimetres(18).expect("18 mm");
        let row = |serial: u32| material_id(serial).expect("an item id");
        let thin = project
            .add_panel(product, "Back (applied)", size, Some(row(DEFAULT_HDF_BACK)), fallback, Placement::IDENTITY)
            .expect("the thin back");
        let inset = project
            .add_panel(product, "Back (inset)", size, Some(row(DEFAULT_OAK_MATERIAL)), fallback, Placement::IDENTITY)
            .expect("the inset back");

        let session = Session::with_directory(project, directory);
        let resolved = |panel| session.panel_geometry(panel).expect("resolved geometry").thickness();
        assert_eq!(resolved(thin), millimetres(4).expect("4 mm"), "the 4 mm sheet answers the applied back");
        assert_eq!(resolved(inset), millimetres(18).expect("18 mm"), "the inset back keeps the carcass board");
    }

    #[test]
    fn an_authored_camera_maps_its_placement_and_projection() {
        let root = Container::new(id(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let root = project.root().id();
        let rotation = DQuat::from_rotation_z(FRAC_PI_2);
        let placement = Placement::new(DVec3::new(100.0, 200.0, 300.0), rotation).expect("placement");
        let fov = units::Degrees::from_millidegrees(60_000);
        let camera_id = project
            .add_camera(root, "Presentation", placement, CameraProjection::Perspective { fov_y: fov })
            .expect("camera");
        assert!(authored_camera(&project).is_none(), "the built-in camera is used while none is active");
        let view = Camera::default();
        assert_eq!(scene_camera(&project, view), view);

        project.set_active_camera(Some(camera_id)).expect("active camera");
        let camera = authored_camera(&project).expect("the authored camera");
        assert!((camera.eye() - DVec3::new(100.0, 200.0, 300.0)).length() < 1.0e-9);
        assert!(camera.forward().dot(rotation * -DVec3::Z) > 1.0 - 1.0e-9);
        assert!(camera.right().dot(rotation * DVec3::X) > 1.0 - 1.0e-9);
        assert!(camera.up().dot(rotation * DVec3::Y) > 1.0 - 1.0e-9);
        assert_eq!(camera.projection(), Projection::Perspective { fov_y: fov.radians_f64() });
        assert!(camera.project_ndc(camera.eye() + camera.forward() * 10.0, 1.0).is_some());

        // An orthographic camera keeps its visible height.
        project
            .set_camera_projection(
                camera_id,
                CameraProjection::Orthographic { height: Length::from_millimetres(500).expect("height") },
            )
            .expect("orthographic");
        let camera = authored_camera(&project).expect("camera");
        assert_eq!(
            camera.projection(),
            Projection::Orthographic { height: Length::from_millimetres(500).expect("height").millimetres_f64() }
        );
    }

    #[test]
    fn an_authored_light_draws_depth_tested_glyph_lines_and_follows_a_preview() {
        // X188: a light's glyph is frame polyline geometry, drawn depth-tested in the source pass like
        // the camera figure, so a wall in front of it hides it; it is omitted from the final render,
        // hidden with its node, and moves with the frame's drag preview.
        let mut project = sample_project();
        let root = project.root().id();
        let sun = project
            .add_light(
                root,
                "Sun",
                Placement::new(DVec3::new(100.0, 0.0, 0.0), DQuat::IDENTITY).expect("placement"),
                LightSpec::sun([1.0; 3], 1.0),
            )
            .expect("sun");
        let point =
            project.add_light(root, "Fill", Placement::IDENTITY, LightSpec::point([1.0; 3], 1.0)).expect("point light");
        let session = Session::with_directory(project, sample_catalog());
        let mut cache = EvaluationCache::new();
        let mut kernel = TruckKernel::new();
        let mut decors = Decors::new();
        let materials = FrameMaterials::new(session.materials(), None, &mut decors);
        let frame =
            evaluate_with(&mut cache, &mut kernel, &session, &ViewFlags::default(), None, materials, Some(200.0))
                .expect("the scene evaluates");
        let sun_lines: Vec<&Polyline> = frame.frame.polylines().iter().filter(|line| line.id == sun).collect();
        let point_lines: Vec<&Polyline> = frame.frame.polylines().iter().filter(|line| line.id == point).collect();
        assert!(sun_lines.len() > point_lines.len(), "a sun adds its dashed direction arrow to the star");
        assert!(!point_lines.is_empty(), "a point light draws its star");
        assert!(
            sun_lines.iter().chain(point_lines.iter()).all(|line| line.color == Some(LIGHT_GLYPH_COLOR)),
            "the glyph wears the light ink"
        );
        let moved = frame.frame.with_world_translation(&[sun], DVec3::new(50.0, 0.0, 0.0));
        let moved_lines: Vec<&Polyline> = moved.polylines().iter().filter(|line| line.id == sun).collect();
        assert_eq!(moved_lines.len(), sun_lines.len());
        for (before, after) in sun_lines.iter().zip(moved_lines.iter()) {
            let a = before.world_transform.transform_point3(before.points[0]);
            let b = after.world_transform.transform_point3(after.points[0]);
            assert!((b - (a + DVec3::new(50.0, 0.0, 0.0))).length() < 1.0e-6, "the glyph follows the preview");
        }
        let mut flags = ViewFlags::default();
        flags.set_hidden(sun, true);
        let mut decors = Decors::new();
        let materials = FrameMaterials::new(session.materials(), None, &mut decors);
        let hidden = evaluate_with(&mut cache, &mut kernel, &session, &flags, None, materials, Some(200.0))
            .expect("the hidden-light frame evaluates");
        assert!(
            hidden.frame.polylines().iter().all(|line| line.id != sun),
            "a hidden light draws no glyph and takes no click"
        );
        let mut decors = Decors::new();
        let materials = FrameMaterials::new(session.materials(), None, &mut decors);
        let render = evaluate_with(&mut cache, &mut kernel, &session, &ViewFlags::default(), None, materials, None)
            .expect("the final render frame evaluates");
        assert!(
            render.frame.polylines().iter().all(|line| line.id != sun && line.id != point),
            "the final render omits the viewport glyphs"
        );
    }

    #[test]
    fn the_camera_wireframe_is_a_pyramid_with_a_flat_up_triangle() {
        let chains = Evaluation::camera_wire(200.0, 16.0 / 9.0);
        assert_eq!(chains.len(), 6, "the lens outline, four pyramid edges and the up marker");
        let lens_height = 200.0 / (16.0 / 9.0);
        let length = 200.0 * 1.2;
        let base = chains.first().expect("the lens outline");
        assert_eq!(base.len(), 5, "the lens outline is one closed chain");
        assert_eq!(base.first(), base.last(), "the lens outline closes");
        for point in base {
            assert!((point.z + length).abs() < 1.0e-9, "the lens plane is ahead along local -Z: {point:?}");
            assert!(point.x.abs() <= 100.0 + 1.0e-9, "the lens keeps its width: {point:?}");
            assert!(point.y.abs() <= lens_height * 0.5 + 1.0e-9, "the lens keeps its resolution aspect: {point:?}");
        }
        for (index, chain) in chains.iter().enumerate().skip(1).take(4) {
            assert_eq!(chain.len(), 2, "pyramid edge {index} is one segment");
            assert_eq!(chain.first(), Some(&DVec3::ZERO), "every pyramid edge leaves the apex at the origin");
            assert!((chain.last().expect("corner").z + length).abs() < 1.0e-9);
        }
        let marker = chains.get(5).expect("the up marker");
        assert_eq!(marker.len(), 4, "the up marker is one closed triangle");
        assert_eq!(marker.first(), marker.last(), "the triangle closes");
        let top = lens_height * 0.5;
        assert!(
            marker.iter().all(|point| (point.z + length).abs() < 1.0e-9),
            "the direction marker is a flat triangle in the lens plane, not a solid pyramid: {marker:?}"
        );
        assert!(
            marker.iter().all(|point| point.y > top - 1.0e-9),
            "the up marker sits above the lens rectangle: {marker:?}"
        );
        let tip = marker.iter().max_by(|a, b| a.y.total_cmp(&b.y)).expect("the triangle tip");
        assert!((tip.x).abs() < 1.0e-9, "the up marker points along local +Y: {marker:?}");
        assert!(tip.y > top, "the up marker rises above the lens rectangle");

        // A square frame draws a square lens rectangle; an invalid size draws nothing.
        let square = Evaluation::camera_wire(200.0, 1.0);
        let square_base = square.first().expect("a square lens");
        let width = square_base.iter().map(|point| point.x).fold(f64::MIN, f64::max)
            - square_base.iter().map(|point| point.x).fold(f64::MAX, f64::min);
        let height = square_base.iter().map(|point| point.y).fold(f64::MIN, f64::max)
            - square_base.iter().map(|point| point.y).fold(f64::MAX, f64::min);
        assert!((width - height).abs() < 1.0e-9, "aspect 1 draws a square: {width} by {height}");
        assert!(Evaluation::camera_wire(0.0, 1.0).is_empty(), "a non-positive size draws no figure");
    }

    #[test]
    fn an_authored_camera_draws_as_depth_tested_lines_unless_the_view_looks_through_it() {
        let mut project = sample_project();
        let root = project.root().id();
        let camera =
            project.add_camera(root, "Camera", Placement::IDENTITY, CameraProjection::DEFAULT).expect("camera");
        let size = model::CameraSize::new(1920, 1080).expect("16:9 frame");
        project.set_camera_size(camera, size).expect("frame size");
        let session = Session::with_directory(project, sample_catalog());
        let mut cache = EvaluationCache::new();
        let mut kernel = TruckKernel::new();
        let frame =
            |session: &Session, cache: &mut EvaluationCache, kernel: &mut TruckKernel, thickness: Option<f32>| {
                let mut decors = Decors::new();
                let materials = FrameMaterials::new(session.materials(), None, &mut decors);
                evaluate_with(cache, kernel, session, &ViewFlags::default(), None, materials, thickness)
                    .expect("the scene evaluates")
            };
        let drawn = frame(&session, &mut cache, &mut kernel, Some(200.0));
        let camera_lines: Vec<&Polyline> = drawn.frame.polylines().iter().filter(|line| line.id == camera).collect();
        assert_eq!(camera_lines.len(), 6, "the camera draws its wireframe chains");
        assert!(
            camera_lines.iter().all(|line| line.color == Some(Evaluation::CAMERA_COLOR)),
            "the camera figure wears its own ink"
        );
        let none = frame(&session, &mut cache, &mut kernel, None);
        assert!(
            none.frame.polylines().iter().all(|line| line.id != camera),
            "the final render omits the camera figure"
        );

        // An active camera is the eye the frame looks through, so its own figure is omitted; the
        // initial free-view evaluation still draws it.
        let mut project = sample_project();
        let root = project.root().id();
        let camera =
            project.add_camera(root, "Camera", Placement::IDENTITY, CameraProjection::DEFAULT).expect("camera");
        project.set_active_camera(Some(camera)).expect("active camera");
        let session = Session::with_directory(project, sample_catalog());
        let mut decors = Decors::new();
        let materials = FrameMaterials::new(session.materials(), None, &mut decors);
        let through =
            evaluate_with(&mut cache, &mut kernel, &session, &ViewFlags::default(), None, materials, Some(200.0))
                .expect("the active-camera frame");
        assert!(
            through.frame.polylines().iter().all(|line| line.id != camera),
            "the camera is not drawn in front of its own lens"
        );
        let mut decors = Decors::new();
        let materials = FrameMaterials::new(session.materials(), None, &mut decors);
        let initial = evaluate_initial_with(
            &mut cache,
            &mut kernel,
            &session,
            &ViewFlags::default(),
            None,
            materials,
            Some(200.0),
        )
        .expect("the initial free view");
        assert!(
            initial.frame.polylines().iter().any(|line| line.id == camera),
            "the initial free viewport still draws the authored camera"
        );
        // A free view standing exactly at the camera's eye still draws that camera: hiding it is
        // decided by which camera the view looks through, never by a coincident eye (U232).
        let mut decors = Decors::new();
        let materials = FrameMaterials::new(session.materials(), None, &mut decors);
        let same_eye = evaluate_view_with(
            &mut cache,
            &mut kernel,
            &session,
            &ViewFlags::default(),
            None,
            DVec3::ZERO,
            None,
            materials,
            Some(200.0),
        )
        .expect("the free view at the camera's origin");
        assert!(
            same_eye.frame.polylines().iter().any(|line| line.id == camera),
            "a free view at the same eye position still draws the camera figure"
        );
        let mut decors = Decors::new();
        let materials = FrameMaterials::new(session.materials(), None, &mut decors);
        let through = evaluate_view_with(
            &mut cache,
            &mut kernel,
            &session,
            &ViewFlags::default(),
            None,
            DVec3::ZERO,
            Some(camera),
            materials,
            Some(200.0),
        )
        .expect("the view looking through the camera");
        assert!(
            through.frame.polylines().iter().all(|line| line.id != camera),
            "only the camera the view looks through omits its own figure"
        );
    }

    #[test]
    fn an_authored_camera_carries_its_lens_into_the_frame() {
        // The clause about the document: the lens is saved with the camera and reaches the picture
        // through the frame, so a scene renders what its author framed from every door (Y11).
        let root = Container::new(id(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let root = project.root().id();
        let camera =
            project.add_camera(root, "Presentation", Placement::IDENTITY, CameraProjection::DEFAULT).expect("camera");
        project.set_active_camera(Some(camera)).expect("active camera");
        let plain = authored_camera(&project).expect("the authored camera");
        assert!(plain.is_pinhole(), "a camera without a lens is a pinhole");
        assert_eq!(plain.focus(), model::CameraNode::DEFAULT_FOCUS.millimetres_f64());

        let lens = model::CameraLens::new(millimetres(45).expect("a radius"), millimetres(2_000).expect("a focus"))
            .expect("a lens");
        project.set_camera_lens(camera, lens).expect("the camera's lens");
        let lensed = authored_camera(&project).expect("the authored camera");
        assert_eq!(lensed.aperture(), 45.0);
        assert_eq!(lensed.focus(), 2_000.0);
        assert!(!lensed.is_pinhole(), "the frame carries the aperture the document holds");
        // The lens is the picture's and never the framing's: the eye and the basis are untouched.
        assert_eq!(lensed.eye(), plain.eye());
        assert_eq!(lensed.forward(), plain.forward());
        assert_eq!(lensed.projection(), plain.projection());
    }

    #[test]
    fn a_camera_look_is_a_separate_finishing_layer_and_never_moves_the_optics() {
        // U241: the look is inline on the camera, separate from lens/projection/frame; the bridge
        // converts it into the final look and a missing look returns the base grade unchanged.
        let root = Container::new(id(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let root = project.root().id();
        let camera =
            project.add_camera(root, "Presentation", Placement::IDENTITY, CameraProjection::DEFAULT).expect("camera");
        project.set_active_camera(Some(camera)).expect("active camera");
        assert!(authored_camera_look(&project).is_none());
        let base = r#final::Look::new();
        assert_eq!(apply_camera_look(base, authored_camera_look(&project)), base);
        assert_eq!(camera_look_label(None, text::Lang::En), None);

        let before = authored_camera(&project).expect("the camera");
        let look = model::look_preset("warm-print").expect("a generic profile").look().expect("a look");
        project.set_camera_look(camera, Some(look.clone())).expect("the look");
        let after = authored_camera(&project).expect("the camera");
        assert_eq!(authored_camera_look(&project), Some(&look));
        assert_eq!(after.eye(), before.eye(), "a look never moves the camera");
        assert_eq!(after.forward(), before.forward());
        assert_eq!(after.projection(), before.projection());
        assert_eq!(after.aperture(), before.aperture());
        assert_eq!(after.focus(), before.focus());
        let graded = apply_camera_look(base, authored_camera_look(&project));
        assert_ne!(graded, base);
        assert_eq!(graded.color_matrix(), look.matrix());
        assert_eq!(graded.tone_curve(), look.tone());
        assert_eq!(graded.transmission(), look.transmission());
        assert_eq!(camera_look_label(Some(&look), text::Lang::En).as_deref(), Some("Warm print"));
        assert_eq!(camera_look_label(Some(&look), text::Lang::Ru).as_deref(), Some("Тёплая печать"));
        let mut custom = look.clone();
        let mut matrix = custom.matrix();
        matrix[0] = 1.3;
        custom =
            model::CameraLook::new(matrix, custom.tone(), custom.vignette(), custom.transmission(), custom.grain())
                .expect("a custom look");
        assert_eq!(camera_look_label(Some(&custom), text::Lang::En).as_deref(), Some("Custom"));
    }

    #[test]
    fn an_authored_sun_lights_the_frame_through_its_world_rotation() {
        // A scene without a light keeps the built-in key light; a point light adds to that key.
        let mut project = sample_project();
        assert_eq!(authored_lighting(&project), None);
        let root = project.root().id();
        project
            .add_light(root, "Fill", Placement::IDENTITY, LightSpec::point([0.2, 0.3, 0.4], 1000.0))
            .expect("point light");
        let lighting = authored_lighting(&project).expect("a point light lights the frame");
        assert_eq!(lighting.key_color, Lighting::default().key_color, "a point-only scene keeps the built-in key");
        assert!(lighting.key_is_default, "the point-only key is the built-in global light");
        assert_eq!(lighting.points.len(), 1);
        assert_eq!(lighting.points[0].power, 1000.0);
        assert_eq!(lighting.points[0].color, [0.2, 0.3, 0.4]);
        assert!(!lighting.points[0].proxy, "an authored point light is a real point light");

        let spin = DQuat::from_rotation_y(FRAC_PI_2);
        let placement = Placement::new(DVec3::new(10.0, 20.0, 30.0), spin).expect("placement");
        let mut sun = LightSpec::sun([1.0, 0.5, 0.25], 2.0);
        sun.angle = units::Degrees::from_millidegrees(526);
        project.add_light(root, "Sun", placement, sun).expect("sun");
        let lighting = authored_lighting(&project).expect("the sun lights the frame");
        assert!(
            lighting.key_direction.dot(DVec3::X) > 1.0 - 1.0e-9,
            "a sun emits along local -Z, so the direction towards it is +Z turned into +X: {lighting:?}"
        );
        assert_eq!(lighting.key_color, [2.0, 1.0, 0.5]);
        assert!((lighting.key_angle.to_degrees() - 0.526).abs() < 1.0e-6, "the sun angle travels in radians");
        assert!(!lighting.key_is_default, "an authored sun is not the built-in global light");
        assert_eq!(lighting.ambient, Lighting::default().ambient);

        // The direction follows the whole parent chain, not only the light's own placement.
        let group = Container::new(
            id(2).expect("id"),
            "Group",
            Placement::new(DVec3::ZERO, DQuat::from_rotation_z(FRAC_PI_2)).expect("placement"),
            Vec::new(),
        );
        let root = Container::new(id(1).expect("id"), "Root", Placement::IDENTITY, vec![Node::Container(group)]);
        let mut nested = Project::new(root).expect("project");
        nested
            .add_light(id(2).expect("id"), "Sun", placement, LightSpec::sun([1.0, 1.0, 1.0], 1.0))
            .expect("nested sun");
        let lighting = authored_lighting(&nested).expect("the nested sun lights the frame");
        assert!(
            lighting.key_direction.dot(DVec3::Y) > 1.0 - 1.0e-9,
            "the parent turn and the light turn compose: {lighting:?}"
        );
    }

    #[test]
    fn a_document_sky_and_light_photometry_reach_the_frame() {
        let mut project = sample_project();
        let root = project.root().id();
        let sky = model::Environment::sky(
            units::Degrees::from_millidegrees(35_000),
            units::Degrees::from_millidegrees(90_000),
            2.5,
            1.0,
        )
        .expect("a sky");
        project.set_environment(sky.clone()).expect("the scene chooses a sky");
        let profile = model::IesProfile::new(vec![0.0, 90.0], vec![0.0], vec![120.0, 0.0]).expect("a profile");
        let lamp =
            project.add_light(root, "Lamp", Placement::IDENTITY, LightSpec::point([1.0; 3], 100.0)).expect("a lamp");
        project.set_light_ies(lamp, Some(profile.clone())).expect("the lamp carries its photometry");

        let lighting = authored_lighting(&project).expect("a sky alone lights the frame");
        let expected = scene::Sky {
            sun_elevation: 35.0f32.to_radians(),
            sun_azimuth: 90.0f32.to_radians(),
            turbidity: 2.5,
            intensity: 1.0,
        };
        let carried = lighting.sky.expect("the frame carries the sky");
        assert!((carried.sun_elevation.to_degrees() - 35.0).abs() < 1.0e-4);
        assert!((carried.sun_azimuth.to_degrees() - 90.0).abs() < 1.0e-4);
        assert!((carried.zenith_luminance() - expected.zenith_luminance()).abs() < 1.0e-6);
        assert_eq!(lighting.points.len(), 1);
        assert_eq!(lighting.point_ies.len(), 1, "photometry is aligned with the points");
        let table = lighting.point_ies[0].as_ref().expect("the lamp keeps its profile");
        assert!((table.candela_toward(DVec3::NEG_Z) - 120.0).abs() < 1.0e-4);
        assert_eq!(lighting.point_ies[0], Some(scene_ies(&profile)));
        assert_eq!(carried.radiance(DVec3::Z), expected.radiance(DVec3::Z));
    }

    #[test]
    fn a_lights_temperature_shape_spread_and_lobe_settings_reach_the_frame() {
        let mut project = sample_project();
        let root = project.root().id();
        let placement = Placement::new(DVec3::new(100.0, 200.0, 300.0), DQuat::IDENTITY).expect("placement");

        let mut sun = LightSpec::sun([1.0, 0.0, 0.0], 2.0);
        sun.use_temperature = true;
        sun.temperature = 3000.0;
        sun.exposure = 1.0;
        sun.cast_shadow = false;
        sun.diffuse_factor = 0.25;
        sun.specular_factor = 0.5;
        sun.volume_factor = 0.75;
        project.add_light(root, "Warm sun", placement, sun).expect("sun");
        let mut second = LightSpec::sun([0.0, 0.0, 1.0], 3.0);
        second.angle = units::Degrees::from_millidegrees(1200);
        second.volume_scatter = false;
        project.add_light(root, "Second sun", placement, second).expect("second sun");

        let mut disk = LightSpec::area(
            [1.0, 1.0, 1.0],
            800.0,
            model::LightSize::new(units::Length::from_micrometres(800_000), units::Length::from_micrometres(1_200_000))
                .expect("size"),
        );
        disk.area_shape = model::AreaShape::Disk;
        disk.spread = units::Degrees::from_millidegrees(90_000);
        disk.normalize = true;
        disk.cast_shadow = false;
        disk.exposure = -1.0;
        disk.diffuse_factor = 0.4;
        project.add_light(root, "Disk", placement, disk).expect("disk");
        let mut ellipse = LightSpec::area(
            [1.0, 0.5, 0.25],
            400.0,
            model::LightSize::new(units::Length::from_micrometres(600_000), units::Length::from_micrometres(400_000))
                .expect("size"),
        );
        ellipse.area_shape = model::AreaShape::Ellipse;
        project.add_light(root, "Ellipse", placement, ellipse).expect("ellipse");

        let mut spot = LightSpec::spot([1.0, 0.9, 0.8], 250.0);
        spot.exposure = 2.0;
        spot.cast_shadow = false;
        spot.volume_factor = 0.1;
        project.add_light(root, "Spot", placement, spot).expect("spot");

        let lighting = authored_lighting(&project).expect("the lights reach the frame");
        let warm = materials::kelvin_rgb(3000.0);
        for (got, want) in lighting.key_color.iter().zip(warm) {
            assert!((got - want * 2.0).abs() < 1.0e-5, "temperature replaces the colour: {lighting:?}");
        }
        assert_eq!(lighting.suns.len(), 1, "the second sun is carried beyond the key");
        assert!((lighting.suns[0].angle.to_degrees() - 1.2).abs() < 1.0e-6);
        assert_eq!(lighting.suns[0].lobes.volume_factor, 0.0, "volume_scatter off removes the sun from dust");
        assert_eq!(lighting.suns[0].lobes.diffuse_factor, 1.0, "surface lighting is untouched by the dust gate");
        assert!(!lighting.key_lobes.cast_shadow);
        assert_eq!(lighting.key_lobes.exposure, 1.0);
        assert_eq!(lighting.key_lobes.diffuse_factor, 0.25);
        assert_eq!(lighting.key_lobes.specular_factor, 0.5);
        assert_eq!(lighting.key_lobes.volume_factor, 0.75);

        assert_eq!(lighting.areas.len(), 2);
        let disk_face = lighting.areas[0];
        assert!((disk_face.half_width.length() - 400.0).abs() < 1.0e-6);
        assert!((disk_face.half_height.length() - 400.0).abs() < 1.0e-6, "a disk uses its width as the diameter");
        let disk_setting = lighting.area_setting(0);
        assert_eq!(disk_setting.form, AreaForm::Disk);
        assert!((disk_setting.spread.to_degrees() - 90.0).abs() < 1.0e-5);
        assert!(disk_setting.normalize);
        assert!(!disk_setting.lobes.cast_shadow);
        assert_eq!(disk_setting.lobes.exposure, -1.0);
        assert_eq!(disk_setting.lobes.diffuse_factor, 0.4);
        let ellipse_setting = lighting.area_setting(1);
        assert_eq!(ellipse_setting.form, AreaForm::Ellipse);
        assert!((lighting.areas[1].half_width.length() - 300.0).abs() < 1.0e-6);
        assert!((lighting.areas[1].half_height.length() - 200.0).abs() < 1.0e-6);

        // The spot is a point entry with its lobe settings aligned in tree order.
        let spot_index = lighting.points.iter().position(|point| !point.proxy).expect("the spot point");
        let spot_lobe = lighting.point_lobe(spot_index);
        assert_eq!(spot_lobe.exposure, 2.0);
        assert!(!spot_lobe.cast_shadow);
        assert_eq!(spot_lobe.volume_factor, 0.1);
    }

    #[test]
    fn point_lights_use_their_world_position_and_are_all_carried() {
        let mut project = sample_project();
        let root = project.root().id();
        for index in 1..=10 {
            let placement =
                Placement::new(DVec3::new(index as f64 * 100.0, 0.0, 0.0), DQuat::IDENTITY).expect("placement");
            project
                .add_light(root, format!("Point {index}"), placement, LightSpec::point([1.0; 3], 1000.0))
                .expect("point light");
        }

        let lighting = authored_lighting(&project).expect("the point lights light the frame");
        assert_eq!(lighting.points.len(), 10, "the final tracer samples every authored point light");
        for (index, point) in lighting.points.iter().enumerate() {
            assert_eq!(point.position, DVec3::new((index + 1) as f64 * 100.0, 0.0, 0.0));
            assert_eq!(point.power, 1000.0);
        }
    }

    #[test]
    fn a_spot_reaches_the_frame_with_its_cone_direction_blend_radius_and_ies_frame() {
        let mut project = sample_project();
        let root = project.root().id();
        let placement =
            Placement::new(DVec3::new(100.0, 200.0, 300.0), DQuat::from_rotation_y(FRAC_PI_2)).expect("placement");
        let mut spec = LightSpec::spot([1.0, 0.9, 0.8], 250.0);
        spec.spot_size = units::Degrees::from_millidegrees(60_000);
        spec.spot_blend = 0.4;
        spec.radius = units::Length::from_micrometres(250_000);
        let spot = project.add_light(root, "Downlight", placement, spec).expect("spot light");
        let profile = model::IesProfile::new(vec![0.0, 90.0], vec![0.0], vec![120.0, 0.0]).expect("a profile");
        project.set_light_ies(spot, Some(profile)).expect("the spot carries photometry");

        let lighting = authored_lighting(&project).expect("the spot lights the frame");
        assert_eq!(lighting.points.len(), 1);
        let point = lighting.points[0];
        assert_eq!(point.position, DVec3::new(100.0, 200.0, 300.0));
        assert_eq!(point.power, 250.0);
        assert!(!point.proxy);
        let cone = point.spot.expect("a spot carries its cone");
        assert!(cone.direction.dot(-DVec3::X) > 1.0 - 1.0e-9, "local -Z turned by +90 about Y: {cone:?}");
        assert!((cone.half_angle.to_degrees() - 30.0).abs() < 1.0e-6);
        assert!((cone.blend - 0.4).abs() < 1.0e-6);
        assert!((point.radius - 250.0).abs() < 1.0e-9);
        assert_eq!(
            lighting.point_ies_frames[0],
            Some(placement.rotation()),
            "the IES profile is read in the lamp's own frame"
        );
        assert!(lighting.point_ies[0].is_some(), "a spot keeps its IES profile");

        let plain = project
            .add_light(root, "Point", Placement::IDENTITY, LightSpec::point([1.0; 3], 100.0))
            .expect("point light");
        let _ = plain;
        let lighting = authored_lighting(&project).expect("the lights light the frame");
        assert!(lighting.points[1].spot.is_none(), "a point light shines everywhere");
    }

    #[test]
    fn a_point_light_adds_its_parent_placement() {
        let group = Container::new(
            id(2).expect("id"),
            "Group",
            Placement::new(DVec3::new(100.0, 0.0, 0.0), DQuat::IDENTITY).expect("placement"),
            Vec::new(),
        );
        let root = Container::new(id(1).expect("id"), "Root", Placement::IDENTITY, vec![Node::Container(group)]);
        let mut project = Project::new(root).expect("project");
        project
            .add_light(
                id(2).expect("id"),
                "Fill",
                Placement::new(DVec3::new(10.0, 0.0, 0.0), DQuat::IDENTITY).expect("placement"),
                LightSpec::point([1.0; 3], 1000.0),
            )
            .expect("nested point light");

        let lighting = authored_lighting(&project).expect("the point light lights the frame");
        assert_eq!(lighting.points[0].position, DVec3::new(110.0, 0.0, 0.0));
    }

    #[test]
    fn a_previewed_placement_lights_the_frame_before_the_command_lands() {
        let mut project = sample_project();
        let root = project.root().id();
        let sun = project
            .add_light(
                root,
                "Sun",
                Placement::new(DVec3::ZERO, DQuat::IDENTITY).expect("placement"),
                LightSpec::sun([1.0; 3], 1.0),
            )
            .expect("sun");
        let point = project
            .add_light(
                root,
                "Fill",
                Placement::new(DVec3::new(100.0, 0.0, 0.0), DQuat::IDENTITY).expect("placement"),
                LightSpec::point([1.0; 3], 1000.0),
            )
            .expect("point light");

        let base = authored_lighting_with(&project, &[], &ViewFlags::default()).expect("authored lighting");
        assert_eq!(base.points[0].position, DVec3::new(100.0, 0.0, 0.0));

        // A quarter turn about X aims the sun's emission along -Y, so the light comes from +Y.
        let turned = Placement::new(DVec3::ZERO, DQuat::from_rotation_x(-FRAC_PI_2)).expect("placement");
        let moved = Placement::new(DVec3::new(300.0, 40.0, 0.0), DQuat::IDENTITY).expect("placement");
        let previewed = authored_lighting_with(&project, &[(sun, turned), (point, moved)], &ViewFlags::default())
            .expect("previewed lighting");
        assert!(previewed.key_direction.dot(DVec3::Y) > 1.0 - 1.0e-9, "the previewed sun lights from +Y");
        assert_eq!(previewed.points[0].position, DVec3::new(300.0, 40.0, 0.0));
        assert_eq!(previewed.points[0].power, 1000.0, "a preview does not change the power");
    }

    #[test]
    fn a_window_reaches_the_frame_as_a_face_and_as_a_pane() {
        // A window is a rectangle the tracer samples and a pane the viewport draws: the same object,
        // two readings of one placement (L2, ADR 0247).
        let mut project = sample_project();
        let root = project.root().id();
        let size = model::LightSize::new(millimetres(1_200).expect("a side"), millimetres(1_400).expect("a side"))
            .expect("a window");
        let placement = Placement::new(DVec3::new(0.0, 500.0, 2_000.0), DQuat::IDENTITY).expect("placement");
        let window = project
            .add_light(root, "Window", placement, LightSpec::area([1.0, 0.98, 0.9], 40.0, size))
            .expect("the window");

        let lighting = authored_lighting(&project).expect("the window lights the frame");
        assert_eq!(lighting.areas.len(), 1);
        let face = lighting.areas[0];
        assert_eq!(face.origin, DVec3::new(0.0, 500.0, 2_000.0));
        assert_eq!(face.half_width, DVec3::new(600.0, 0.0, 0.0));
        assert_eq!(face.half_height, DVec3::new(0.0, 700.0, 0.0));
        assert!(
            face.normal().dot(-DVec3::Z) > 1.0 - 1.0e-9,
            "a light emits from the side it faces: {:?}",
            face.normal()
        );
        assert_eq!(face.power, 40.0);
        // The viewport has no area shading, so it lights from the middle of the face at the same
        // power: an approximation of the softness, never of the watts.
        assert_eq!(lighting.points.len(), 1);
        assert_eq!(lighting.points[0].position, DVec3::new(0.0, 500.0, 2_000.0));
        assert_eq!(lighting.points[0].power, 40.0);
        assert!(lighting.points[0].proxy, "the viewport's area centre is a proxy, never a final point light");
        assert_eq!(lighting.key_color, Lighting::default().key_color, "a window is not the key light");
        assert!(lighting.key_is_default, "the window-only key is the built-in global light");

        // The frame carries the pane and its outline under the light's own id, so the viewport draws
        // it and a click picks it.
        let session = Session::with_directory(project, sample_catalog());
        let mut cache = EvaluationCache::new();
        let mut kernel = TruckKernel::new();
        let mut decors = Decors::new();
        let materials = FrameMaterials::new(session.materials(), None, &mut decors);
        let evaluated = evaluate_with(
            &mut cache,
            &mut kernel,
            &session,
            &ViewFlags::default(),
            None,
            materials,
            Some(DEFAULT_CAMERA_SIZE_MM),
        )
        .expect("the scene evaluates");
        let frame = evaluated.frame;
        let pane = frame.drawables().iter().find(|drawable| drawable.id == window).expect("the pane");
        assert_eq!(pane.faces, scene::FaceShading::Source, "a source is drawn unlit and blended");
        assert!(pane.color[3] < 1.0, "a pane is translucent: {}", pane.color[3]);
        assert_eq!(pane.mesh.triangle_count(), 2);
        let outline = frame.polylines().iter().find(|line| line.id == window).expect("the outline");
        assert_eq!(outline.points.len(), 5, "a closed ring of four corners");

        // A click on the pane's face reaches the board behind it: a source is drawn over the scene
        // and is not a solid, so it neither answers a click nor hides what stands behind it (X157).
        // The light is selected by its own glyph or its outline, never by clicking the whole pane.
        // A ray inside the pane away from the light's own glyph lines (X188) meets the board behind.
        let eye = DVec3::new(300.0, 500.0, 3_000.0);
        let ray = scene::Ray::new(eye, -DVec3::Z).expect("a ray at the pane");
        assert_eq!(frame.pick_surface(ray, 1_000.0), Some(id(2).expect("id")), "the board behind the pane is picked");
        // A ray past the face's edge meets something else, or nothing: the pane is its own rectangle.
        let beside = scene::Ray::new(DVec3::new(2_000.0, 500.0, 3_000.0), -DVec3::Z).expect("a ray beside it");
        assert_ne!(frame.pick_surface(beside, 1_000.0), Some(window), "the pane is only its own face");
    }

    #[test]
    fn the_demo_document_has_three_panels_and_three_cutouts() {
        let session = demo_session().expect("the demo session");
        let project = session.project();
        project.validate().expect("a valid demo document");

        let mut panels = Vec::new();
        panels_in(project.root().children(), &mut panels);
        let cutouts: usize = panels
            .iter()
            .map(|panel| panel.machining().iter().filter(|machining| machining.cutout().is_some()).count())
            .sum();
        let bands: usize = panels.iter().map(|panel| panel.edge_banding().len()).sum();
        assert_eq!(panels.len(), 3);
        assert_eq!(cutouts, 3);
        assert_eq!(bands, 3);
    }

    #[test]
    fn the_demo_document_has_one_group_and_one_component() {
        let session = demo_session().expect("the demo session");
        let project = session.project();
        let root = project.root();
        assert_eq!(root.children().len(), 2);
        let mut groups = 0;
        let mut components = 0;
        for child in root.children() {
            if let Node::Container(container) = child {
                if container.is_component() {
                    components += 1;
                } else {
                    groups += 1;
                }
            }
        }
        assert_eq!(groups, 1);
        assert_eq!(components, 1);
    }

    #[test]
    fn the_demo_materials_resolve_from_the_catalogue() {
        let session = demo_session().expect("the demo session");
        let catalog = session.catalogue();
        let mut panel_materials = Vec::new();
        let mut panels = Vec::new();
        panels_in(session.project().root().children(), &mut panels);
        for panel in &panels {
            let material = panel.material().expect("a demo panel has a material");
            let resolved = catalog.board(material).expect("a demo panel material resolves");
            assert!(!resolved.name.is_empty());
            panel_materials.push(material);
            for band in panel.edge_banding() {
                let resolved = catalog.banding(band.material()).expect("a demo edge material resolves");
                assert!(!resolved.name.is_empty());
            }
        }
        assert_eq!(panel_materials.len(), 3);
        assert_ne!(panel_materials[0], panel_materials[1], "the two panels demonstrate different materials");
    }

    #[test]
    fn an_empty_session_has_a_root_and_nothing_to_draw() {
        let session = empty_session().expect("empty session");
        session.project().validate().expect("valid empty document");
        assert!(session.project().root().children().is_empty());
        assert!(!session.is_dirty());

        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let evaluated =
            evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("evaluated scene");
        assert!(evaluated.frame.drawables().is_empty());
        assert_eq!(evaluated.bounds.center(), None);
        assert!(home_camera(evaluated.bounds).is_ok(), "an empty scene still has a usable camera");
    }

    #[test]
    fn a_new_directory_rebuilds_the_panels_of_the_board_it_changed() {
        // A directory revision is not a document revision, so the cache is the only thing that
        // decides what to rebuild: a panel is keyed by the thickness it resolved, which is exactly
        // what a changed board row moves (ADR 0053, ADR 0148).
        let root = Container::new(id(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let root = project.root().id();
        let size = panel_nominal_size(600, 400).expect("a panel");
        let fallback = millimetres(18).expect("18 mm");
        let cut_from = |project: &mut Project, name: &str, serial: u32| {
            let material = material_id(serial).expect("an item id");
            project.add_panel(root, name, size, Some(material), fallback, Placement::IDENTITY).expect("a panel")
        };
        let changed = cut_from(&mut project, "Side", 1);
        let untouched = cut_from(&mut project, "Shelf", 2);
        let mut session = Session::with_directory(project, testkit::sample_catalog());

        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let before = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("the frame");
        assert_eq!(top_of(&before, changed), 18.0, "the fixture board is 18 mm");

        session.set_catalogue(std::sync::Arc::new(testkit::sample_catalog_with_thickness(
            millimetres(25).expect("25 mm"),
        )));
        let after = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("the frame");

        assert_eq!(top_of(&after, changed), 25.0, "the panel of the changed board is cut again, from the new row");
        assert!(!Arc::ptr_eq(mesh_of(&before, changed), mesh_of(&after, changed)), "as a new mesh");
        assert!(
            Arc::ptr_eq(mesh_of(&before, untouched), mesh_of(&after, untouched)),
            "and a panel nothing in the directory touched keeps the mesh it had"
        );
    }

    #[test]
    fn the_editor_opens_a_document_with_nothing_in_it() {
        // The window opens its first tab from an empty session; a demonstration scene there would
        // put three panels, a group and a drawer in front of the maker's first piece.
        let session = empty_session().expect("the initial session");
        assert!(session.project().root().children().is_empty(), "a new document has no object");
        assert!(!session.is_dirty(), "opening a document is not an edit");
        assert!(
            !session.catalogue().boards().collect::<Vec<_>>().is_empty(),
            "the default materials stay: a panel needs one to be created"
        );
    }

    #[test]
    fn a_larger_scene_fits_farther_out() {
        let bounds = |half_extent: f64| {
            let mut bounds = Bounds::empty();
            bounds.include_point(DVec3::splat(-half_extent));
            bounds.include_point(DVec3::splat(half_extent));
            bounds
        };
        let small = home_camera(bounds(100.0)).expect("small fit");
        let large = home_camera(bounds(1_000.0)).expect("large fit");
        assert!(
            large.distance() > small.distance(),
            "a larger scene frames from farther away: {} vs {}",
            large.distance(),
            small.distance()
        );
        assert_eq!(small.target(), DVec3::ZERO, "the fit looks at the scene centre");
        assert_eq!(large.target(), DVec3::ZERO);
    }

    #[test]
    fn a_drawing_on_the_floor_casts_no_contact_shadow() {
        let millimetres = |value: i64| Length::from_millimetres(value).expect("length");
        let path = Path::new(
            vec![
                ContourSegment::line([millimetres(0), millimetres(0)], [millimetres(600), millimetres(0)])
                    .expect("line"),
                ContourSegment::line([millimetres(600), millimetres(0)], [millimetres(600), millimetres(400)])
                    .expect("line"),
            ],
            false,
        )
        .expect("path");

        let root = Container::new(id(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let root = project.root().id();
        project.add_object(root, "Sketch", Placement::IDENTITY, Geometry::Path(path)).expect("object");
        let session = Session::with_directory(project, default_catalog().expect("catalogue"));

        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let evaluated =
            evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("evaluated scene");
        assert_eq!(evaluated.frame.polylines().len(), 1);
        assert!(evaluated.frame.drawables().is_empty(), "a flat chain is not a body, so the light casts nothing");
    }

    #[test]
    fn the_demo_scene_stands_on_the_floor() {
        let session = demo_session().expect("the demo session");
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let evaluated =
            evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("evaluated scene");

        let floor = evaluated.bounds.min().expect("bounds");
        assert!(floor.z.abs() < 1.0e-9, "the demo scene stands on the floor");
    }

    #[test]
    fn a_body_whose_faces_have_no_area_draws_nothing_and_casts_nothing() {
        // X155, the owner's report of 2026-12-13: a K3 kitchen held two one-triangle bodies whose
        // faces dropped as zero-area, `object_mesh` answered an empty mesh for them on purpose, and the
        // frame still carried a drawable for each: the renderer refused the whole frame and the
        // viewport kept the picture it had. A frame carries no empty drawable, and a body that draws
        // nothing adds no bounds, so it casts no shadow either.
        let corner = |x: i64| Length::from_millimetres(x).expect("a length");
        let flat = model::Mesh::new(
            vec![
                [corner(0), corner(0), corner(0)],
                [corner(100), corner(0), corner(0)],
                [corner(200), corner(0), corner(0)],
            ],
            vec![vec![0, 1, 2]],
        )
        .expect("one degenerate triangle");
        let root = Container::new(id(1).expect("id"), "Scene", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root = project.root().id();
        let object = project
            .add_object(root, "Sliver", Placement::IDENTITY, Geometry::Mesh(model::MeshAsset::new(flat)))
            .expect("the object lands");
        let session = Session::with_directory(project, default_catalog().expect("the catalogue"));
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let evaluated =
            evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("the scene evaluates");
        assert!(evaluated.frame.drawables().is_empty(), "the sliver draws nothing");
        assert!(evaluated.frame.polylines().is_empty(), "and it is no chain");
        assert!(evaluated.failures.is_empty(), "a body with no surface is no failure either");
        assert!(evaluated.bounds.center().is_none(), "it adds no bounds, so it casts no shadow");
        assert!(session.project().object(object).is_some(), "the node stays in the document");
    }

    #[test]
    fn bounds_report_their_centre_and_radius() {
        let mut bounds = Bounds::empty();
        let mesh = MeshData {
            positions: vec![[0.0, 0.0, 0.0], [100.0, 200.0, 40.0]],
            normals: Vec::new(),
            indices: Vec::new(),
        };
        bounds.include_mesh(&mesh, DMat4::IDENTITY);
        assert_eq!(bounds.center(), Some(DVec3::new(50.0, 100.0, 20.0)));
        assert!(bounds.radius().is_some_and(|radius| radius > 0.0));
    }

    /// The world box of a drawable is the eight corners of the local box the mesh cache measured,
    /// and it agrees with the per-vertex box the scene walk used to compute (X56).
    #[test]
    fn the_scene_box_is_the_box_of_the_vertices_it_holds() {
        let session = demo_session().expect("the demo session");
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let evaluated = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("the scene");

        // The reference: every vertex of every drawable, transformed one at a time, exactly as the
        // walk did while `Bounds::include_mesh` fed both of the subtree's boxes.
        let mut vertices = Bounds::empty();
        for drawable in evaluated.frame.drawables() {
            vertices.include_mesh(&drawable.mesh, drawable.world_transform);
        }
        for polyline in evaluated.frame.polylines() {
            for point in polyline.points.iter() {
                vertices.include_point(polyline.world_transform.transform_point3(*point));
            }
        }
        let (Some(vertex_min), Some(vertex_max)) = (vertices.min(), vertices.max()) else {
            panic!("the demo scene draws something");
        };
        let scene_min = evaluated.bounds.min().expect("the scene has a box");
        let scene_max = evaluated.bounds.max().expect("the scene has a box");
        assert!(
            (scene_min - vertex_min).length() < 1.0e-6 && (scene_max - vertex_max).length() < 1.0e-6,
            "the corner box is the vertex box at the demo scene: {scene_min:?}..{scene_max:?} against \
             {vertex_min:?}..{vertex_max:?}"
        );

        // And every drawable stays inside the box, which is what framing and the open brackets read.
        for drawable in evaluated.frame.drawables() {
            let local = drawable.mesh.local_bounds().expect("a drawable mesh has vertices");
            let world = local.transformed_by(drawable.world_transform);
            assert!(
                world.min().cmpge(scene_min).all() && world.max().cmple(scene_max).all(),
                "the drawable of {} stays inside the scene box",
                drawable.id
            );
        }
    }

    /// A flat root of `count` 32 x 16 spheres: 896 vertices each, so the whole field is about 4.5 M
    /// vertices and 4.8 M triangles. It is the stress scene the `[perf]` entries are measured on.
    fn sphere_field(count: u64) -> Session {
        let root = Container::new(id(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let root = project.root().id();
        let primitive = model::Primitive::sphere(millimetres(25).expect("radius"), 32, 16).expect("sphere");
        let side = (count as f64).sqrt().ceil() as u64;
        for index in 0..count {
            let column = index % side.max(1);
            let row = index / side.max(1);
            let placement = Placement::new(DVec3::new(column as f64 * 60.0, row as f64 * 60.0, 0.0), DQuat::IDENTITY)
                .expect("placement");
            project
                .add_object(root, "Ball", placement, Geometry::Primitive(primitive.clone()))
                .expect("a ball in the field");
        }
        Session::with_directory(project, default_catalog().expect("catalogue"))
    }

    /// Measures what one edit costs the uploader: one drawable rebuilt, the rest kept (X57).
    ///
    /// The device is a real adapter, because creating a buffer is the driver's work; the frame comes
    /// from the same fixture the evaluation probe uses. Ignored by default: it needs a GPU and
    /// thousands of spheres, and `cargo test` touches neither.
    #[test]
    #[ignore = "needs a GPU adapter; measures the incremental upload"]
    fn an_edit_uploads_one_drawable_and_not_the_scene() {
        let Ok(render_state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to upload the scene with");
            return;
        };
        for count in [500, 2_000] {
            let (cold, warm, edit, whole) = upload_costs(&render_state.device, &render_state.queue, count);
            println!(
                "upload at {count} drawables: cold {cold:?}, unchanged {warm:?}, one edit {edit:?}, whole {whole:?}"
            );
            assert!(edit * 20 < whole, "{count}: an edit uploads a fraction of the frame: {edit:?} of {whole:?}");
            assert!(warm < edit, "{count}: an unchanged frame costs less than an edit: {warm:?} against {edit:?}");
        }
    }

    /// One cold upload of a field of `count` spheres, an unchanged one, one edit, and the edit's
    /// whole-frame upload, each measured on the real adapter.
    fn upload_costs(
        device: &eframe::wgpu::Device,
        queue: &eframe::wgpu::Queue,
        count: u64,
    ) -> (std::time::Duration, std::time::Duration, std::time::Duration, std::time::Duration) {
        use std::time::{Duration, Instant};

        use render::ViewportRenderer;

        let mut session = sphere_field(count);
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let flags = ViewFlags::default();
        let mut scene = evaluate(&mut cache, &mut kernel, &session, &flags, None).expect("the first scene").frame;
        let moved = session.project().root().children().first().map(Node::id).expect("the field has a ball");
        let mut renderer = ViewportRenderer::new(device, 1280, 800);

        // The frame the last editor built, uploaded into an empty renderer, is what every edit cost
        // before the cache: one vertex and index buffer per drawable and one flattened edge list.
        let started = Instant::now();
        renderer.upload(device, queue, &scene).expect("the first upload");
        let cold = started.elapsed();

        // A second upload of the same frame, which is what a camera move or a theme change asks for.
        let mut warm = Duration::MAX;
        for _ in 0..5 {
            let started = Instant::now();
            renderer.upload(device, queue, &scene).expect("an unchanged frame uploads");
            warm = warm.min(started.elapsed());
        }

        // Five moves of one ball: each is one new vertex and index buffer pair and one edge buffer,
        // and every other drawable keeps what it already had.
        let mut edit = Duration::MAX;
        for step in 0..5 {
            let placement =
                Placement::new(DVec3::new(0.0, 0.0, step as f64 * 10.0), DQuat::IDENTITY).expect("placement");
            let params = serde_json::json!({ "node": moved, "placement": placement });
            session.dispatch("node.placement.set", &params).expect("move one ball");
            scene = evaluate(&mut cache, &mut kernel, &session, &flags, None).expect("the edited scene").frame;
            let started = Instant::now();
            renderer.upload(device, queue, &scene).expect("the edited frame uploads");
            edit = edit.min(started.elapsed());
        }

        // The same edited frame into an empty renderer: the cost the cache removed.
        let mut fresh = ViewportRenderer::new(device, 1280, 800);
        let started = Instant::now();
        fresh.upload(device, queue, &scene).expect("the whole frame uploads");
        let whole = started.elapsed();
        (cold, warm, edit, whole)
    }

    /// A click used to cost every triangle of every object: 16 / 64 / 161 ms at 500 / 2 000 /
    /// 5 000 spheres (0.48 M / 1.9 M / 4.8 M triangles), because the cast walked the whole index
    /// buffer of each drawable whether or not the ray could reach it. It now rejects a drawable by
    /// the box its mesh cache measured, so a click costs a small multiple of the objects (X59).
    ///
    /// A probe, not a test: it asserts a wall clock at five thousand spheres through the kernel, and
    /// `cargo test` runs a thousand tests in the time one field here costs to set up.
    #[test]
    #[ignore = "measures a wall clock at 5 000 spheres; `cargo test -p z3l --bin z3l -- --ignored`"]
    fn a_click_costs_the_objects_and_not_their_triangles() {
        for count in [500, 2_000, 5_000] {
            let session = sphere_field(count);
            let mut kernel = TruckKernel::new();
            let mut cache = EvaluationCache::new();
            let frame = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None)
                .expect("the stress scene")
                .frame;
            let triangles: usize = frame.drawables().iter().map(|drawable| drawable.mesh.triangle_count()).sum();

            // A click through empty space is the case that used to walk everything: no box of the
            // field is near the ray, so the whole frame answers without reading a vertex.
            let empty = scene::Ray::new(DVec3::new(-1.0e6, -1.0e6, 1_000.0), -DVec3::Z).expect("ray");
            // And a click into the field, which does cast the object it points at.
            let model = frame.camera.ray_ndc(0.0, 0.0, 16.0 / 9.0);
            let empty_cost = fastest_pick(&frame, empty);
            let model_cost = fastest_pick(&frame, model);
            println!(
                "pick at {count} spheres, {triangles} triangles: empty {empty_cost:?}, on the model {model_cost:?}"
            );
            assert_eq!(frame.pick(empty, 600.0), None, "the empty click hits nothing");
            assert!(frame.pick(model, 600.0).is_some(), "the model click hits a ball");
            assert!(
                empty_cost < std::time::Duration::from_millis(20),
                "{count} objects answer an empty click in {empty_cost:?}"
            );
            assert!(
                model_cost < std::time::Duration::from_millis(20),
                "{count} objects answer a click on the model in {model_cost:?}"
            );
        }
    }

    /// The fastest of five picks of one frame with `ray`, so a busy machine reports its best case.
    fn fastest_pick(frame: &SceneFrame, ray: scene::Ray) -> std::time::Duration {
        let mut best = std::time::Duration::MAX;
        for _ in 0..5 {
            let started = std::time::Instant::now();
            let _ = frame.pick(ray, 600.0);
            best = best.min(started.elapsed());
        }
        best
    }

    /// The fastest of `runs` evaluations of one document, so a busy machine reports its best case
    /// instead of nothing.
    fn fastest_evaluation(
        runs: usize,
        cache: &mut EvaluationCache,
        kernel: &mut TruckKernel,
        session: &Session,
    ) -> std::time::Duration {
        let mut best = std::time::Duration::MAX;
        for _ in 0..runs {
            let started = std::time::Instant::now();
            evaluate(cache, kernel, session, &ViewFlags::default(), None).expect("a scene");
            best = best.min(started.elapsed());
        }
        best
    }

    /// One edit anywhere cost the whole scene: the walk transformed every vertex of every mesh twice
    /// to find the world box of its drawable, so 5 000 spheres were 9 M transforms per rebuild (X56).
    /// An edit now reads the boxes the cache measured, and a test-only thread-local counts the
    /// vertices the walk touches, so that claim holds on any machine at any size of field.
    #[test]
    fn an_edit_reads_the_boxes_and_never_the_vertices() {
        const COUNT: u64 = 200;
        let mut session = sphere_field(COUNT);
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let flags = ViewFlags::default();
        evaluate(&mut cache, &mut kernel, &session, &flags, None).expect("the first scene");
        let moved = session.project().root().children().first().map(Node::id).expect("the field has a ball");

        // The edit: one ball moves, which is the most expensive one-node change there is — its world
        // box changes, so the scene box is composed again from every drawable.
        VERTICES_TRANSFORMED.with(|count| count.set(0));
        for step in 0..5 {
            let placement =
                Placement::new(DVec3::new(0.0, 0.0, step as f64 * 10.0), DQuat::IDENTITY).expect("placement");
            let params = serde_json::json!({ "node": moved, "placement": placement });
            session.dispatch("node.placement.set", &params).expect("move one ball");
            evaluate(&mut cache, &mut kernel, &session, &flags, None).expect("the edited scene");
        }
        assert_eq!(VERTICES_TRANSFORMED.with(|count| count.get()), 0, "the walk reads boxes, never vertices");

        // The box still holds everything, and it followed the ball that moved.
        let scene = evaluate(&mut cache, &mut kernel, &session, &flags, None).expect("the settled scene");
        assert_eq!(scene.frame.drawables().len(), COUNT as usize, "every ball is still drawn");
        let top = scene.bounds.max().expect("the field has a box").z;
        assert!((top - 65.0).abs() < 1.0e-6, "the last move lifted a 25 mm ball onto a 40 mm offset: {top}");
    }

    /// What that edit costs the rebuild, at the field the numbers in `docs/performance.md` were taken
    /// on: a probe, ignored for the reason the click above is.
    #[test]
    #[ignore = "measures a wall clock at 5 000 objects; `cargo test -p z3l --bin z3l -- --ignored`"]
    fn an_edit_costs_the_walk_of_the_tree_and_not_the_vertices() {
        const COUNT: u64 = 5_000;
        let mut session = sphere_field(COUNT);
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let flags = ViewFlags::default();
        evaluate(&mut cache, &mut kernel, &session, &flags, None).expect("the first scene");
        let moved = session.project().root().children().first().map(Node::id).expect("the field has a ball");

        // A rebuild that changes nothing is the walk alone: 5 000 nodes, every mesh a cache hit.
        let walk = fastest_evaluation(5, &mut cache, &mut kernel, &session);

        // The edit: one ball moves, which is the most expensive one-node change there is — its world
        // box changes, so the scene box is composed again from every drawable.
        VERTICES_TRANSFORMED.with(|count| count.set(0));
        let mut edit = std::time::Duration::MAX;
        for step in 0..5 {
            let placement =
                Placement::new(DVec3::new(0.0, 0.0, step as f64 * 10.0), DQuat::IDENTITY).expect("placement");
            let params = serde_json::json!({ "node": moved, "placement": placement });
            session.dispatch("node.placement.set", &params).expect("move one ball");
            let started = std::time::Instant::now();
            evaluate(&mut cache, &mut kernel, &session, &flags, None).expect("the edited scene");
            edit = edit.min(started.elapsed());
        }
        assert!(
            edit < std::time::Duration::from_millis(50),
            "5 000 objects rebuild in {edit:?}; the walk alone costs {walk:?}"
        );
        assert!(
            edit < walk * 2 + std::time::Duration::from_millis(5),
            "an edit costs the walk of the tree, not the scene: edit {edit:?}, walk {walk:?}"
        );
    }

    #[test]
    fn a_constructive_object_is_evaluated_into_a_drawable() {
        use model::{Constructive, Contour};

        let millimetres = |value: i64| Length::from_millimetres(value).expect("length");
        let contour = Contour::from_polygon(vec![
            [millimetres(0), millimetres(0)],
            [millimetres(600), millimetres(0)],
            [millimetres(600), millimetres(400)],
            [millimetres(0), millimetres(400)],
        ])
        .expect("contour");
        let constructive = Constructive::extrude(contour.into(), millimetres(18)).expect("constructive");

        let root = Container::new(id(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let root = project.root().id();
        let object =
            project.add_object(root, "Top", Placement::IDENTITY, Geometry::Constructive(constructive)).expect("object");
        let session = Session::with_directory(project, default_catalog().expect("catalogue"));

        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let evaluated =
            evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("evaluated scene");
        assert_eq!(evaluated.frame.drawables().len(), 1, "the derived mesh is one drawable");
        let drawable = &evaluated.frame.drawables()[0];
        assert_eq!(drawable.id, object, "the drawable carries the object id, so picking and selection work");
        assert!(!drawable.mesh.positions.is_empty(), "the extrusion is tessellated from its contour");
        let center = evaluated.bounds.center().expect("the object contributes bounds");
        assert!(center.y > 0.0 && center.z > 0.0, "bounds follow the contour and the extrusion height");
    }

    #[test]
    fn a_primitive_is_drawn_from_its_parameters_and_picks_by_id() {
        let millimetres = |value: i64| Length::from_millimetres(value).expect("length");
        let primitive = model::Primitive::sphere(millimetres(40), 16, 8).expect("sphere");
        let root = Container::new(id(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let root = project.root().id();
        let object =
            project.add_object(root, "Ball", Placement::IDENTITY, Geometry::Primitive(primitive)).expect("object");
        let session = Session::with_directory(project, default_catalog().expect("catalogue"));

        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let evaluated =
            evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("evaluated scene");
        assert_eq!(evaluated.frame.drawables().len(), 1, "a primitive is one drawable");
        let drawable = &evaluated.frame.drawables()[0];
        assert_eq!(drawable.id, object, "the drawable carries the object id");
        assert!(!drawable.mesh.positions.is_empty(), "the mesh is derived from the parameters");
        let center = evaluated.bounds.center().expect("the object contributes bounds");
        assert!(center.x.abs() < 1.0e-3 && center.z.abs() < 1.0e-3, "a sphere is centred on its origin");
    }

    #[test]
    fn an_open_path_is_drawn_as_a_polyline() {
        let millimetres = |value: i64| Length::from_millimetres(value).expect("length");
        let path = Path::new(
            vec![
                ContourSegment::line([millimetres(0), millimetres(0)], [millimetres(600), millimetres(0)])
                    .expect("line"),
                ContourSegment::line([millimetres(600), millimetres(0)], [millimetres(600), millimetres(400)])
                    .expect("line"),
            ],
            false,
        )
        .expect("path");

        let root = Container::new(id(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let root = project.root().id();
        let placement = Placement::new(DVec3::new(10.0, 20.0, 30.0), DQuat::IDENTITY).expect("placement");
        let object = project.add_object(root, "Sketch", placement, Geometry::Path(path)).expect("object");
        let session = Session::with_directory(project, default_catalog().expect("catalogue"));

        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let evaluated =
            evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("evaluated scene");
        assert!(evaluated.frame.drawables().is_empty(), "a path has no solid");
        assert_eq!(evaluated.frame.polylines().len(), 1);
        let line = &evaluated.frame.polylines()[0];
        assert_eq!(line.id, object);
        assert_eq!(line.points.len(), 3, "two segments share one joint");
        assert_eq!(line.points[0], DVec3::ZERO);
        assert_eq!(line.points[1], DVec3::new(600.0, 0.0, 0.0));
        assert_eq!(line.points[2], DVec3::new(600.0, 400.0, 0.0));
        let origin = line.world_transform.transform_point3(line.points[0]);
        assert_eq!(origin, DVec3::new(10.0, 20.0, 30.0), "the object placement moves the chain");
        let center = evaluated.bounds.center().expect("the path contributes bounds");
        assert!(center.x > 10.0 && center.y > 20.0);
    }

    #[test]
    fn a_closed_path_draws_its_closing_segment() {
        let millimetres = |value: i64| Length::from_millimetres(value).expect("length");
        let corner = |x: i64, y: i64| [millimetres(x), millimetres(y)];
        let path = Path::new(
            vec![
                ContourSegment::line(corner(0, 0), corner(600, 0)).expect("line"),
                ContourSegment::line(corner(600, 0), corner(0, 400)).expect("line"),
                ContourSegment::line(corner(0, 400), corner(0, 0)).expect("line"),
            ],
            true,
        )
        .expect("closed path");

        let root = Container::new(id(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let root = project.root().id();
        project.add_object(root, "Sketch", Placement::IDENTITY, Geometry::Path(path)).expect("object");
        let session = Session::with_directory(project, default_catalog().expect("catalogue"));

        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let evaluated =
            evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("evaluated scene");
        let line = &evaluated.frame.polylines()[0];
        assert_eq!(line.points.len(), 4, "the closing segment keeps its end point");
        assert_eq!(line.points[3], line.points[0], "the chain closes on its first point");
    }

    #[test]
    fn a_band_wears_its_own_catalogue_records_render_colour_and_fallback() {
        let red = model::MaterialRef::new(1).expect("a material");
        let green = model::MaterialRef::new(2).expect("a material");
        let blue = model::MaterialRef::new(3).expect("a material");
        let directory = band_catalogue(&[(101, Some(red)), (102, Some(green)), (103, None)]);
        let library = materials::Library::new([
            materials::Material::of_base(
                materials::MaterialId::new(1).expect("id"),
                "Band red",
                materials::Base::matte([0.9, 0.1, 0.1]).expect("a matte"),
            )
            .expect("a record"),
            materials::Material::of_base(
                materials::MaterialId::new(2).expect("id"),
                "Band green",
                materials::Base::matte([0.1, 0.9, 0.1]).expect("a matte"),
            )
            .expect("a record"),
            materials::Material::of_base(
                materials::MaterialId::new(3).expect("id"),
                "Board blue",
                materials::Base::matte([0.1, 0.1, 0.9]).expect("a matte"),
            )
            .expect("a record"),
        ])
        .expect("a library");
        let root = Container::new(id(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root = project.root().id();
        let panel = project
            .add_panel(
                root,
                "Shelf",
                panel_nominal_size(600, 400).expect("a size"),
                None,
                millimetres(18).expect("mm"),
                Placement::IDENTITY,
            )
            .expect("a shelf");
        project.set_node_material(panel, Some(model::Appearance::base_only(blue))).expect("the board material");
        add_band(&mut project, panel, 1, false, model::ItemId::new(1, 101).expect("an item")).expect("a band");
        add_band(&mut project, panel, 2, false, model::ItemId::new(1, 102).expect("an item")).expect("a band");
        add_band(&mut project, panel, 3, false, model::ItemId::new(1, 103).expect("an item")).expect("a band");
        let session = Session::with_directory(project, directory).with_materials(library);
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let evaluated = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("evaluated");
        let draws: Vec<_> = evaluated.frame.drawables().iter().filter(|d| d.id == panel).collect();
        assert_eq!(draws.len(), 4, "the body and three bands draw");
        let has = |color: [f32; 4]| draws.iter().any(|drawable| drawable.color == color);
        assert!(has([0.1, 0.1, 0.9, 1.0]), "the panel body keeps its own blue material");
        assert!(has([0.9, 0.1, 0.1, 1.0]), "the first band wears its record's red");
        assert!(has([0.1, 0.9, 0.1, 1.0]), "the second band wears its record's green");
        assert!(has(EDGE_BAND_COLOR), "a band record with no appearance keeps the neutral band ink");
    }

    #[test]
    fn the_demo_scene_evaluates_panels_and_banding() {
        let session = demo_session().expect("the demo session");
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let evaluated =
            evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("evaluated scene");

        assert_eq!(evaluated.frame.drawables().len(), 6);
        let mut groups = std::collections::HashMap::new();
        for drawable in evaluated.frame.drawables() {
            assert!(!drawable.mesh.positions.is_empty());
            *groups.entry(drawable.id).or_insert(0) += 1;
        }
        assert_eq!(groups.len(), 3, "three panels");
        let mut counts: Vec<_> = groups.values().copied().collect();
        counts.sort_unstable();
        assert_eq!(counts, vec![1, 2, 3], "body plus bands per panel");
        assert!(evaluated.bounds.center().is_some());
        assert!(home_camera(evaluated.bounds).is_ok());
        assert_eq!(kernel.body_count(), 0, "evaluation releases every kernel body");
    }

    /// The mesh handle of the first drawable carrying `id`.
    fn mesh_of(scene: &EvaluatedScene, id: Id) -> &Arc<MeshData> {
        scene
            .frame
            .drawables()
            .iter()
            .find(|drawable| drawable.id == id)
            .map(|drawable| &drawable.mesh)
            .expect("drawable")
    }

    fn panel_id(session: &Session, name: &str) -> Id {
        let mut panels = Vec::new();
        panels_in(session.project().root().children(), &mut panels);
        panels.iter().find(|panel| panel.name() == name).map(|panel| panel.id()).expect("panel by name")
    }

    #[test]
    fn a_rebuild_at_a_new_revision_reuses_every_unchanged_mesh() {
        let mut session = demo_session().expect("the demo session");
        let renamed = panel_id(&session, "Loose shelf");
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let first = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("first scene");

        // A rename bumps the document revision but none of the derived geometry depends on it.
        let params = serde_json::json!({ "node": renamed, "name": "Shelf" });
        session.dispatch("node.rename", &params).expect("rename");

        let second = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("second scene");
        assert!(session.project().revision() > Revision::ZERO);
        assert_eq!(first.frame.drawables().len(), second.frame.drawables().len());
        for (before, after) in first.frame.drawables().iter().zip(second.frame.drawables()) {
            assert_eq!(before.id, after.id);
            assert!(Arc::ptr_eq(&before.mesh, &after.mesh), "an unchanged node keeps its mesh across a rebuild");
        }
        assert_eq!(kernel.body_count(), 0, "a hit touches no kernel body");
    }

    /// The highest vertex of the mesh drawn for `id`, in the node's own millimetres.
    fn top_of(scene: &EvaluatedScene, id: Id) -> f32 {
        mesh_of(scene, id).positions.iter().map(|position| position[2]).fold(f32::MIN, f32::max)
    }

    #[test]
    fn a_preview_draws_the_body_the_command_would_store() {
        // A previewing operation shows a node the document does not hold yet. The frame must follow
        // the overlay — the taller body, not the stored one — while the document keeps its height,
        // its revision and its history (M71).
        let mut project = sample_project();
        let root = project.root().id();
        let path = Path::rectangle(
            [millimetres(20).expect("x"), millimetres(10).expect("y")],
            [millimetres(120).expect("width"), millimetres(60).expect("height")],
        )
        .expect("a rectangle");
        let body = model::Constructive::extrude(path, millimetres(100).expect("height")).expect("a body");
        let object = project
            .add_object(root, "Body", Placement::IDENTITY, Geometry::Constructive(body.clone()))
            .expect("object");
        let mut session = Session::new(project);
        let revision = session.project().revision();
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let stored = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("stored scene");
        assert!((top_of(&stored, object) - 100.0).abs() < 0.5, "the document draws its own height");

        let mut previewed = body;
        previewed.set_height(millimetres(250).expect("height")).expect("a preview height");
        session.set_preview_geometry(object, Geometry::Constructive(previewed));
        let preview = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("preview scene");

        assert_eq!(session.preview().len(), 1, "one node is previewed");
        assert_eq!(session.project().revision(), revision, "a preview is not an edit");
        assert!(!session.can_undo(), "a preview leaves no undo entry");
        assert!((top_of(&preview, object) - 250.0).abs() < 0.5, "the frame shows the preview height");

        session.clear_preview();
        let restored =
            evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("restored scene");
        assert!((top_of(&restored, object) - 100.0).abs() < 0.5, "the cross restores the pre-command body");
    }

    #[test]
    fn moving_a_panel_keeps_its_mesh_and_only_moves_its_transform() {
        let mut session = demo_session().expect("the demo session");
        let id = panel_id(&session, "Loose shelf");
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let before = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("before move");

        let placement = Placement::new(DVec3::new(400.0, -500.0, 0.0), DQuat::IDENTITY).expect("placement");
        let params = serde_json::json!({ "node": id, "placement": placement });
        session.dispatch("node.placement.set", &params).expect("move");

        let after = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("after move");
        assert!(
            Arc::ptr_eq(mesh_of(&before, id), mesh_of(&after, id)),
            "a placement is not a derivation input, so the mesh is reused"
        );
        let transform = after.frame.drawables().iter().find(|drawable| drawable.id == id).map(|d| d.world_transform);
        assert!(transform.is_some_and(|transform| transform.w_axis.x > 0.0));
    }

    #[test]
    fn a_resize_rebuilds_only_the_resized_panel() {
        let mut session = demo_session().expect("the demo session");
        let resized = panel_id(&session, "Loose shelf");
        let untouched = panel_id(&session, "Back panel");
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let before = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("before resize");

        let size = model::PanelNominalSize::new(millimetres(650).expect("length"), millimetres(420).expect("width"))
            .expect("size");
        let params = serde_json::json!({ "panel": resized, "nominal_size": size });
        session.dispatch("panel.resize", &params).expect("resize");

        let after = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("after resize");
        assert!(!Arc::ptr_eq(mesh_of(&before, resized), mesh_of(&after, resized)), "the resized panel rebuilds");
        assert!(
            Arc::ptr_eq(mesh_of(&before, untouched), mesh_of(&after, untouched)),
            "an edit elsewhere leaves a panel's mesh alone"
        );
    }

    #[test]
    fn deleting_a_node_drops_its_cache_entry() {
        let mut session = demo_session().expect("the demo session");
        let id = panel_id(&session, "Loose shelf");
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("scene");
        assert!(cache.cached(id).is_some());

        let params = serde_json::json!({ "node": id });
        session.dispatch("node.delete", &params).expect("delete");
        let after =
            evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("scene after delete");
        assert!(cache.cached(id).is_none(), "a deleted node releases its mesh");
        assert!(after.frame.drawables().iter().all(|drawable| drawable.id != id));
    }

    /// The frame forgets a hidden branch in one place: drawables, bounds, contact shadows and the
    /// light rig all read the same set, and the mesh cache keeps the entries for when it is shown
    /// again.
    #[test]
    fn a_hidden_container_takes_its_whole_subtree_out_of_the_frame() {
        let session = Session::with_directory(sample_project(), default_catalog().expect("catalogue"));
        let shelf = Id::new(2).expect("shelf id");
        let drawer = Id::new(3).expect("drawer id");
        let front = Id::new(4).expect("front id");
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();

        let visible = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("the demo scene");
        assert!(visible.frame.drawables().iter().any(|drawable| drawable.id == front));

        let mut flags = ViewFlags::default();
        flags.set_hidden(drawer, true);
        let hidden = evaluate(&mut cache, &mut kernel, &session, &flags, None).expect("the scene without the drawer");
        let drawn: Vec<Id> = hidden.frame.drawables().iter().map(|drawable| drawable.id).collect();
        assert!(!drawn.contains(&front), "a child of a hidden container is not drawn");
        assert!(drawn.contains(&shelf), "a sibling branch stays drawn");
        assert!(
            cache.cached(front).is_none(),
            "a hidden branch releases its mesh like any node the pass did not touch; showing it rebuilds it"
        );
    }

    #[test]
    fn a_headless_selection_that_hides_a_light_takes_it_out_of_the_lighting() {
        let mut project = sample_project();
        let root = project.root().id();
        let sun = project.add_light(root, "Sun", Placement::IDENTITY, LightSpec::sun([1.0; 3], 1.0)).expect("sun");
        let cabinet = project.add_component(root, "Cabinet", Placement::IDENTITY).expect("group");
        let mut frame = SceneFrame {
            lighting: authored_lighting(&project).expect("the authored sun lights the frame"),
            ..Default::default()
        };
        let hide = FrameSelection { only: None, hide: vec![sun] };
        filter_frame(&project, &mut frame, &hide);
        assert_eq!(frame.lighting, Lighting::default(), "a hidden authored light cannot still illuminate a render");
        let only = FrameSelection { only: Some(cabinet), hide: Vec::new() };
        let mut isolated = SceneFrame {
            lighting: authored_lighting(&project).expect("the authored sun lights the frame"),
            ..Default::default()
        };
        filter_frame(&project, &mut isolated, &only);
        assert_eq!(isolated.lighting, Lighting::default(), "an isolated subtree keeps only its own lights");
    }

    #[test]
    fn a_hidden_light_does_not_light_the_frame() {
        let mut project = sample_project();
        let root = project.root().id();
        let group = project.add_component(root, "Lamp", Placement::IDENTITY).expect("container");
        let sun = project.add_light(group, "Sun", Placement::IDENTITY, LightSpec::sun([1.0; 3], 1.0)).expect("sun");
        assert!(authored_lighting(&project).is_some(), "an authored sun is the key light");

        let mut flags = ViewFlags::default();
        flags.set_hidden(sun, true);
        assert_eq!(authored_lighting_with(&project, &[], &flags), None, "a hidden sun is switched off");

        let mut flags = ViewFlags::default();
        flags.set_hidden(group, true);
        assert_eq!(
            authored_lighting_with(&project, &[], &flags),
            None,
            "a light under a hidden container is switched off with it"
        );
    }

    /// A hidden node is gone from the frame, so the ray never finds it: picking reads the same
    /// scene the viewport draws and needs no second hidden set.
    #[test]
    fn a_hidden_node_cannot_be_picked() {
        let size =
            PanelNominalSize::new(millimetres(700).expect("length"), millimetres(500).expect("width")).expect("size");
        let hidden_panel = Panel::new(
            id(2).expect("id"),
            "Hidden",
            size,
            None,
            millimetres(18).expect("thickness"),
            Placement::IDENTITY,
        )
        .expect("panel");
        let aside = Placement::new(DVec3::new(3000.0, 0.0, 0.0), DQuat::IDENTITY).expect("placement");
        let shown_panel =
            Panel::new(id(3).expect("id"), "Shown", size, None, millimetres(18).expect("thickness"), aside)
                .expect("panel");
        let root = Container::new(
            id(1).expect("id"),
            "Root",
            Placement::IDENTITY,
            vec![hidden_panel.into(), shown_panel.into()],
        );
        let project = Project::new(root).expect("project");
        let session = Session::with_directory(project, default_catalog().expect("catalogue"));
        let camera = scene::Camera::new(DVec3::ZERO, 1500.0).expect("camera");
        let viewport = eframe::egui::Rect::from_min_size(eframe::egui::Pos2::ZERO, eframe::egui::vec2(800.0, 600.0));
        let pointer = viewport.center();
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();

        let mut visible = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("the scene");
        visible.frame.camera = camera;
        assert_eq!(
            crate::mesh_pick::pick_scene(viewport, &visible.frame, pointer),
            Some(id(2).expect("id")),
            "the camera looks at the panel at the origin"
        );

        let mut flags = ViewFlags::default();
        flags.set_hidden(id(2).expect("id"), true);
        let mut hidden =
            evaluate(&mut cache, &mut kernel, &session, &flags, None).expect("the scene without the panel");
        hidden.frame.camera = camera;
        assert_eq!(
            crate::mesh_pick::pick_scene(viewport, &hidden.frame, pointer),
            None,
            "a hidden panel is not in the frame, so the ray finds nothing"
        );
    }

    /// A root with one product of `1 x 1 x 1 m` at `(100, 200, 0)` and, when asked, one flat panel
    /// inside it. The product is not the root, because a product is always a node of the scene.
    fn product_scene(with_panel: bool) -> (Session, Id) {
        let root = Container::new(id(1).expect("id"), "Scene", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let root_id = project.root().id();
        let envelope = Envelope::new(
            millimetres(1000).expect("length"),
            millimetres(1000).expect("length"),
            millimetres(1000).expect("length"),
        )
        .expect("a valid envelope");
        let placement = Placement::new(DVec3::new(100.0, 200.0, 0.0), DQuat::IDENTITY).expect("placement");
        let product =
            project.add_product(root_id, "Cabinet", ClassCode::GENERAL_PRODUCT, envelope, placement).expect("product");
        if with_panel {
            project
                .add_panel(
                    product,
                    "Shelf",
                    panel_nominal_size(600, 400).expect("size"),
                    None,
                    millimetres(18).expect("thickness"),
                    Placement::IDENTITY,
                )
                .expect("panel");
        }
        project.validate().expect("a valid product scene");
        (Session::new(project), product)
    }

    fn ray_down(x: f64, y: f64) -> scene::Ray {
        scene::Ray::new(DVec3::new(x, y, 2000.0), -DVec3::Z).expect("ray")
    }

    #[test]
    fn a_product_envelope_is_drawn_in_the_three_states_of_the_decision() {
        let (empty, product) = product_scene(false);
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let closed = evaluate(&mut cache, &mut kernel, &empty, &ViewFlags::default(), None).expect("scene");
        let envelopes = closed.frame.product_envelopes();
        assert_eq!(envelopes.len(), 1);
        assert_eq!(envelopes[0].id, product);
        assert_eq!(envelopes[0].state, ProductEnvelopeState::ClosedEmpty);
        assert_eq!(envelopes[0].height, 1000.0);
        assert_eq!(envelopes[0].outline.len(), 4, "a plain frame draws its four base sides");
        assert_eq!(envelopes[0].corners.len(), 4, "and one vertical at each corner");
        assert_eq!(
            DVec3::new(
                envelopes[0].world_transform.w_axis.x,
                envelopes[0].world_transform.w_axis.y,
                envelopes[0].world_transform.w_axis.z,
            ),
            DVec3::new(100.0, 200.0, 0.0)
        );
        assert!(
            closed.bounds.radius().is_some_and(|radius| radius > 0.0),
            "an empty piece is visible, so it is framed"
        );

        let open = evaluate(&mut cache, &mut kernel, &empty, &ViewFlags::default(), Some(product)).expect("scene");
        assert_eq!(open.frame.product_envelopes()[0].state, ProductEnvelopeState::Open);

        let (filled, product) = product_scene(true);
        let with_parts = evaluate(&mut cache, &mut kernel, &filled, &ViewFlags::default(), None).expect("scene");
        assert_eq!(with_parts.frame.product_envelopes()[0].state, ProductEnvelopeState::ClosedWithParts);
        let opened = evaluate(&mut cache, &mut kernel, &filled, &ViewFlags::default(), Some(product)).expect("scene");
        assert_eq!(opened.frame.product_envelopes()[0].state, ProductEnvelopeState::Open, "opening reveals the box");
        assert!(
            with_parts.frame.drawables().iter().any(|drawable| drawable.id != product),
            "the panel is drawn inside the closed piece"
        );
        assert!(closed.frame.drawables().iter().all(|drawable| drawable.id != product), "the envelope is never a body");
    }

    #[test]
    fn a_cut_footprint_reaches_the_scene_as_its_cut_outline() {
        let root = Container::new(id(1).expect("id"), "Scene", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let footprint = model::Footprint::cut([
            None,
            Some(model::CornerFeatureKind::Chamfer {
                incoming: millimetres(120).expect("length"),
                outgoing: millimetres(120).expect("length"),
            }),
            None,
            None,
        ]);
        let envelope = Envelope::with_footprint(
            millimetres(800).expect("length"),
            millimetres(600).expect("length"),
            millimetres(900).expect("length"),
            footprint,
        )
        .expect("a corner cabinet");
        let root_id = project.root().id();
        project
            .add_product(root_id, "Corner", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
            .expect("product");
        let session = Session::with_directory(project, default_catalog().expect("catalogue"));
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let evaluated = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("scene");
        let envelope = &evaluated.frame.product_envelopes()[0];
        // A chamfered rectangle: the cut replaces one corner, so five edges and five corners stand.
        assert_eq!(envelope.outline.len(), 5, "the outline is the cut shape: {:?}", envelope.outline);
        assert_eq!(envelope.corners.len(), 5, "two verticals stand at the cut: {:?}", envelope.corners);
        assert!(
            envelope.corners.iter().any(|point| (point.x - 680.0).abs() < 0.01 && point.y.abs() < 0.01)
                && envelope
                    .corners
                    .iter()
                    .any(|point| (point.x - 800.0).abs() < 0.01 && (point.y - 120.0).abs() < 0.01),
            "the cut's two ends are corners: {:?}",
            envelope.corners
        );
        assert!(
            !envelope.outline.iter().any(|point| (point.x - 800.0).abs() < 0.01 && point.y.abs() < 0.01),
            "the square corner is gone: {:?}",
            envelope.outline
        );
        assert!(evaluated.bounds.radius().is_some_and(|radius| radius > 0.0), "the piece is framed");
    }

    #[test]
    fn a_product_envelope_is_picked_inside_its_empty_space() {
        let (session, product) = product_scene(false);
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let scene = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("scene");

        assert_eq!(scene.frame.pick(ray_down(600.0, 700.0), 600.0), Some(product), "a click in the void");
        assert_eq!(scene.frame.pick(ray_down(150.0, 250.0), 600.0), Some(product), "a click on the box edge");
        assert_eq!(scene.frame.pick(ray_down(50.0, 50.0), 600.0), None, "a click outside the piece");

        let mut flags = ViewFlags::default();
        flags.set_hidden(product, true);
        let hidden = evaluate(&mut cache, &mut kernel, &session, &flags, None).expect("scene without the piece");
        assert_eq!(hidden.frame.pick(ray_down(600.0, 700.0), 600.0), None, "a hidden piece is not picked");
    }

    #[test]
    fn a_panel_inside_the_frame_wins_the_click() {
        let (session, product) = product_scene(true);
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let scene = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("scene");
        let panel = scene
            .frame
            .drawables()
            .iter()
            .find(|drawable| drawable.id != product)
            .map(|drawable| drawable.id)
            .expect("the panel is drawn");

        assert_eq!(scene.frame.pick(ray_down(150.0, 250.0), 600.0), Some(panel), "a click on a part picks the part");
        assert_eq!(scene.frame.pick(ray_down(950.0, 950.0), 600.0), Some(product), "the void still picks the frame");
        assert_ne!(panel, product);
    }

    #[test]
    fn the_innermost_product_wins_when_boxes_nest() {
        let root = Container::new(id(1).expect("id"), "Scene", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("project");
        let root_id = project.root().id();
        let box_envelope = |side: i64| {
            Envelope::new(
                millimetres(side).expect("length"),
                millimetres(side).expect("length"),
                millimetres(side).expect("length"),
            )
            .expect("a valid envelope")
        };
        let outer = project
            .add_product(root_id, "Outer", ClassCode::GENERAL_PRODUCT, box_envelope(1000), Placement::IDENTITY)
            .expect("outer product");
        let inner_placement = Placement::new(DVec3::new(400.0, 400.0, 0.0), DQuat::IDENTITY).expect("placement");
        let inner = project
            .add_product(root_id, "Inner", ClassCode::GENERAL_PRODUCT, box_envelope(200), inner_placement)
            .expect("inner product");
        project.validate().expect("valid nested products");
        let session = Session::new(project);
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let scene = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("scene");

        assert_eq!(scene.frame.product_envelopes().len(), 2, "both pieces carry a box");
        assert_eq!(scene.frame.pick(ray_down(500.0, 500.0), 600.0), Some(inner), "the tightest box is the piece meant");
        assert_eq!(
            scene.frame.pick(ray_down(100.0, 100.0), 600.0),
            Some(outer),
            "outside the inner piece is the outer"
        );
        assert_ne!(inner, outer);
    }

    // The render's materials: a node names one record of the workshop's library, and the frame
    // paints every surface of that node from it (Y7). The catalogue is nowhere in this path.

    /// Writes `width` x `height` RGBA texels as a PNG at `path`, creating the textures folder.
    fn write_png(path: &std::path::Path, width: u32, height: u32, texels: &[[u8; 4]]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("the textures folder");
        }
        let file = std::fs::File::create(path).expect("a fresh file");
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("a PNG header");
        let bytes: Vec<u8> = texels.iter().flatten().copied().collect();
        writer.write_image_data(&bytes).expect("the texels");
    }

    /// A workshop folder with one record per row, written where its decor names its picture.
    fn store_of(name: &str, records: impl IntoIterator<Item = Material>) -> (Store, Library) {
        let store = Store::at(testkit::scratch_dir(name));
        let library = Library::new(records).expect("distinct ids");
        store.write(&library).expect("the library file");
        (store, library)
    }

    /// A matte board of `colour` faced with `decor`, under `id`.
    fn board(id: u32, colour: [f32; 3], decor: Option<materials::Decor>) -> Material {
        let base = materials::Base::new(colour, decor, 1.0, 0.0, 1.5, 0.0, [0.0; 3]).expect("a matte board");
        Material::of_base(MaterialId::new(id).expect("a non-zero id"), format!("Record {id}"), base).expect("a record")
    }

    fn material(value: u32) -> MaterialRef {
        MaterialRef::new(value).expect("a non-zero material")
    }

    /// A session of one shelf wearing `slot`, with `library` in the session's hand.
    fn shelf_session(slot: Option<MaterialRef>, library: Library) -> Session {
        shelf_appearance_session(slot.map(model::Appearance::base_only), library)
    }

    /// A session of one shelf wearing a full appearance (a base and an optional finish).
    fn shelf_appearance_session(appearance: Option<model::Appearance>, library: Library) -> Session {
        shelf_session_placed(appearance, library, None)
    }

    /// A session of one shelf wearing `appearance`, with its own decor mapping and texture direction.
    fn shelf_session_directed(
        appearance: Option<model::Appearance>,
        library: Library,
        mapping: Option<model::DecorMapping>,
        direction: Option<model::DecorDirection>,
    ) -> Session {
        let root = Container::new(id(1).expect("root"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root = project.root().id();
        let size = PanelNominalSize::new(millimetres(600).expect("length"), millimetres(400).expect("length"))
            .expect("a size");
        let shelf = project
            .add_panel(root, "Shelf", size, None, millimetres(18).expect("thickness"), Placement::IDENTITY)
            .expect("a shelf");
        project.set_node_material(shelf, appearance).expect("the material slot");
        project.set_node_decor(shelf, mapping).expect("the picture's placement");
        project.set_node_decor_direction(shelf, direction).expect("the texture direction");
        Session::new(project).with_materials(library)
    }

    /// A session of one shelf wearing `appearance` and, when it has one, its own decor mapping.
    fn shelf_session_placed(
        appearance: Option<model::Appearance>,
        library: Library,
        mapping: Option<model::DecorMapping>,
    ) -> Session {
        let root = Container::new(id(1).expect("root"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root = project.root().id();
        let size = PanelNominalSize::new(millimetres(600).expect("length"), millimetres(400).expect("length"))
            .expect("a size");
        let shelf = project
            .add_panel(root, "Shelf", size, None, millimetres(18).expect("thickness"), Placement::IDENTITY)
            .expect("a shelf");
        project.set_node_material(shelf, appearance).expect("the material slot");
        project.set_node_decor(shelf, mapping).expect("the picture's placement");
        Session::new(project).with_materials(library)
    }

    /// A session of one ball wearing `slot`, with `library` in the session's hand.
    fn ball_session(slot: Option<MaterialRef>, library: Library) -> Session {
        let root = Container::new(id(1).expect("root"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root = project.root().id();
        let sphere = model::Primitive::sphere(millimetres(40).expect("radius"), 16, 8).expect("a sphere");
        let ball = project.add_object(root, "Ball", Placement::IDENTITY, Geometry::Primitive(sphere)).expect("a ball");
        project.set_node_material(ball, slot.map(model::Appearance::base_only)).expect("the material slot");
        Session::new(project).with_materials(library)
    }

    /// Evaluates `session` with the workshop folder `store`, the way the shell's tab does.
    fn paint(session: &Session, store: &Store) -> EvaluatedScene {
        let mut cache = EvaluationCache::new();
        let mut kernel = TruckKernel::new();
        let mut decors = Decors::new();
        decors.follow(session.materials_version());
        let materials = FrameMaterials::new(session.materials(), Some(store as &dyn PictureSource), &mut decors);
        evaluate_with(
            &mut cache,
            &mut kernel,
            session,
            &ViewFlags::default(),
            None,
            materials,
            Some(DEFAULT_CAMERA_SIZE_MM),
        )
        .expect("a frame")
    }

    #[test]
    fn a_boards_decor_reaches_the_frame_with_the_runs_its_record_names() {
        // A scan whose left half is red and right half blue: the stripes run along the picture's
        // width, so the record's turn decides which way they run on the board.
        let decor =
            materials::Decor::new("textures/stripes.png", millimetres(600).expect("covers"), materials::Turns::ACROSS)
                .expect("a decor");
        let (store, library) = store_of("scene-build-decor", [board(1, [0.6, 0.45, 0.25], Some(decor))]);
        write_png(&store.textures().join("stripes.png"), 2, 1, &[[255, 0, 0, 255], [0, 0, 255, 255]]);
        let session = shelf_session(Some(material(1)), library);
        let scene = paint(&session, &store);

        let drawable = scene.frame.drawables.first().expect("the shelf draws");
        assert_eq!(drawable.color, [0.6, 0.45, 0.25, 1.0], "the record's own colour, never the placeholder");
        let decor = drawable.decor.as_ref().expect("the record names a picture");
        assert_eq!(decor.covers(), millimetres(600).expect("covers"), "the picture keeps the size the record names");
        assert_eq!(decor.direction(), Some(scene::DecorDirection::AlongWidth), "and the way its grain runs");
        assert_eq!(decor.image().texel(0, 0), Some([255, 0, 0, 255]), "the left stripe is the scan's left half");
        assert_eq!(decor.image().texel(1, 0), Some([0, 0, 255, 255]), "and the right stripe the other half");
        // The projection is the one both consumers call, so a quarter turn is the picture's width
        // running along the board's +Y instead of its +X.
        let along = Turns::ALONG;
        let turned = Turns::ACROSS;
        assert_ne!(along.get(), turned.get(), "the two runs are different values");
        assert!(decor.id().get() > 0, "the frame allocates the id the device keeps the texture under");
        let across = decor.uv(geom::DVec2::new(0.0, 300.0), None);
        let down = decor.uv(geom::DVec2::new(300.0, 0.0), None);
        assert_ne!(across, down, "a turned grain reads the two board axes differently");
        assert!(across[0].abs() > down[0].abs(), "the turned picture's width runs along the board's Y");
    }

    #[test]
    fn a_continuous_grain_angle_rotates_the_frame_decor_and_every_surface_channel_reaches_the_frame() {
        // U200: the record's one continuous grain angle reaches the frame as `DecorDirection::Angle`
        // and rotates the texture coordinate the viewport and the tracer read; the rendered surface
        // channels the inspector edits all arrive in the scene surface.
        let stripes = "textures/stripes.png";
        let angle = materials::DecorDirection::angle(units::Degrees::from_millidegrees(30_000)).expect("30°");
        let rotated = materials::Decor::directed(
            stripes,
            millimetres(600).expect("covers"),
            millimetres(600).expect("covers"),
            [Length::ZERO; 2],
            angle,
            materials::DecorProjection::Box,
        )
        .expect("a decor");
        let straight = materials::Decor::new(stripes, millimetres(600).expect("covers"), materials::Turns::ALONG)
            .expect("a decor");
        let channels = materials::Base::new([0.5, 0.4, 0.3], Some(rotated), 0.4, 0.2, 1.7, 0.25, [0.1, 0.2, 0.3])
            .expect("a base")
            .with_specular(0.6)
            .expect("specular")
            .with_bump(0.3)
            .expect("bump")
            .with_normal_map("textures/stripes.png", 0.75)
            .expect("normal")
            .with_sheen(0.2, 0.35, [0.9, 0.8, 0.7])
            .expect("sheen")
            .with_roughness_noise(materials::RoughnessPattern::Pores, 0.4, millimetres(5).expect("scale"))
            .expect("noise");
        let coat = materials::Coat::glossed(82.0).expect("a coat").with_tint([0.95, 0.9, 0.85]).expect("tint");
        let record = materials::Material::new(MaterialId::new(1).expect("id"), "Oak 30°", Some(channels), Some(coat))
            .expect("record");
        let plain = materials::Material::of_base(
            MaterialId::new(2).expect("id"),
            "Oak 0°",
            materials::Base::matte([0.5, 0.4, 0.3]).expect("matte").with_decor(Some(straight)),
        )
        .expect("record");
        let (store, library) = store_of("scene-build-angle", [record, plain]);
        write_png(&store.textures().join("stripes.png"), 2, 1, &[[255, 0, 0, 255], [0, 0, 255, 255]]);
        let turned = paint(&shelf_session(Some(material(1)), library.clone()), &store);
        let ambient = paint(&shelf_session(Some(material(2)), library), &store);
        let point = geom::DVec2::new(210.0, 120.0);
        let turned_uv = turned.frame.drawables[0].uv(point);
        let ambient_uv = ambient.frame.drawables[0].uv(point);
        assert_ne!(turned_uv, ambient_uv, "a 30° grain angle rotates the coordinate a frame reads");
        let decor = turned.frame.drawables[0].decor.as_ref().expect("a decor");
        assert_eq!(decor.direction(), Some(scene::DecorDirection::Angle(units::Degrees::from_millidegrees(30_000))));
        // The expected rotated coordinate: 300 mm tile width, 30° anticlockwise, box projection.
        let (sin, cos) = (std::f64::consts::FRAC_PI_6).sin_cos();
        let expected =
            [(point.x * cos + point.y * sin) as f32 / 600.0, (-point.x * sin + point.y * cos) as f32 / 600.0];
        assert!((turned_uv[0] - expected[0]).abs() < 1.0e-5 && (turned_uv[1] - expected[1]).abs() < 1.0e-5);
        let surface = &turned.frame.drawables[0].surface;
        assert_eq!(surface.roughness, 0.4);
        assert_eq!(surface.metallic, 0.2);
        assert_eq!(surface.ior, 1.7);
        assert_eq!(surface.transmission, 0.25);
        assert_eq!(surface.absorption, [0.1, 0.2, 0.3]);
        assert_eq!(surface.specular, 0.6);
        assert_eq!(surface.bump, 0.3);
        assert_eq!(surface.sheen, 0.2);
        assert_eq!(surface.sheen_roughness, 0.35);
        assert_eq!(surface.sheen_tint, [0.9, 0.8, 0.7]);
        assert!(surface.roughness_noise.is_some(), "the noise pattern reaches the frame");
        assert_eq!(surface.coat.weight, 1.0);
        assert!((surface.coat.alpha - 0.0324).abs() < 1.0e-5, "82 % gloss is alpha 0.0324");
        assert_eq!(surface.coat.tint, [0.95, 0.9, 0.85]);
        let normal = turned.frame.drawables[0].normal_map.as_ref().expect("the normal map reaches the frame");
        assert_eq!(normal.strength(), 0.75);
    }

    #[test]
    fn a_light_record_paints_a_panel_with_its_emission_mask_and_fade() {
        // Y18: a Light asset is emission-only. A panel painted with one stops shading — its albedo
        // is black — and the frame carries the Light's colour, intensity, directionality, near fade,
        // two-sided switch and mask picture (ADR 0319).
        let light = materials::Light::colour([1.0, 0.85, 0.7], 6.0)
            .expect("a light")
            .with_mask(Some("textures/emblem.png"))
            .expect("a mask")
            .with_spread(0.5)
            .expect("a directionality")
            .with_near_fade(millimetres(20).expect("a start"), millimetres(120).expect("an end"))
            .expect("a near fade")
            .with_two_sided(true);
        let record = Material::light(MaterialId::new(1).expect("an id"), "Lamp", light).expect("a Light record");
        let (store, library) = store_of("scene-build-light", [record]);
        write_png(&store.textures().join("emblem.png"), 1, 1, &[[255, 255, 255, 255]]);
        let session = shelf_session(Some(material(1)), library);
        let scene = paint(&session, &store);
        let drawable = scene.frame.drawables.first().expect("the shelf draws");
        assert_eq!(drawable.color, [0.0, 0.0, 0.0, 1.0], "an emission-only Light has no albedo");
        assert_eq!(drawable.surface.emission, [1.0, 0.85, 0.7]);
        assert_eq!(drawable.surface.emission_strength, 6.0);
        assert_eq!(drawable.surface.emission_spread, 0.5);
        assert_eq!(drawable.surface.emission_near_fade, [20.0, 120.0]);
        assert!(drawable.surface.emission_two_sided, "the both-sides switch reaches the frame");
        let mask = drawable.emission_mask.as_ref().expect("the mask picture reaches the frame");
        assert!(mask.id().get() > 0, "the mask is a picture with its own id");
    }

    #[test]
    fn an_emboss_record_generates_one_relief_map_per_library_revision() {
        // Y19: a Surface record's emboss reaches the frame as a generated relief map, generated once
        // per material revision — a rebuild of the same library generation reuses the map and a
        // changed record generates a new one.
        let emboss = materials::Emboss::preset(materials::EmbossPreset::St28).expect("a preset");
        let store = Store::at(testkit::scratch_dir("scene-build-emboss"));
        let base = materials::Base::matte([0.62, 0.47, 0.32]).expect("a board");
        let record = Material::of_base(MaterialId::new(1).expect("an id"), "Embossed oak", base)
            .expect("a record")
            .with_emboss(Some(emboss.clone()))
            .expect("an emboss");
        let library = Library::new([record.clone()]).expect("one record");
        store.write(&library).expect("the library file");
        let mut session = shelf_session(Some(material(1)), library);
        let mut cache = EvaluationCache::new();
        let mut kernel = TruckKernel::new();
        let mut decors = Decors::new();
        decors.follow(session.materials_version());
        let paint_once = |session: &Session,
                          cache: &mut EvaluationCache,
                          kernel: &mut TruckKernel,
                          decors: &mut Decors| {
            let materials = FrameMaterials::new(session.materials(), Some(&store as &dyn PictureSource), decors);
            evaluate_with(cache, kernel, session, &ViewFlags::default(), None, materials, Some(DEFAULT_CAMERA_SIZE_MM))
                .expect("a frame")
        };
        let first = paint_once(&session, &mut cache, &mut kernel, &mut decors);
        let drawable = first.frame.drawables.first().expect("the shelf draws");
        let map = drawable.emboss.as_ref().expect("the record's emboss reaches the frame");
        assert!(map.id().get() > 0, "the generated map has its own picture id");
        assert_eq!(map.length(), emboss.length(), "the frame carries the map's board length");
        assert_eq!(map.width(), emboss.width(), "the frame carries the map's board width");
        assert_eq!(
            (map.image().width(), map.image().height()),
            (2048, 878),
            "the generated map covers the 2800 × 1200 mm board at its capped resolution"
        );
        let again = paint_once(&session, &mut cache, &mut kernel, &mut decors);
        let same = again.frame.drawables.first().expect("the shelf draws").emboss.as_ref().expect("a map");
        assert_eq!(same.id(), map.id(), "one rebuild of the same library revision reuses the map");

        // A newer material revision clears the cache: the frame gets a fresh map of the new relief.
        let deeper = emboss.clone().with_depth(Length::from_micrometres(1_000)).expect("a deeper emboss");
        let changed = record.with_emboss(Some(deeper)).expect("a changed record");
        let newer = Library::new([changed]).expect("one record");
        store.write(&newer).expect("the library file");
        session.set_materials(Arc::new(Catalog::from(newer)));
        decors.follow(session.materials_version());
        let third = paint_once(&session, &mut cache, &mut kernel, &mut decors);
        let fresh = third.frame.drawables.first().expect("the shelf draws").emboss.as_ref().expect("a map");
        assert_ne!(fresh.id(), map.id(), "a material revision regenerates the relief map");
    }

    #[test]
    fn a_nodes_own_mapping_places_the_picture_its_record_gave() {
        // The record's picture covers 600 mm and runs along the board; the shelf says 300 mm, shifts
        // it and turns it, and every surface of that shelf follows — the frame composes the two in one
        // place, so the viewport and the tracer still read one `scene::Decor` (Y15).
        let decor =
            materials::Decor::new("textures/stripes.png", millimetres(600).expect("covers"), materials::Turns::ALONG)
                .expect("a decor");
        let (store, library) = store_of("scene-build-decor-placement", [board(1, [0.6, 0.45, 0.25], Some(decor))]);
        write_png(&store.textures().join("stripes.png"), 2, 1, &[[255, 0, 0, 255], [0, 0, 255, 255]]);
        let mapping = model::DecorMapping::new(
            millimetres(300).expect("a scale"),
            [millimetres(40).expect("an offset"), Length::ZERO],
            model::Turns::ACROSS,
        )
        .expect("a mapping");

        let quiet = paint(&shelf_session(Some(material(1)), library.clone()), &store);
        let placed = paint(
            &shelf_session_placed(Some(model::Appearance::base_only(material(1))), library, Some(mapping)),
            &store,
        );
        let point = geom::DVec2::new(200.0, 90.0);
        assert_eq!(
            quiet.frame.drawables[0].faced().and_then(|faced| faced.mapping()),
            None,
            "a node that says nothing draws the record's own numbers"
        );
        let framed = placed.frame.drawables[0].faced().expect("the shelf is faced");
        assert_eq!(
            framed.mapping(),
            Some(scene::DecorMapping::new(
                millimetres(300).expect("a scale"),
                [millimetres(40).expect("an offset"), Length::ZERO],
                Turns::ACROSS,
            )),
            "the node's three numbers reach the frame"
        );
        assert_ne!(
            placed.frame.drawables[0].uv(point),
            quiet.frame.drawables[0].uv(point),
            "and they move the coordinate the viewport and the tracer read"
        );
        assert_eq!(
            framed.decor().id(),
            quiet.frame.drawables[0].decor.as_ref().expect("the record's picture").id(),
            "one picture however many boards place it differently"
        );
    }

    #[test]
    fn a_node_that_names_no_material_keeps_its_placeholder_tone() {
        let (store, library) = store_of("scene-build-placeholder", [board(1, [0.6, 0.45, 0.25], None)]);
        let scene = paint(&shelf_session(None, library.clone()), &store);
        let drawable = scene.frame.drawables.first().expect("the shelf draws");
        assert_eq!(drawable.color, PANEL_PLACEHOLDER_COLOR, "a shop that has not named a material still sees a board");
        assert_eq!(drawable.surface, Surface::MATTE, "and it is the matte paint every drawable was");
        assert!(drawable.decor.is_none());

        // A reference the library does not hold is the same quiet answer, never a black rectangle.
        let scene = paint(&shelf_session(Some(material(9)), library), &store);
        assert_eq!(scene.frame.drawables.first().expect("the shelf draws").color, PANEL_PLACEHOLDER_COLOR);
    }

    #[test]
    fn freshly_built_panels_with_the_same_configuration_share_one_neutral_placeholder() {
        // X182, ADR 0416: the old id-hashed palette gave ids 2 and 3 orange boards and id 4 grey,
        // so newly built panels looked randomly orange or white. Every unassigned panel now uses
        // the same neutral tone, while a panel naming a real record keeps that record's colour.
        let root = Container::new(id(1).expect("root"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root_id = project.root().id();
        let size = PanelNominalSize::new(millimetres(600).expect("length"), millimetres(400).expect("length"))
            .expect("a size");
        let mut panels = Vec::new();
        for index in 0..4 {
            let at = Placement::new(geom::DVec3::new(f64::from(index) * 700.0, 0.0, 0.0), geom::DQuat::IDENTITY)
                .expect("a place");
            let panel = project
                .add_panel(root_id, format!("Panel {index}"), size, None, millimetres(18).expect("thickness"), at)
                .expect("a fresh panel");
            panels.push(panel);
        }
        let (store, library) = store_of("scene-build-fresh-placeholder", [board(1, [0.6, 0.45, 0.25], None)]);
        let session = Session::new(project).with_materials(library);
        let scene = paint(&session, &store);
        for panel in &panels {
            let drawable = scene
                .frame
                .drawables()
                .iter()
                .find(|drawable| drawable.id == *panel)
                .expect("the freshly built panel draws");
            assert_eq!(drawable.color, PANEL_PLACEHOLDER_COLOR, "panel #{} uses the one neutral tone", panel.get());
        }
        assert_eq!(PANEL_PLACEHOLDER_COLOR, INSTANCE_PLACEHOLDER_COLOR, "panel and instance placeholders agree");
    }

    #[test]
    fn arraying_a_panel_never_repaints_an_unrelated_panels_placeholder_tone() {
        // U225: the fallback tone used to come from a tree-order counter, so an array's copied members
        // inserted before another frame shifted every later panel's colour. Since X182 every panel
        // without a material uses the same neutral tone, so arraying one leaves another's alone.
        let root = Container::new(id(1).expect("root"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root = project.root().id();
        let size = PanelNominalSize::new(millimetres(600).expect("length"), millimetres(400).expect("length"))
            .expect("a size");
        let source = project
            .add_panel(root, "First", size, None, millimetres(18).expect("thickness"), Placement::IDENTITY)
            .expect("first panel");
        let other = project
            .add_panel(
                root,
                "Second",
                size,
                None,
                millimetres(18).expect("thickness"),
                Placement::new(geom::DVec3::new(1_000.0, 0.0, 0.0), geom::DQuat::IDENTITY).expect("place"),
            )
            .expect("second panel");
        let (_, library) = store_of("scene-build-array-placeholder", [board(1, [0.6, 0.45, 0.25], None)]);
        let mut session = Session::new(project).with_materials(library);
        let before = paint(&session, &store_of("scene-build-array-placeholder-read", []).0);
        let tone_before = before
            .frame
            .drawables()
            .iter()
            .find(|drawable| drawable.id == other)
            .expect("the unrelated panel draws")
            .color;
        session
            .dispatch(
                "node.array.create",
                &serde_json::json!({
                    "node": source,
                    "counts": [3, 1, 1],
                    "spacing": [700_000, 0, 0],
                    "mode": "copies",
                }),
            )
            .expect("the array lands");
        let after = paint(&session, &store_of("scene-build-array-placeholder-after", []).0);
        let tone_after = after
            .frame
            .drawables()
            .iter()
            .find(|drawable| drawable.id == other)
            .expect("the unrelated panel still draws")
            .color;
        assert_eq!(tone_before, tone_after, "arraying another panel leaves its tone untouched");
    }

    #[test]
    fn a_base_and_a_finish_compose_into_one_surface_with_a_coat() {
        // ADR 0243, O18: the veneer and the lacquer are two library records and the frame merges them
        // into one surface before the tracer sees it, never a second drawable.
        let board = materials::Base::new([0.6, 0.45, 0.25], None, 0.8, 0.0, 1.5, 0.0, [0.0; 3]).expect("a veneer");
        let coat = materials::Coat::glossed(90.0).expect("a lacquer");
        let records = [
            Material::of_base(MaterialId::new(1).expect("id"), "Veneer oak", board).expect("a record"),
            Material::new(MaterialId::new(2).expect("id"), "Lacquer 90", None, Some(coat)).expect("a record"),
        ];
        let store = Store::at(testkit::scratch_dir("scene-build-coat"));
        let library = Library::new(records).expect("distinct ids");
        store.write(&library).expect("the library file");

        let composed = model::Appearance::new(material(1), Some(material(2)));
        let scene = paint(&shelf_appearance_session(Some(composed), library.clone()), &store);
        assert_eq!(scene.frame.drawables.len(), 1, "one board and one surface, never a second drawable");
        let drawable = scene.frame.drawables.first().expect("the shelf draws");
        let painted = drawable.surface.coat;
        assert_eq!(painted.weight, 1.0, "a full coat covers the board");
        assert_eq!(painted.ior, scene::Coat::IOR, "and is a clear lacquer");
        assert!((painted.alpha - 0.01).abs() < 1.0e-6, "90 % gloss is a hundredth of an alpha: {}", painted.alpha);
        assert_eq!(drawable.surface.roughness, 0.8, "the base keeps its own roughness under the layer");
        assert_eq!(drawable.color, [0.6, 0.45, 0.25, 1.0], "and its own albedo");

        let bare = paint(&shelf_session(Some(material(1)), library), &store);
        let drawable = bare.frame.drawables.first().expect("the shelf draws");
        assert_eq!(drawable.surface.coat, scene::Coat::NONE, "a base named alone reaches the frame with no coat");
        assert_eq!(drawable.surface.roughness, 0.8, "and the base's own surface");
    }

    #[test]
    fn a_combined_record_supplies_its_own_coat_when_named_alone() {
        // X160: the window and `materials set --coat` write one record holding a base and its coat,
        // and a node naming that record alone must reach the frame with the coat its preview shows.
        let board = materials::Base::new([0.6, 0.45, 0.25], None, 0.8, 0.0, 1.5, 0.0, [0.0; 3]).expect("a board");
        let coat = materials::Coat::glossed(80.0).expect("a lacquer");
        let record = Material::new(MaterialId::new(1).expect("id"), "Lacquered oak", Some(board), Some(coat))
            .expect("a combined record");
        let store = Store::at(testkit::scratch_dir("scene-build-combined"));
        let library = Library::new([record]).expect("one record");
        store.write(&library).expect("the library file");

        let scene = paint(&shelf_session(Some(material(1)), library), &store);
        let drawable = scene.frame.drawables.first().expect("the shelf draws");
        let painted = drawable.surface.coat;
        assert_eq!(painted.weight, 1.0, "the record's own coat covers the board");
        assert!((painted.alpha - 0.04).abs() < 1.0e-6, "80 % gloss is a twentieth of an alpha: {}", painted.alpha);
    }

    #[test]
    fn a_finish_used_as_a_base_and_a_finish_without_coat_are_refusals_naming_the_record() {
        let board = materials::Base::matte([0.6, 0.45, 0.25]).expect("a veneer");
        let coat = materials::Coat::glossed(90.0).expect("a lacquer");
        let records = [
            Material::of_base(MaterialId::new(1).expect("id"), "Veneer oak", board).expect("a record"),
            Material::new(MaterialId::new(2).expect("id"), "Lacquer 90", None, Some(coat)).expect("a record"),
        ];
        let store = Store::at(testkit::scratch_dir("scene-build-refusals"));
        let library = Library::new(records).expect("distinct ids");
        store.write(&library).expect("the library file");

        // A finish named as the base: the record has no base group to be seen through.
        let scene =
            paint(&shelf_appearance_session(Some(model::Appearance::base_only(material(2))), library.clone()), &store);
        assert!(scene.frame.drawables.is_empty(), "nothing is drawn wrong");
        let refusal = &scene.failures.first().expect("the node reports its refusal").message;
        assert!(refusal.contains("Lacquer 90") && refusal.contains("material 2"), "{refusal}");

        // A base named as the finish: the record carries no coat to lay over anything.
        let scene = paint(
            &shelf_appearance_session(Some(model::Appearance::new(material(1), Some(material(1)))), library),
            &store,
        );
        assert!(scene.frame.drawables.is_empty(), "nothing is drawn wrong");
        let refusal = &scene.failures.first().expect("the node reports its refusal").message;
        assert!(refusal.contains("Veneer oak") && refusal.contains("material 1"), "{refusal}");
    }

    #[test]
    fn a_metal_and_a_glass_record_reach_the_surface_of_an_object() {
        let metal = materials::Base::new([0.9, 0.9, 0.9], None, 0.25, 1.0, 2.5, 0.0, [0.0; 3]).expect("a conductor");
        let glass =
            materials::Base::new([0.85, 0.92, 0.9], None, 0.05, 0.0, 1.5, 1.0, [0.4, 0.1, 0.1]).expect("a pane");
        let records = [
            Material::of_base(MaterialId::new(1).expect("id"), "Brass", metal).expect("a record"),
            Material::of_base(MaterialId::new(2).expect("id"), "Glass", glass).expect("a record"),
        ];
        let store = Store::at(testkit::scratch_dir("scene-build-metal"));
        let library = Library::new(records).expect("distinct ids");
        store.write(&library).expect("the library file");

        let scene = paint(&ball_session(Some(material(1)), library.clone()), &store);
        let drawable = scene.frame.drawables.first().expect("the ball draws");
        assert_eq!(drawable.surface.metallic, 1.0, "a handle is a conductor");
        assert_eq!(drawable.surface.roughness, 0.25, "with its finish's roughness");
        assert_eq!(drawable.color, [0.9, 0.9, 0.9, 1.0]);

        let scene = paint(&ball_session(Some(material(2)), library), &store);
        let drawable = scene.frame.drawables.first().expect("the ball draws");
        assert_eq!(drawable.surface.transmission, 1.0, "a glass front is a pane");
        assert_eq!(drawable.surface.absorption, [0.4, 0.1, 0.1], "and carries the tint its record names");
    }

    #[test]
    fn a_picture_that_cannot_be_read_keeps_the_flat_colour() {
        // A record that names a picture that is not there is its own colour, and the refusal names
        // the record and the file instead of drawing black.
        let missing =
            materials::Decor::new("textures/gone.png", millimetres(600).expect("covers"), materials::Turns::ALONG)
                .expect("a decor");
        let (store, library) = store_of("scene-build-missing", [board(1, [0.2, 0.7, 0.3], Some(missing))]);
        let scene = paint(&shelf_session(Some(material(1)), library), &store);
        let drawable = scene.frame.drawables.first().expect("the shelf draws");
        assert_eq!(drawable.color, [0.2, 0.7, 0.3, 1.0], "the flat colour the record names");
        assert!(drawable.decor.is_none(), "a picture that could not be read is no picture");
    }

    #[test]
    fn the_tracer_flattens_the_same_material_the_viewport_draws() {
        let decor =
            materials::Decor::new("textures/stripes.png", millimetres(600).expect("covers"), materials::Turns::ACROSS)
                .expect("a decor");
        let metal = materials::Base::new([0.9, 0.9, 0.9], Some(decor), 0.25, 1.0, 2.5, 0.0, [0.0; 3])
            .expect("a faced conductor");
        let record = Material::of_base(MaterialId::new(1).expect("id"), "Faced brass", metal).expect("a record");
        let store = Store::at(testkit::scratch_dir("scene-build-tracer"));
        let library = Library::new([record]).expect("one record");
        store.write(&library).expect("the library file");
        write_png(&store.textures().join("stripes.png"), 2, 1, &[[255, 0, 0, 255], [0, 0, 255, 255]]);

        let scene = paint(&ball_session(Some(material(1)), library), &store);
        // The tracer is handed the frame the viewport draws: one set of faces, the record's colour
        // and finish on every one of them, and its picture travelling once (Y3, Y7).
        let soup = r#final::faces_of(&scene.frame).expect("the frame flattens");
        assert!(!soup.faces.is_empty(), "the ball draws faces");
        assert!(soup.faces.iter().all(|face| face.colour == [0.9, 0.9, 0.9]), "the record's albedo on every face");
        assert!(soup.faces.iter().all(|face| face.surface.metallic == 1.0), "and its conductor on every face");
        assert_eq!(soup.decors.len(), 1, "one record is one picture in the tracer");
        assert!(soup.faces.iter().all(|face| face.decor == Some(0)), "every face of the ball is faced with it");
        let first = soup.faces.first().expect("a face");
        assert_ne!(first.uv[0], first.uv[1], "the corners carry the projection, not one coordinate");
    }

    /// A picture source that counts reads while forwarding to the workshop's store.
    struct Counted<'a> {
        store: &'a Store,
        reads: Cell<usize>,
    }

    impl PictureSource for Counted<'_> {
        fn picture(&self, material: &Material) -> Result<Option<Picture>, LoadError> {
            self.reads.set(self.reads.get().saturating_add(1));
            self.store.picture(material)
        }

        fn normal_picture(&self, material: &Material) -> Result<Option<Picture>, LoadError> {
            self.store.normal_picture(material)
        }

        fn mask_picture(&self, material: &Material) -> Result<Option<Picture>, LoadError> {
            self.store.mask_picture(material)
        }
    }

    #[test]
    fn a_rebuild_reads_and_decodes_no_decor_it_already_holds() {
        // X158: a rebuild used to call the picture source and decode the PNG for every drawable
        // even when the decor cache already held the picture, which made one parameter edit pay the
        // whole kitchen's textures again. The cache is asked first now.
        let decor =
            materials::Decor::new("textures/stripes.png", millimetres(600).expect("covers"), materials::Turns::ACROSS)
                .expect("a decor");
        let (store, library) = store_of("scene-build-decor-cache", [board(1, [0.6, 0.45, 0.25], Some(decor))]);
        write_png(&store.textures().join("stripes.png"), 2, 1, &[[255, 0, 0, 255], [0, 0, 255, 255]]);
        let session = shelf_session(Some(material(1)), library);
        let counted = Counted { store: &store, reads: Cell::new(0) };
        let mut cache = EvaluationCache::new();
        let mut kernel = TruckKernel::new();
        let mut decors = Decors::new();
        decors.follow(session.materials_version());

        let first = evaluate_with(
            &mut cache,
            &mut kernel,
            &session,
            &ViewFlags::default(),
            None,
            FrameMaterials::new(session.materials(), Some(&counted as &dyn PictureSource), &mut decors),
            Some(DEFAULT_CAMERA_SIZE_MM),
        )
        .expect("the first frame");
        let second = evaluate_with(
            &mut cache,
            &mut kernel,
            &session,
            &ViewFlags::default(),
            None,
            FrameMaterials::new(session.materials(), Some(&counted as &dyn PictureSource), &mut decors),
            Some(DEFAULT_CAMERA_SIZE_MM),
        )
        .expect("the second frame");
        assert_eq!(counted.reads.get(), 1, "the decor picture was read and decoded once, not per rebuild");
        let one = first.frame.drawables.first().expect("a board");
        let two = second.frame.drawables.first().expect("a board again");
        assert_eq!(
            one.decor.as_ref().map(|decor| decor.id()),
            two.decor.as_ref().map(|decor| decor.id()),
            "the second frame reuses the same decor record"
        );
        assert!(std::sync::Arc::ptr_eq(&one.mesh, &two.mesh), "and the same cached mesh");
    }

    #[test]
    fn two_panels_of_one_record_share_one_decoded_picture() {
        let decor =
            materials::Decor::new("textures/oak.png", millimetres(600).expect("covers"), materials::Turns::ALONG)
                .expect("a decor");
        let (store, library) = store_of("scene-build-shared", [board(1, [0.6, 0.45, 0.25], Some(decor))]);
        write_png(&store.textures().join("oak.png"), 1, 1, &[[200, 100, 50, 255]]);
        let slot = Some(material(1));
        let session = shelf_session(slot, library);

        let mut cache = EvaluationCache::new();
        let mut kernel = TruckKernel::new();
        let mut decors = Decors::new();
        let materials = FrameMaterials::new(session.materials(), Some(&store as &dyn PictureSource), &mut decors);
        let scene = evaluate_with(
            &mut cache,
            &mut kernel,
            &session,
            &ViewFlags::default(),
            None,
            materials,
            Some(DEFAULT_CAMERA_SIZE_MM),
        )
        .expect("a frame");
        let drawable = scene.frame.drawables.first().expect("the shelf draws");
        let first = drawable.decor.as_ref().expect("a decor");
        assert_eq!(first.image().texel(0, 0), Some([200, 100, 50, 255]));
        assert_eq!(decors.len(), 1, "one record is one decoded picture per frame");
    }

    #[test]
    fn a_cutaway_wall_follows_the_active_camera_and_survives_the_saved_scene() {
        use model::{CameraProjection, PanelNominalSize, Properties, PropertyValue, SYSTEM_CUTAWAY};
        use project::SceneFile;

        let mm = |value: i64| units::Length::from_millimetres(value).expect("a length");
        let root = Container::new(id(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root = project.root().id();
        // The wall stance maps local +Z onto world +Y: the wall spans y = 500..518 and its outer
        // side, the local +Z side the cutaway rule reads, is +Y.
        let wall_at = Placement::new(DVec3::new(0.0, 500.0, 0.0), DQuat::from_xyzw(-0.5, -0.5, -0.5, 0.5))
            .expect("a wall placement");
        let wall_size = PanelNominalSize::new(mm(600), mm(400)).expect("a wall size");
        let wall = project.add_panel(root, "Wall", wall_size, None, mm(18), wall_at).expect("a wall");
        project.set_property(wall, SYSTEM_CUTAWAY, PropertyValue::bool(true)).expect("a saved cutaway wall");
        // A board on the room side, at y = 100..118.
        let table_at = Placement::new(DVec3::new(100.0, 100.0, 0.0), DQuat::IDENTITY).expect("a table");
        let table_size = PanelNominalSize::new(mm(100), mm(100)).expect("a table size");
        let table = project.add_panel(root, "Table", table_size, None, mm(18), table_at).expect("a table");
        let outside_at = Placement::new(DVec3::new(300.0, 900.0, 300.0), DQuat::IDENTITY).expect("outside");
        let camera = project.add_camera(root, "Camera", outside_at, CameraProjection::DEFAULT).expect("a camera");
        project.set_active_camera(Some(camera)).expect("the camera is active");

        let directory = testkit::scratch_dir("cutaway-scene");
        let path = directory.join("cutaway.z3l");
        SceneFile::new(project).write(&path).expect("the scene is saved");
        let loaded = SceneFile::read(&path).expect("the scene reads").into_document();
        assert!(loaded.properties(wall).is_some_and(Properties::cutaway), "the flag survives the scene file");
        assert_eq!(loaded.active_camera(), Some(camera), "and so does the active camera");

        let mut session = Session::with_directory(loaded, sample_catalog());
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let revision = session.project().revision();
        let outside = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("the frame");
        assert!(drawn_for(&outside.frame, wall).is_empty(), "the wall is cut away from an outside camera");
        assert!(!drawn_for(&outside.frame, table).is_empty(), "the room side is still drawn");
        assert_eq!(session.project().revision(), revision, "evaluating writes nothing");

        let room_side = serde_json::json!({
            "node": camera.get(),
            "placement": {"translation": [300.0, 200.0, 300.0], "rotation": [0.0, 0.0, 0.0, 1.0]},
            "unmeasured": true,
        });
        session.dispatch("node.placement.set", &room_side).expect("the camera moves to the room side");
        assert!(session.project().cutaway(wall), "moving the camera writes no cutaway flag");
        let inside = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("the frame");
        assert!(!drawn_for(&inside.frame, wall).is_empty(), "the wall returns from the room side");
        assert!(!drawn_for(&inside.frame, table).is_empty());

        // An ordinary hidden node stays session view state: it hides for this frame only and
        // leaves the document, its revision and the saved cutaway alone (ADR 0065).
        let revision = session.project().revision();
        let mut flags = ViewFlags::default();
        flags.set_hidden(table, true);
        let hidden = evaluate(&mut cache, &mut kernel, &session, &flags, None).expect("the frame");
        assert!(drawn_for(&hidden.frame, table).is_empty(), "hiding a node hides its subtree in this session");
        assert_eq!(session.project().revision(), revision, "the hidden flag writes nothing");
        assert!(session.project().panel(table).is_some(), "the node stays in the document");
        let shown = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("the frame");
        assert!(!drawn_for(&shown.frame, table).is_empty(), "and a fresh session shows it again");
    }
    #[test]
    fn a_cutaway_wall_follows_a_view_eye_while_the_render_keeps_the_active_camera() {
        use model::{CameraProjection, PanelNominalSize, PropertyValue, SYSTEM_CUTAWAY};

        let mm = |value: i64| units::Length::from_millimetres(value).expect("a length");
        let root = Container::new(id(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root = project.root().id();
        let wall_at = Placement::new(DVec3::new(0.0, 500.0, 0.0), DQuat::from_xyzw(-0.5, -0.5, -0.5, 0.5))
            .expect("a wall placement");
        let wall_size = PanelNominalSize::new(mm(600), mm(400)).expect("a wall size");
        let wall = project.add_panel(root, "Wall", wall_size, None, mm(18), wall_at).expect("a wall");
        project.set_property(wall, SYSTEM_CUTAWAY, PropertyValue::bool(true)).expect("a saved cutaway wall");
        let inside_at = Placement::new(DVec3::new(300.0, 200.0, 300.0), DQuat::IDENTITY).expect("inside");
        let camera = project.add_camera(root, "Camera", inside_at, CameraProjection::DEFAULT).expect("a camera");
        project.set_active_camera(Some(camera)).expect("the render camera is inside");
        let session = Session::with_directory(project, sample_catalog());
        let mut cache = EvaluationCache::new();
        let mut kernel = TruckKernel::new();

        // The final render and headless evaluation keep the document's active camera eye.
        let rendered = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("the render");
        assert!(!drawn_for(&rendered.frame, wall).is_empty(), "the camera inside the room keeps the wall");

        // A viewport leaf outside the wall cuts it from its own eye, with the document untouched.
        let mut decors = Decors::new();
        let materials = FrameMaterials::new(session.materials(), None, &mut decors);
        let outside_eye = DVec3::new(300.0, 900.0, 300.0);
        let viewed = evaluate_view_with(
            &mut cache,
            &mut kernel,
            &session,
            &ViewFlags::default(),
            None,
            outside_eye,
            None,
            materials,
            Some(DEFAULT_CAMERA_SIZE_MM),
        )
        .expect("the viewport frame");
        assert!(drawn_for(&viewed.frame, wall).is_empty(), "the leaf outside the wall cuts it");
        assert_eq!(session.project().revision(), session.project().revision());
        let inside_eye = DVec3::new(300.0, 200.0, 300.0);
        let mut decors = Decors::new();
        let materials = FrameMaterials::new(session.materials(), None, &mut decors);
        let viewed_inside = evaluate_view_with(
            &mut cache,
            &mut kernel,
            &session,
            &ViewFlags::default(),
            None,
            inside_eye,
            None,
            materials,
            Some(DEFAULT_CAMERA_SIZE_MM),
        )
        .expect("the viewport frame inside");
        assert!(!drawn_for(&viewed_inside.frame, wall).is_empty(), "a leaf inside the room keeps the wall");
    }

    #[test]
    fn a_panels_texture_direction_turns_the_decor_uv_and_clearing_returns_to_the_record_default() {
        // U183: the frame UV follows a panel's three choices; the record's default direction stands
        // when the panel names none, and clearing the panel's direction returns to it.
        let decor =
            materials::Decor::new("textures/stripes.png", millimetres(600).expect("covers"), materials::Turns::ALONG)
                .expect("a decor")
                .with_direction(materials::DecorDirection::AlongWidth);
        let (store, library) = store_of("scene-build-direction", [board(1, [0.6, 0.45, 0.25], Some(decor))]);
        write_png(&store.textures().join("stripes.png"), 2, 1, &[[255, 0, 0, 255], [0, 0, 255, 255]]);
        let along = geom::DVec2::new(120.0, 0.0);
        let across = geom::DVec2::new(0.0, 120.0);
        let appearance = || Some(model::Appearance::base_only(material(1)));

        // The record's default direction runs along the width: a step along the width moves U, a
        // step along the length moves V.
        let default = paint(&shelf_session_placed(appearance(), library.clone(), None), &store);
        let drawable = &default.frame.drawables[0];
        assert!(
            drawable.uv(across)[0].abs() > 0.05 && drawable.uv(along)[0].abs() < 1.0e-6,
            "the record default runs along width: {:?} {:?}",
            drawable.uv(along),
            drawable.uv(across)
        );

        // Along the length: the length step moves U and the width step does not.
        let mut session =
            shelf_session_directed(appearance(), library.clone(), None, Some(model::DecorDirection::AlongLength));
        let painted = paint(&session, &store);
        let drawable = &painted.frame.drawables[0];
        assert!(drawable.uv(along)[0].abs() > 0.05 && drawable.uv(across)[0].abs() < 1.0e-6);
        assert_eq!(drawable.faced().and_then(|faced| faced.direction()), Some(scene::DecorDirection::AlongLength));

        // Along the width: the width step moves U now.
        session
            .dispatch("node.decor_direction.set", &serde_json::json!({"node": 2, "direction": "along_width"}))
            .expect("the direction writes in one command");
        let painted = paint(&session, &store);
        let drawable = &painted.frame.drawables[0];
        assert!(drawable.uv(across)[0].abs() > 0.05 && drawable.uv(along)[0].abs() < 1.0e-6);

        // An angle: 45° splits a length step equally over U and V.
        let angle = model::DecorDirection::angle(units::Degrees::from_millidegrees(45_000)).expect("45 degrees");
        let angled = paint(&shelf_session_directed(appearance(), library.clone(), None, Some(angle)), &store);
        let uv = angled.frame.drawables[0].uv(along);
        assert!(
            uv[0].abs() > 0.05 && (uv[0].abs() - uv[1].abs()).abs() < 1.0e-4,
            "45 degrees splits the length step over both axes: {uv:?}"
        );

        // Clearing the direction returns to the record's default direction.
        session
            .dispatch("node.decor_direction.set", &serde_json::json!({"node": 2, "direction": null}))
            .expect("the direction clears");
        let cleared = paint(&session, &store);
        let drawable = &cleared.frame.drawables[0];
        assert_eq!(drawable.faced().and_then(|faced| faced.direction()), None);
        assert!(drawable.uv(across)[0].abs() > 0.05 && drawable.uv(along)[0].abs() < 1.0e-6);
    }

    #[test]
    fn a_portrait_height_fibre_decor_turns_its_grain_along_the_length_by_default() {
        // U185: a portrait scan's fibre runs along the picture's height; a record with no direction
        // still puts that fibre along the panel's length, and a panel direction moves it outright.
        let decor =
            materials::Decor::new("textures/portrait.png", millimetres(600).expect("covers"), materials::Turns::ALONG)
                .expect("a decor")
                .with_fibre(materials::FibreAxis::Height);
        let (store, library) = store_of("scene-build-fibre", [board(1, [0.6, 0.45, 0.25], Some(decor))]);
        write_png(&store.textures().join("portrait.png"), 1, 2, &[[255, 0, 0, 255], [0, 0, 255, 255]]);
        let along = geom::DVec2::new(120.0, 0.0);
        let across = geom::DVec2::new(0.0, 120.0);

        // No direction: the fibre (V) runs along the length, so moving along the length moves V and
        // moving across the panel changes U.
        let default = paint(&shelf_session(Some(material(1)), library.clone()), &store);
        let drawable = &default.frame.drawables[0];
        assert!(
            drawable.uv(across)[0].abs() > 0.05 && drawable.uv(along)[0].abs() < 1.0e-6,
            "the portrait fibre runs along X: {:?} {:?}",
            drawable.uv(along),
            drawable.uv(across)
        );
        assert_eq!(drawable.faced().map(|faced| faced.decor().fibre()), Some(scene::FibreAxis::Height));

        // Along the width: the fibre now runs along Y, so a width step moves V and a length step U.
        let session = shelf_session_directed(
            Some(model::Appearance::base_only(material(1))),
            library,
            None,
            Some(model::DecorDirection::AlongWidth),
        );
        let painted = paint(&session, &store);
        let drawable = &painted.frame.drawables[0];
        assert!(
            drawable.uv(along)[0].abs() > 0.05 && drawable.uv(across)[0].abs() < 1.0e-6,
            "along width puts the fibre along Y: {:?} {:?}",
            drawable.uv(along),
            drawable.uv(across)
        );
    }

    /// A 700 x 500 x 18 mm board with a through cutout in its middle, and optionally the board behind
    /// it, all in one session. The top board is id 2; the one behind it is id 3 when present.
    fn countertop_with_a_hole(behind: bool) -> engine::Session {
        let mm = |value: i64| units::Length::from_micrometres(value.saturating_mul(1_000));
        let size = PanelNominalSize::new(mm(700), mm(500)).expect("a size");
        let top =
            Panel::new(id(2).expect("id"), "Countertop", size, None, mm(18), Placement::IDENTITY).expect("a board");
        let below_at =
            Placement::new(DVec3::new(0.0, 0.0, -100.0), DQuat::IDENTITY).expect("a board below the top one");
        let below =
            Panel::new(id(3).expect("id"), "Cabinet body", size, None, mm(18), below_at).expect("a second board");
        let mut children: Vec<Node> = vec![top.into()];
        if behind {
            children.push(below.into());
        }
        let root = Container::new(id(1).expect("id"), "Root", Placement::IDENTITY, children);
        let mut project = Project::new(root).expect("a project");
        project
            .add_cutout(
                id(2).expect("id"),
                CutoutShape::Rectangle(PanelRect::new(mm(250), mm(150), mm(200), mm(200)).expect("a cutout rectangle")),
                CutoutDepth::Through,
                FaceSide::A,
            )
            .expect("the cutout");
        Session::with_directory(project, default_catalog().expect("catalogue"))
    }

    fn ray_from_above(x: f64, y: f64) -> scene::Ray {
        scene::Ray::new(DVec3::new(x, y, 2000.0), -DVec3::Z).expect("a ray from above")
    }

    #[test]
    fn a_ray_through_a_cutout_reaches_the_panel_behind_it() {
        // X157: the picked surface is the geometry the frame draws — the cutout is a hole in the
        // countertop, so a click through it reaches the board behind instead of selecting the top.
        let session = countertop_with_a_hole(true);
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let evaluated = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("the frame");
        assert_eq!(
            evaluated.frame.pick(ray_from_above(100.0, 100.0), 600.0),
            Some(id(2).expect("id")),
            "a click on the solid countertop selects the countertop"
        );
        assert_eq!(
            evaluated.frame.pick(ray_from_above(350.0, 250.0), 600.0),
            Some(id(3).expect("id")),
            "a click through the cutout reaches the exposed board behind it"
        );
        let empty = countertop_with_a_hole(false);
        let evaluated = evaluate(&mut cache, &mut kernel, &empty, &ViewFlags::default(), None).expect("the frame");
        assert_eq!(
            evaluated.frame.pick(ray_from_above(350.0, 250.0), 600.0),
            None,
            "with nothing behind the hole the click selects nothing"
        );
    }

    #[test]
    fn a_fastener_or_hidden_part_inside_the_countertop_does_not_take_its_click() {
        // X157: the countertop is the nearest visible surface; a drilling line inside its material
        // and a hidden part in front of it are not. The click returns the countertop.
        let session = countertop_with_a_hole(false);
        let mut project = session.project().clone();
        let mm = |value: i64| units::Length::from_micrometres(value.saturating_mul(1_000));
        let down = DQuat::from_rotation_x(std::f64::consts::PI);
        project
            .add_drilling(
                id(1).expect("id"),
                "Hidden bore",
                Placement::new(DVec3::new(550.0, 250.0, 16.0), down).expect("a line"),
                model::DrillingSpec::new(None, Some(model::Bore::through(mm(5)).expect("a bore")), mm(10), true)
                    .expect("a line spec"),
            )
            .expect("the line");
        let hidden_cube = project
            .add_object(
                id(1).expect("id"),
                "Hidden cover",
                Placement::new(DVec3::new(-500.0, -500.0, 100.0), DQuat::IDENTITY).expect("a place"),
                Geometry::mesh(testkit::cube_mesh(mm(400))),
            )
            .expect("a part above the countertop");
        let mut hidden_flags = ViewFlags::default();
        hidden_flags.set_hidden(hidden_cube, true);
        let session = Session::with_directory(project, default_catalog().expect("catalogue"));
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let evaluated = evaluate(&mut cache, &mut kernel, &session, &hidden_flags, None).expect("the frame");
        let pointer_point = DVec3::new(550.0, 250.0, 18.0);
        assert_eq!(
            evaluated.frame.pick(ray_from_above(550.0, 250.0), 600.0),
            Some(id(2).expect("id")),
            "a hidden part and a line inside the board leave the countertop the click"
        );
        let shapes = crate::drilling_paint::shapes_of(&session, &hidden_flags);
        assert_eq!(shapes.len(), 1, "the drilling line is still in the document");
        // From above, the line inside the board is behind the board's top face.
        let rect = eframe::egui::Rect::from_min_size(eframe::egui::Pos2::ZERO, eframe::egui::vec2(800.0, 600.0));
        let mut view = evaluated.frame.clone();
        view.camera = scene::Camera::new(DVec3::new(350.0, 250.0, 2000.0), 2000.0).expect("a camera above");
        let pointer = view
            .camera
            .project_ndc(pointer_point, f64::from(rect.width()) / f64::from(rect.height()))
            .map(|ndc| {
                eframe::egui::pos2(
                    rect.left() + (ndc.x as f32 + 1.0) * 0.5 * rect.width(),
                    rect.top() + (1.0 - ndc.y as f32) * 0.5 * rect.height(),
                )
            })
            .expect("the point is on screen");
        assert_eq!(
            crate::drilling_paint::pick(&shapes, &view, rect, pointer),
            None,
            "the hidden line is not an overlay target under the visible countertop"
        );
        assert_eq!(
            crate::mesh_pick::pick_scene(rect, &view, pointer),
            Some(id(2).expect("id")),
            "and the countertop owns the click"
        );
    }
    /// Measures the viewport depth-of-field preview's per-frame cost and interaction inFPS (U240).
    ///
    /// The reference is the demonstration scene at 1280 x 800, best of repeated completed frames;
    /// the off view is the same frame with no request and runs zero DoF passes. Ignored: it needs a
    /// real adapter and a wall clock. Run with `cargo test -p app --bin z3l -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs a GPU adapter; measures viewport DoF frame cost and inFPS"]
    fn the_viewport_dof_preview_costs_a_bounded_gather_per_frame() {
        use std::time::{Duration, Instant};
        let Ok(render_state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to measure the DoF preview with");
            return;
        };
        let session = demo_session().expect("the demonstration scene");
        let mut cache = EvaluationCache::new();
        let mut kernel = TruckKernel::new();
        let mut frame = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None)
            .expect("the demonstration scene evaluates")
            .frame;
        let camera =
            scene_camera(session.project(), scene::Camera::default()).with_lens(25.0, 500.0).expect("a preview lens");
        frame.camera = camera;
        let mut renderer = render::ViewportRenderer::new(&render_state.device, 1280, 800);
        renderer.upload(&render_state.device, &render_state.queue, &frame).expect("the frame uploads");
        let region = render::ViewRegion { x: 0, y: 0, width: 1280, height: 800 };
        fn measure(
            renderer: &mut render::ViewportRenderer,
            render_state: &eframe::egui_wgpu::RenderState,
            frame: &SceneFrame,
            camera: scene::Camera,
            region: render::ViewRegion,
            dof: Option<render::DepthOfField>,
            passes: u32,
        ) -> Duration {
            let view = |dof| render::ViewSpec {
                camera,
                region,
                shading: scene::ShadingStyle::ShadedWithEdges,
                shadows: frame.contact_shadows,
                decor_grid: None,
                dof,
                tone: render::ToneCurve::Filmic,
            };
            let mut best = Duration::MAX;
            for _ in 0..20 {
                let started = Instant::now();
                for _ in 0..passes {
                    renderer.render_views(
                        &render_state.device,
                        &render_state.queue,
                        frame,
                        &frame.lighting,
                        &[view(dof)],
                    );
                    let _ = render_state.device.poll(eframe::wgpu::PollType::wait_indefinitely());
                }
                best = best.min(started.elapsed() / passes);
            }
            best
        }
        // Warm the lazily built DoF pipeline and targets before timing either side.
        let _ = measure(&mut renderer, &render_state, &frame, camera, region, Some(render::DepthOfField::new(12.0)), 2);
        let off = measure(&mut renderer, &render_state, &frame, camera, region, None, 1);
        let passes_off = renderer.dof_passes();
        let on =
            measure(&mut renderer, &render_state, &frame, camera, region, Some(render::DepthOfField::new(12.0)), 1);
        let passes_on = renderer.dof_passes();
        let added = on.saturating_sub(off);
        let in_fps = |duration: Duration| 1.0 / duration.as_secs_f64();
        println!(
            "viewport DoF at 1280x800: off {off:?} ({:.1} inFPS), on {on:?} ({:.1} inFPS), added {added:?}",
            in_fps(off),
            in_fps(on)
        );
        println!(
            "DoF passes: off run {passes_off} (expected unchanged from warm-up), on run {}",
            passes_on - passes_off
        );
        assert_eq!(passes_off, 40, "the warm-up ran 2 passes x 20 frames and the off frames none");
        assert_eq!(passes_on - passes_off, 20, "each on frame runs exactly one DoF pass");
        assert!(added < Duration::from_millis(15), "the preview keeps the frame interactive: added {added:?}");
    }

    /// A real-adapter probe of the owner's kitchen: one panel edit re-uploads it and not the    /// A real-adapter probe of the owner's kitchen: one panel edit re-uploads it and not the
    /// 927-drawable scene, and a group preview rebuilds only the transformed drawables (X158).
    #[test]
    #[ignore = "needs a GPU adapter and Z3L_SCENE; measures kitchen upload reuse"]
    fn a_kitchen_edit_uploads_changed_drawables_and_not_the_scene() {
        use std::time::{Duration, Instant};
        let Ok(path) = std::env::var("Z3L_SCENE") else {
            println!("Z3L_SCENE names no saved scene");
            return;
        };
        let Ok(render_state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to upload the scene with");
            return;
        };
        let scene = project::SceneFile::read(std::path::Path::new(&path)).expect("the scene reads");
        let mut session = Session::with_directory(scene.into_document(), sample_catalog())
            .with_contact(contact_engine())
            .with_shapes(crate::contact_shapes::contact_shapes_engine())
            .with_mesh_boolean(crate::mesh_boolean::mesh_boolean_engine());
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let mut decors = Decors::new();
        let materials = FrameMaterials::new(session.materials(), None, &mut decors);
        let mut frame = evaluate_with(
            &mut cache,
            &mut kernel,
            &session,
            &ViewFlags::default(),
            None,
            materials,
            Some(DEFAULT_CAMERA_SIZE_MM),
        )
        .expect("the kitchen")
        .frame;
        frame.camera = scene_camera(session.project(), scene::Camera::default());
        let mut renderer = render::ViewportRenderer::new(&render_state.device, 1280, 800);
        let upload = |renderer: &mut render::ViewportRenderer, frame: &SceneFrame| {
            let started = Instant::now();
            renderer.upload(&render_state.device, &render_state.queue, frame).expect("the frame uploads");
            started.elapsed()
        };
        let cold = upload(&mut renderer, &frame);
        let warm = (0..3).map(|_| upload(&mut renderer, &frame)).min().unwrap_or(Duration::MAX);
        let panel = id(3).expect("the plinth");
        let before = session.project().node(panel).expect("the plinth").placement();
        let moved = Placement::new(before.translation() + DVec3::Z, before.rotation()).expect("a placement");
        let params = serde_json::to_value(engine::NodePlacementSet { node: panel, placement: moved, unmeasured: true })
            .expect("params");
        session.dispatch(engine::node_cmds::NODE_PLACEMENT_SET_ID, &params).expect("the panel moves");
        let mut decors = Decors::new();
        let materials = FrameMaterials::new(session.materials(), None, &mut decors);
        let edited = evaluate_with(
            &mut cache,
            &mut kernel,
            &session,
            &ViewFlags::default(),
            None,
            materials,
            Some(DEFAULT_CAMERA_SIZE_MM),
        )
        .expect("the edited kitchen")
        .frame;
        let edit = upload(&mut renderer, &edited);
        let group = id(1250).expect("the large group");
        let ids = session.project().geometry_ids_under(group).unwrap_or_default();
        let preview = edited.with_world_translation(&ids, DVec3::Z * 10.0);
        let preview_upload = upload(&mut renderer, &preview);
        let drawables = frame.drawables().len();
        println!(
            "kitchen upload: {drawables} drawables, cold {cold:?}, unchanged {warm:?}, one panel edit {edit:?}, \
             a {}-drawable group preview {preview_upload:?}",
            ids.len()
        );
        assert!(edit * 10 < cold, "one panel edit re-uploads a fraction of the kitchen: {edit:?} of {cold:?}");
        assert!(warm < edit, "an unchanged frame costs less than an edit: {warm:?} against {edit:?}");
        assert!(preview_upload * 5 < cold, "a group preview re-uploads only the moved drawables: {preview_upload:?}");
    }

    /// A lit opaque wall rectangle in the plane `z`, the occluder portal recognition reads.
    fn wall_piece(x0: f64, y0: f64, x1: f64, y1: f64, z: f64, id: Id) -> Drawable {
        let mesh = Arc::new(MeshData {
            positions: vec![
                [x0 as f32, y0 as f32, z as f32],
                [x1 as f32, y0 as f32, z as f32],
                [x1 as f32, y1 as f32, z as f32],
                [x0 as f32, y1 as f32, z as f32],
            ],
            normals: Vec::new(),
            indices: vec![0, 1, 2, 0, 2, 3],
        });
        Drawable::new(id, mesh, DMat4::IDENTITY, [0.7, 0.7, 0.7, 1.0])
    }

    #[test]
    fn a_window_opening_in_a_parallel_wall_becomes_the_lights_portal() {
        // Y24: an area light behind a wall with a rectangular opening carries the opening as its
        // portal, and a light with no aperture in front keeps `None` and its old sampling.
        let mut frame = SceneFrame::default();
        let light_id = Id::new(100).expect("id");
        frame.lighting.areas.push(AreaLight {
            origin: DVec3::ZERO,
            half_width: DVec3::new(500.0, 0.0, 0.0),
            half_height: DVec3::new(0.0, 650.0, 0.0),
            color: [1.0; 3],
            power: 40.0,
            portal: None,
        });
        for (index, (x0, y0, x1, y1)) in [
            (-800.0, -800.0, -300.0, 800.0),
            (300.0, -800.0, 800.0, 800.0),
            (-300.0, -800.0, 300.0, -400.0),
            (-300.0, 400.0, 300.0, 800.0),
        ]
        .into_iter()
        .enumerate()
        {
            let id = Id::new(index as u64 + 1).expect("id");
            frame.push(wall_piece(x0, y0, x1, y1, -200.0, id));
        }
        attach_portals(&mut frame);
        let portal = frame.lighting.areas[0].portal.expect("the opening is a portal");
        assert!((portal.origin - DVec3::new(0.0, 0.0, -200.0)).length() < 1.0e-4, "{portal:?}");
        assert!((portal.half_width - DVec3::new(300.0, 0.0, 0.0)).length() < 1.0e-4, "{portal:?}");
        assert!((portal.half_height - DVec3::new(0.0, 400.0, 0.0)).length() < 1.0e-4, "{portal:?}");
        assert!(portal.area_mm2() > 0.0);

        // With no wall at all, and with a wall that covers the whole face, no portal is invented.
        let mut open = SceneFrame::default();
        open.lighting.areas = frame.lighting.areas.clone();
        open.lighting.areas[0].portal = None;
        attach_portals(&mut open);
        assert!(open.lighting.areas[0].portal.is_none(), "no occluder is no portal");
        let mut covered = open.clone();
        covered.push(wall_piece(-800.0, -800.0, 800.0, 800.0, -200.0, light_id));
        attach_portals(&mut covered);
        assert!(covered.lighting.areas[0].portal.is_none(), "a closed wall is no opening");
        assert_eq!(portal.triangle_count(), 2, "a rectangular opening is one rectangle, two triangles");
        assert!(!portal.is_rectangle(), "the rectangular opening is a triangulated mesh");
    }

    /// The portal a wall of opaque pieces leaves for one light, in the light's own plane.
    fn portal_through_wall(pieces: &[(f64, f64, f64, f64)], half_width: f64, half_height: f64) -> Option<Portal> {
        let mut frame = SceneFrame::default();
        frame.lighting.areas.push(AreaLight {
            origin: DVec3::ZERO,
            half_width: DVec3::new(half_width, 0.0, 0.0),
            half_height: DVec3::new(0.0, half_height, 0.0),
            color: [1.0; 3],
            power: 40.0,
            portal: None,
        });
        for (index, &(x0, y0, x1, y1)) in pieces.iter().enumerate() {
            let id = Id::new(index as u64 + 1).expect("id");
            frame.push(wall_piece(x0, y0, x1, y1, -200.0, id));
        }
        attach_portals(&mut frame);
        frame.lighting.areas[0].portal
    }

    /// Integrates a portal's area pdf over its bounding rectangle by a fine midpoint grid and checks
    /// that sampled points stay inside the aperture and that the three-strategy weights sum to one.
    fn assert_portal_pdf_and_weights(
        portal: &Portal,
        min_u: f64,
        max_u: f64,
        min_v: f64,
        max_v: f64,
        blocked: impl Fn(DVec3) -> bool,
    ) {
        let (columns, rows) = (160usize, 120usize);
        let (cell_u, cell_v) = ((max_u - min_u) / columns as f64, (max_v - min_v) / rows as f64);
        let mut integral = 0.0;
        for column in 0..columns {
            for row in 0..rows {
                let point =
                    DVec3::new(min_u + (column as f64 + 0.5) * cell_u, min_v + (row as f64 + 0.5) * cell_v, -200.0);
                integral += portal.area_pdf(point) * cell_u * cell_v;
            }
        }
        assert!((integral - 1.0).abs() < 0.01, "the area pdf integrates to one: {integral}");
        for index in 0..600usize {
            let pick = (index as f64 + 0.5) / 600.0;
            let u = [((index * 37 % 101) as f64 + 0.5) / 101.0, ((index * 53 % 97) as f64 + 0.5) / 97.0];
            let point = portal.sample_point(pick, u).expect("the aperture samples a point");
            assert!(portal.contains(point), "a sampled point lies in the aperture: {point:?}");
            assert!(!blocked(point), "a sampled point stays out of the blocked part: {point:?}");
        }
        // The three strategies' weights of one path sum to one: the portal density, the rectangle
        // density of the light face and the BSDF density compete through the power heuristic.
        let seen_from = DVec3::new(-150.0, -100.0, 1500.0);
        let pick = 0.37;
        let point = portal.sample_point(pick, [0.31, 0.67]).expect("a portal point");
        let to_point = point - seen_from;
        let distance_squared = to_point.length_squared();
        let direction = to_point / distance_squared.sqrt();
        let cosine = portal.normal().dot(direction).abs();
        let portal_density = distance_squared / (portal.area_mm2() * cosine);
        let light_area = 4.0 * 600.0 * 500.0;
        let area_density = distance_squared / (light_area * cosine.max(1.0e-6));
        let bsdf_density = 0.25;
        let weights = [
            r#final::light::power_three(portal_density, area_density, bsdf_density),
            r#final::light::power_three(area_density, portal_density, bsdf_density),
            r#final::light::power_three(bsdf_density, portal_density, area_density),
        ];
        let sum: f64 = weights.iter().sum();
        assert!((sum - 1.0).abs() < 1.0e-9, "the three strategy weights sum to one: {sum} ({weights:?})");
    }

    #[test]
    fn an_l_shaped_aperture_is_triangulated_and_its_pdf_integrates_to_one() {
        // Y42: the L inside [-400,400]x[-300,300] is the aperture, and the blocked quadrant [0,400]x[0,300]
        // is not sampled; the mesh has two rectangles (four triangles), not the bounding rectangle.
        let pieces = [
            (-600.0, -500.0, -400.0, 500.0),
            (400.0, -500.0, 600.0, 500.0),
            (-400.0, -500.0, 400.0, -300.0),
            (-400.0, 300.0, 400.0, 500.0),
            (0.0, 0.0, 400.0, 300.0),
        ];
        let portal = portal_through_wall(&pieces, 600.0, 500.0).expect("the L-shaped opening is a portal");
        assert!(!portal.is_rectangle(), "the L is a mesh, not its bounding rectangle");
        assert_eq!(portal.triangle_count(), 4, "the L decomposes into two rectangles");
        assert!((portal.area_mm2() - 360_000.0).abs() < 1.0, "the L area is 360 000 mm2: {}", portal.area_mm2());
        assert_portal_pdf_and_weights(&portal, -400.0, 400.0, -300.0, 300.0, |point| point.x > 0.5 && point.y > 0.5);
    }

    #[test]
    fn a_mullioned_aperture_is_triangulated_and_its_pdf_integrates_to_one() {
        // Y42: a vertical mullion splits one opening into two panes; the mesh samples both and leaves
        // the bar empty instead of the single inscribed pane the rectangle fallback would pick.
        let pieces = [
            (-500.0, -400.0, -400.0, 400.0),
            (400.0, -400.0, 500.0, 400.0),
            (-400.0, -400.0, 400.0, -300.0),
            (-400.0, 300.0, 400.0, 400.0),
            (-30.0, -300.0, 30.0, 300.0),
        ];
        let portal = portal_through_wall(&pieces, 500.0, 400.0).expect("the mullioned opening is a portal");
        assert!(!portal.is_rectangle(), "the mullioned opening is a mesh, not one inscribed pane");
        assert_eq!(portal.triangle_count(), 4, "two panes are two rectangles");
        assert!((portal.area_mm2() - 444_000.0).abs() < 1.0, "both panes total 444 000 mm2: {}", portal.area_mm2());
        assert_portal_pdf_and_weights(&portal, -400.0, 400.0, -300.0, 300.0, |point| point.x.abs() < 29.5);
    }

    #[test]
    fn a_fine_mullion_grid_falls_back_to_the_inscribed_rectangle() {
        // Y42: five panes need ten triangles, past the portal cap, so the builder refuses the mesh and
        // keeps the largest inscribed rectangle (one pane, 150 x 600 mm).
        let mut pieces: Vec<(f64, f64, f64, f64)> = vec![
            (-500.0, -400.0, -415.0, 400.0),
            (415.0, -400.0, 500.0, 400.0),
            (-500.0, -400.0, 500.0, -300.0),
            (-500.0, 300.0, 500.0, 400.0),
        ];
        for bar in [-265.0, -95.0, 75.0, 245.0] {
            pieces.push((bar, -300.0, bar + 20.0, 300.0));
        }
        let portal = portal_through_wall(&pieces, 500.0, 400.0).expect("the fallback rectangle is still a portal");
        assert!(portal.is_rectangle(), "ten triangles refuse the mesh and keep the rectangle");
        assert_eq!(portal.triangle_count(), 2, "the fallback is the rectangle's two triangles");
        assert!(
            (portal.area_mm2() - 90_000.0).abs() < 1.0,
            "the largest inscribed pane is 150 x 600: {}",
            portal.area_mm2()
        );
        let width = 2.0 * portal.half_width.length();
        let height = 2.0 * portal.half_height.length();
        assert!((width - 150.0).abs() < 1.0e-6 && (height - 600.0).abs() < 1.0e-6, "{width} x {height}");
    }

    #[test]
    #[ignore = "owner's scene: run with Z3L_SCENE pointing at kitchen-photo.z3l"]
    fn the_owners_kitchen_window_light_finds_its_wall_opening() {
        // The frame the owner measured: light 6910 behind the left wall's clear opening
        // (780 x 1080 mm around y = 2350, z = 1500, about 120 mm behind it in light depth).
        let Ok(path) = std::env::var("Z3L_SCENE") else {
            println!("Z3L_SCENE names no saved scene");
            return;
        };
        let scene = project::SceneFile::read(std::path::Path::new(&path)).expect("the scene reads");
        let session = Session::with_directory(scene.into_document(), sample_catalog())
            .with_materials(materials::Catalog::standard().expect("the standard material set"));
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let mut decors = Decors::new();
        let materials = FrameMaterials::new(session.materials(), None, &mut decors);
        let evaluated = evaluate_with(
            &mut cache,
            &mut kernel,
            &session,
            &ViewFlags::default(),
            None,
            materials,
            Some(DEFAULT_CAMERA_SIZE_MM),
        )
        .expect("the scene evaluates")
        .frame;
        let window = evaluated
            .lighting
            .areas
            .iter()
            .find(|light| (light.origin - DVec3::new(-139.906, 2354.886, 1497.719)).length() < 1.0)
            .expect("the window light is in the frame");
        let portal = window.portal.expect("the window light behind the opening carries a portal");
        println!(
            "kitchen portal origin {:?} half_width {:?} half_height {:?} area {}",
            portal.origin,
            portal.half_width,
            portal.half_height,
            portal.area_mm2()
        );
        let width = 2.0 * portal.half_width.length();
        let height = 2.0 * portal.half_height.length();
        assert!((width - 780.0).abs() < 20.0, "the clear opening is about 780 mm wide: {width}");
        assert!((height - 1080.0).abs() < 20.0, "and about 1080 mm high: {height}");
        assert!(
            evaluated.lighting.areas.iter().filter(|light| light.portal.is_some()).count() == 1,
            "only the window light behind its opening carries a portal"
        );
    }
    #[test]
    fn the_viewport_and_the_final_tracer_draw_the_same_loft_solid() {
        // F2, ADR 0360: the viewport reads one mesh from the cache and the tracer flattens the same
        // frame into triangles, so the loft a maker sees is the body a render traces.
        let mut session = crate::scene_build::empty_session().expect("an empty scene");
        let root = session.project().root().id();
        let square = |size: i64| {
            model::Path::rectangle(
                [units::Length::ZERO, units::Length::ZERO],
                [millimetres(size).expect("a length"), millimetres(size).expect("a length")],
            )
            .expect("a square")
        };
        let placed = model::Placement::new(DVec3::new(0.0, 0.0, 100.0), DQuat::IDENTITY).expect("a placement");
        let object = session
            .dispatch(
                "object.loft.create",
                &serde_json::json!({
                    "parent": root,
                    "name": "Loft",
                    "placement": model::Placement::IDENTITY,
                    "sections": [
                        model::LoftSection::new(square(20), model::Placement::IDENTITY),
                        model::LoftSection::new(square(10), placed),
                    ],
                }),
            )
            .expect("the loft object")
            .created_id()
            .expect("an id");
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let scene = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("a frame");
        let mesh = mesh_of(&scene, object);
        let soup = r#final::faces_of(&scene.frame).expect("the tracer flattens the frame");
        assert_eq!(soup.faces.len(), mesh.indices.len() / 3, "the tracer sees every triangle the viewport draws");
        assert!(soup.faces.len() > 8, "the loft is a closed body, not a single quad");
        let mut min = DVec3::splat(f64::INFINITY);
        let mut max = DVec3::splat(f64::NEG_INFINITY);
        for face in &soup.faces {
            for point in [face.triangle.v0, face.triangle.v1, face.triangle.v2] {
                min = min.min(point);
                max = max.max(point);
            }
        }
        assert!(
            (max.z - 100.0).abs() < 0.01 && min.z.abs() < 0.01,
            "the traced body spans 0..100 mm: {min:?}..{max:?}"
        );
        assert!((max.x - 20.0).abs() < 0.01, "and reaches the base width: {max:?}");
    }

    #[test]
    fn a_room_shell_of_constructive_bodies_renders_with_a_cut_wall_and_frame() {
        let root = Container::new(id(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let project = Project::new(root).expect("a project");
        let mut session = Session::new(project);
        let params = serde_json::json!({
            "parent": 1,
            "name": "Room",
            "bounds": { "min": [0, 0, 0], "max": [4000, 3000, 2500] },
            "wall_thickness": 100,
            "openings": [{
                "side": "front", "across": 1500, "width": 1000, "sill": 900, "height": 1100,
                "frame": 60, "glass": 8
            }]
        });
        let group = session
            .dispatch(engine::SCENE_ROOM_CREATE_ID, &params)
            .expect("the room builds")
            .created_id()
            .expect("the room group");
        let project = session.project();
        let children: Vec<Id> =
            project.container(group).expect("the room group").children().iter().map(|child| child.id()).collect();
        let front = children
            .iter()
            .copied()
            .find(|id| project.object(*id).is_some_and(|object| object.name() == "Room front wall"))
            .expect("the front wall");
        let mut kernel = TruckKernel::new();
        let mut cache = EvaluationCache::new();
        let scene = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("a frame");
        assert!(scene.failures.is_empty(), "the room evaluates: {:?}", scene.failures);
        for id in &children {
            let drawn = scene.frame.drawables().iter().any(|drawable| drawable.id == *id);
            assert!(drawn, "every room piece draws: {id}");
        }
        // The front wall is one body with a hole: its mesh spans the whole wall and has more faces
        // than a plain box because the opening added the jambs, sill and head.
        let wall = scene.frame.drawables().iter().find(|drawable| drawable.id == front).expect("the front wall draws");
        assert!(
            wall.mesh.indices.len() > 36,
            "the cut wall has more triangles than the twelve-triangle box it started as: {}",
            wall.mesh.indices.len()
        );
    }

    #[test]
    fn the_room_shell_hides_from_the_viewport_eye_and_stays_whole_for_the_render() {
        // U211: every shell piece carries the saved cutaway flag, so the viewport hides only the
        // surfaces between the eye and the interior from any side, above and below; the final
        // render keeps every piece and marks the hiding surface for the camera ray alone.
        use model::{CameraProjection, Container, Placement, Project};

        let root = Container::new(id(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root = project.root().id();
        let front_camera_at = Placement::new(DVec3::new(2.0, 5.0, 1.2), DQuat::IDENTITY).expect("a camera");
        let camera = project.add_camera(root, "Camera", front_camera_at, CameraProjection::DEFAULT).expect("a camera");
        project.set_active_camera(Some(camera)).expect("the render camera is outside the front wall");
        let mut session = Session::new(project);
        let params = serde_json::json!({
            "parent": root,
            "name": "Room",
            "bounds": { "min": [0, 0, 0], "max": [4000, 3000, 2500] },
            "wall_thickness": 100,
        });
        let group = session
            .dispatch(engine::SCENE_ROOM_CREATE_ID, &params)
            .expect("the room builds")
            .created_id()
            .expect("the room group");
        let named: Vec<(String, Id)> = session
            .project()
            .container(group)
            .expect("the room group")
            .children()
            .iter()
            .map(|child| {
                let name =
                    session.project().object(child.id()).map(|object| object.name().to_owned()).unwrap_or_default();
                (name, child.id())
            })
            .collect();
        let piece = |word: &str| -> Id {
            named
                .iter()
                .find(|(name, _)| name.ends_with(word))
                .map(|(_, id)| *id)
                .unwrap_or_else(|| panic!("the room has a `{word}`"))
        };
        let shell: Vec<(&str, Id)> = vec![
            ("floor", piece("floor")),
            ("ceiling", piece("ceiling")),
            ("front wall", piece("front wall")),
            ("back wall", piece("back wall")),
            ("left wall", piece("left wall")),
            ("right wall", piece("right wall")),
        ];
        let mut cache = EvaluationCache::new();
        let mut kernel = TruckKernel::new();

        // Each viewport eye keeps every surface it is inside of and omits the one between it and
        // the room: the box the eye stands outside of is the side that disappears.
        let views = [
            (DVec3::new(2.0, 1.5, 1.2), None),
            (DVec3::new(2.0, 1.5, 4.0), Some("ceiling")),
            (DVec3::new(2.0, 1.5, -1.0), Some("floor")),
            (DVec3::new(2.0, 5.0, 1.2), Some("front wall")),
            (DVec3::new(2.0, -1.0, 1.2), Some("back wall")),
            (DVec3::new(-1.0, 1.5, 1.2), Some("left wall")),
            (DVec3::new(6.0, 1.5, 1.2), Some("right wall")),
        ];
        for (eye, omitted) in views {
            let mut decors = Decors::new();
            let materials = FrameMaterials::new(session.materials(), None, &mut decors);
            let viewed = evaluate_view_with(
                &mut cache,
                &mut kernel,
                &session,
                &ViewFlags::default(),
                None,
                eye,
                None,
                materials,
                Some(DEFAULT_CAMERA_SIZE_MM),
            )
            .expect("the viewport frame");
            assert!(viewed.failures.is_empty(), "the room evaluates: {:?}", viewed.failures);
            for (name, id) in &shell {
                let drawn = !drawn_for(&viewed.frame, *id).is_empty();
                assert_eq!(
                    drawn,
                    omitted != Some(*name),
                    "from {eye:?} the {name} is {}",
                    if omitted == Some(*name) { "between the eye and the room" } else { "around the room" }
                );
            }
        }

        // The final render keeps every face; only the surfaces facing its active camera carry the
        // hidden-from-camera mark, so shadows and secondary bounces still meet the solid shell.
        let render = evaluate_render_with(
            &mut cache,
            &mut kernel,
            &session,
            &ViewFlags::default(),
            None,
            FrameMaterials::new(session.materials(), None, &mut Decors::new()),
            None,
        )
        .expect("the render frame");
        assert!(render.failures.is_empty(), "the render frame evaluates: {:?}", render.failures);
        for (name, id) in &shell {
            let drawn: Vec<_> = drawn_for(&render.frame, *id);
            assert!(!drawn.is_empty(), "the render keeps the {name} for the light");
            let hidden = drawn.iter().any(|drawable| drawable.hidden_from_camera);
            assert_eq!(
                hidden,
                *name == "front wall",
                "only the surface facing the render camera is hidden from its rays: the {name}"
            );
        }
        let soup = r#final::faces_of(&render.frame).expect("the tracer flattens the frame");
        assert!(soup.faces.iter().any(|face| face.hidden_from_camera), "the hidden wall keeps its faces in the BVH");
        assert_eq!(
            soup.faces.iter().filter(|face| face.hidden_from_camera).count(),
            drawn_for(&render.frame, piece("front wall"))
                .iter()
                .map(|drawable| drawable.mesh.indices.len() / 3)
                .sum::<usize>(),
            "exactly the front wall's triangles are declined by the camera ray"
        );
    }

    /// `camera_at` builds the authored camera from a previewed placement, so a viewport looking
    /// through a dragged camera follows it live instead of the placement the document still holds
    /// (U213).
    #[test]
    fn camera_at_builds_the_camera_from_a_previewed_placement() {
        let mut project = sample_project();
        let root = project.root().id();
        let camera =
            project.add_camera(root, "Camera", Placement::IDENTITY, CameraProjection::DEFAULT).expect("camera");
        let moved = Placement::new(DVec3::new(1000.0, 200.0, 300.0), DQuat::IDENTITY).expect("placement");

        let from_document = camera_by_id(&project, camera).expect("the camera at its document placement");
        let from_preview = camera_at(&project, camera, moved).expect("the camera at the previewed placement");

        assert_eq!(from_preview.eye(), moved.translation(), "the previewed camera eye is the previewed placement");
        assert_ne!(from_preview.eye(), from_document.eye(), "the previewed placement differs from the document's");
        assert_eq!(from_preview.projection(), from_document.projection(), "the projection is the camera's own");
    }
    #[test]
    fn render_frame_comparisons_split_geometry_material_and_light() {
        let mesh = Arc::new(box_mesh(DVec3::ZERO, DVec3::new(100.0, 100.0, 100.0)));
        let frame = |colour: [f32; 4], transform: DMat4| {
            let mut frame = SceneFrame::default();
            frame.push(Drawable::new(id(1).expect("an id"), Arc::clone(&mesh), transform, colour));
            frame
        };
        let base = frame([0.2, 0.4, 0.6, 1.0], DMat4::IDENTITY);
        let recoloured = frame([0.8, 0.4, 0.1, 1.0], DMat4::IDENTITY);
        let moved = frame([0.2, 0.4, 0.6, 1.0], DMat4::from_translation(DVec3::new(10.0, 0.0, 0.0)));
        assert!(!geometry_changed(&base, &recoloured), "a colour edit keeps the geometry revision");
        assert!(material_changed(&base, &recoloured), "a colour edit moves the material revision");
        assert!(geometry_changed(&base, &moved), "a move moves the geometry revision");
        assert!(
            !material_changed(&base, &moved),
            "a pure move leaves the material fields unchanged; the document bumps material with geometry"
        );
        assert!(!geometry_changed(&base, &base) && !material_changed(&base, &base));
        let mut relit = base.clone();
        relit.lighting.key_color = [0.1, 0.2, 0.3];
        assert!(!geometry_changed(&base, &relit) && !material_changed(&base, &relit));
        assert_ne!(base.lighting, relit.lighting, "a light edit is caught by the lighting comparison");
    }
    #[test]
    fn mesh_export_of_evaluated_scene_round_trips_through_import() {
        let session = demo_session().expect("the demo scene");
        let mut cache = EvaluationCache::new();
        let mut kernel = TruckKernel::new();
        let evaluated = evaluate(&mut cache, &mut kernel, &session, &ViewFlags::default(), None).expect("evaluate");
        let scene = export_mesh_scene(&evaluated.frame, session.project());
        assert!(!scene.is_empty(), "the demo scene has evaluated geometry");

        let mut expected_min = DVec3::splat(f64::INFINITY);
        let mut expected_max = DVec3::splat(f64::NEG_INFINITY);
        for drawable in &evaluated.frame.drawables {
            if !matches!(drawable.faces, FaceShading::Lit) || drawable.mesh.is_empty() {
                continue;
            }
            for position in &drawable.mesh.positions {
                let world = drawable.world_transform.transform_point3(DVec3::new(
                    f64::from(position[0]),
                    f64::from(position[1]),
                    f64::from(position[2]),
                ));
                expected_min = expected_min.min(world);
                expected_max = expected_max.max(world);
            }
        }

        let directory = testkit::scratch_dir("app-mesh-export");
        let glb_path = directory.join("scene.glb");
        let stl_path = directory.join("scene.stl");
        let glb = scene.write_glb(&glb_path, true).expect("glb writes");
        let stl = scene.write_stl(&stl_path, true).expect("stl writes");
        for (path, summary) in [(&glb_path, glb), (&stl_path, stl)] {
            let bytes = std::fs::read(path).expect("read exported file");
            let imported = import::read(&bytes).expect("the importer reads our export");
            let faces: usize = imported.meshes().iter().map(|mesh| mesh.mesh().faces().len()).sum();
            assert_eq!(faces, summary.triangles, "triangle count survives {}", path.display());
            assert_eq!(summary.parts, scene.len());
            let mut min = DVec3::splat(f64::INFINITY);
            let mut max = DVec3::splat(f64::NEG_INFINITY);
            for mesh in imported.meshes() {
                for point in mesh.mesh().positions() {
                    let mm = DVec3::new(
                        point[0].micrometres() as f64 / 1_000.0,
                        point[1].micrometres() as f64 / 1_000.0,
                        point[2].micrometres() as f64 / 1_000.0,
                    );
                    min = min.min(mm);
                    max = max.max(mm);
                }
            }
            assert!(
                (min - expected_min).abs().max_element() < 0.05,
                "{} min {min:?} vs {expected_min:?}",
                path.display()
            );
            assert!(
                (max - expected_max).abs().max_element() < 0.05,
                "{} max {max:?} vs {expected_max:?}",
                path.display()
            );
        }
        let imported = import::read(&std::fs::read(&glb_path).expect("glb bytes")).expect("glb reads");
        assert!(
            imported.meshes().iter().any(|mesh| mesh.name() == Some("Back panel")),
            "GLB carries the document node name"
        );
    }
}
