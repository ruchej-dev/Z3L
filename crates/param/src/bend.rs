//! The deform stage of a bent panel: the finished flat developed body becomes the curved slab.
//!
//! The flat panel — core, machining, bevels, profiles and bands — is built and tessellated as
//! before; this module maps its vertices and normals onto the form's path in the developed
//! direction (ADR 0386). The developed length is preserved, the width runs along the bend axis and
//! the thickness follows the path normal.

use std::collections::HashMap;

use geom::{DVec2, DVec3, MeshData};
use model::{BendAxis, BentForm};
use units::Length;

use crate::ParamError;

/// Largest chord error a station step may leave on the bent surface, in millimetres.
const CHORD_TOLERANCE_MM: f64 = 0.05;
/// Smallest station angle step, in radians.
const MIN_STEP_RAD: f64 = 0.004;
/// Largest station angle step, in radians (about 20°), for a tight bend.
const MAX_STEP_RAD: f64 = 0.35;
/// Cap on the stations one bend may split the mesh at, so a hostile record stays bounded.
const MAX_BEND_STATIONS: usize = 128;
/// Distance under which a vertex counts as lying on a clipping plane, in millimetres.
const CLIP_EPSILON_MM: f64 = 1.0e-7;
/// Quantum of the vertex dedup key, in millimetres: one nanometre.
const KEY_QUANTUM_INV: f64 = 1.0e6;

/// Deforms a flat panel-local mesh by the bent form, in place.
///
/// `developed_length` is the panel's developed size along the bent direction and `thickness` its
/// resolved thickness, both in document units. A mesh built from the flat body and its bands is
/// mapped by the same path, so cutouts and bands follow the bend.
pub fn deform_bent_mesh(
    mesh: &mut MeshData,
    form: BentForm,
    developed_length: Length,
    thickness: Length,
) -> Result<(), ParamError> {
    let shape = form.shape()?;
    if mesh.positions.is_empty() || mesh.indices.is_empty() {
        return Ok(());
    }
    let length_mm = shape.developed_mm().max(developed_length.millimetres_f64());
    let path = BendPath::new(form, shape, length_mm);
    let thickness_mm = thickness.millimetres_f64();
    let steps = station_count(path.shape.radius_mm(), path.shape.turn_rad().abs());
    let (lo, hi) = path.curved_range();
    let axis_index = match path.axis {
        BendAxis::X => 1,
        BendAxis::Y => 0,
    };
    if hi > lo {
        let mut stations = Vec::with_capacity(steps + 1);
        for index in 0..=steps {
            let fraction = index as f64 / steps as f64;
            let station = lo + (hi - lo) * fraction;
            if station > CLIP_EPSILON_MM
                && station < length_mm - CLIP_EPSILON_MM
                && stations.last().is_none_or(|last: &f64| (station - *last).abs() > CLIP_EPSILON_MM)
            {
                stations.push(station);
            }
        }
        for station in stations {
            *mesh = clip_at_station(mesh, station, axis_index);
        }
    }
    bend_vertices(mesh, &path, thickness_mm);
    Ok(())
}

/// How many station steps one bend needs to keep the chord error under the tolerance.
fn station_count(radius_mm: f64, turn_rad: f64) -> usize {
    if !radius_mm.is_finite() || radius_mm <= 0.0 || !turn_rad.is_finite() || turn_rad <= 0.0 {
        return 1;
    }
    let step = (8.0 * CHORD_TOLERANCE_MM / radius_mm).sqrt().clamp(MIN_STEP_RAD, MAX_STEP_RAD);
    let wanted = (turn_rad / step).ceil();
    if !wanted.is_finite() || wanted < 1.0 {
        1
    } else if wanted >= MAX_BEND_STATIONS as f64 {
        MAX_BEND_STATIONS
    } else {
        wanted as usize
    }
}

/// The developed mid-surface path of one bent form in the `(u, z)` plane; `at(u)` answers the path
/// point and the tangent angle at developed station `u`.
struct BendPath {
    form: BentForm,
    shape: model::BendShape,
    length_mm: f64,
    axis: BendAxis,
    shift_mm: f64,
}

impl BendPath {
    fn new(form: BentForm, shape: model::BendShape, length_mm: f64) -> Self {
        Self { form, shape, length_mm, axis: shape.axis(), shift_mm: shape.shift_mm() }
    }

    /// The station range the arc occupies, in millimetres along the developed length.
    fn curved_range(&self) -> (f64, f64) {
        match self.form {
            BentForm::Wall { .. } => {
                let first = self.shape.first_run_mm();
                (first, first + self.shape.arc_length_mm())
            }
            BentForm::Arc { .. } => (0.0, self.length_mm),
        }
    }

    /// The path point `(u, z)` and the tangent angle `phi` at developed station `u`.
    fn at(&self, station_mm: f64) -> (DVec2, f64) {
        let x = station_mm.clamp(0.0, self.length_mm);
        match self.form {
            BentForm::Wall { .. } => {
                let first = self.shape.first_run_mm();
                let arc = self.shape.arc_length_mm();
                let radius = self.shape.radius_mm();
                let turn = self.shape.turn_rad();
                if x <= first {
                    (DVec2::new(x, 0.0), 0.0)
                } else if x <= first + arc {
                    let u = x - first;
                    let sign = turn.signum();
                    let phi = sign * u / radius;
                    let angle = u / radius;
                    (DVec2::new(first + radius * angle.sin(), sign * radius * (1.0 - angle.cos())), phi)
                } else {
                    let end_x = first + radius * turn.abs().sin();
                    let end_z = turn.signum() * radius * (1.0 - turn.abs().cos());
                    let rest = x - first - arc;
                    (DVec2::new(end_x + rest * turn.cos(), end_z + rest * turn.sin()), turn)
                }
            }
            BentForm::Arc { .. } => {
                let radius = self.shape.radius_mm();
                let turn = self.shape.turn_rad();
                let half = turn.abs() * 0.5;
                let sign = turn.signum();
                let offset = half - x / radius;
                let phi = sign * offset;
                (DVec2::new(radius * (half.sin() - offset.sin()), sign * radius * (offset.cos() - half.cos())), phi)
            }
        }
    }
}

/// Maps the clipped mesh's vertices and normals by the path, around the mid-thickness reference.
fn bend_vertices(mesh: &mut MeshData, path: &BendPath, thickness_mm: f64) {
    let half_thickness = thickness_mm * 0.5;
    let count = mesh.positions.len();
    let has_normals = mesh.normals.len() == count;
    let mut bent_positions = vec![[0.0_f32; 3]; count];
    for (index, slot) in bent_positions.iter_mut().enumerate() {
        let Some(position) = mesh.positions.get(index) else { continue };
        let x = f64::from(position[0]);
        let y = f64::from(position[1]);
        let z = f64::from(position[2]);
        let (u, v) = match path.axis {
            BendAxis::Y => (x, y),
            BendAxis::X => (y, x),
        };
        let (curve, phi) = path.at(u);
        let (sin, cos) = phi.sin_cos();
        let arm = z - half_thickness;
        let bent_u = curve.x - sin * arm;
        let bent_z = half_thickness + curve.y + cos * arm + path.shift_mm;
        let bent_v = v;
        *slot = match path.axis {
            BendAxis::Y => [bent_u as f32, bent_v as f32, bent_z as f32],
            BendAxis::X => [bent_v as f32, bent_u as f32, bent_z as f32],
        };
        if has_normals && let Some(normal) = mesh.normals.get_mut(index) {
            let nx = f64::from(normal[0]);
            let ny = f64::from(normal[1]);
            let nz = f64::from(normal[2]);
            *normal = match path.axis {
                BendAxis::Y => [(nx * cos - nz * sin) as f32, ny as f32, (nx * sin + nz * cos) as f32],
                BendAxis::X => [nx as f32, (ny * cos - nz * sin) as f32, (ny * sin + nz * cos) as f32],
            };
        }
    }
    mesh.positions = bent_positions;
}

/// A vertex while clipping: position and an optional normal, both in millimetres.
#[derive(Clone, Copy, Debug)]
struct ClipVertex {
    position: DVec3,
    normal: Option<DVec3>,
}

impl ClipVertex {
    fn lerp(self, other: Self, t: f64) -> Self {
        let position = self.position + (other.position - self.position) * t;
        let normal = match (self.normal, other.normal) {
            (Some(a), Some(b)) => Some(a + (b - a) * t),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        Self { position, normal }
    }
}

/// Reads the station coordinate `axis_index` (0 for X, 1 for Y) of a point.
const fn station_of(position: DVec3, axis_index: usize) -> f64 {
    if axis_index == 1 { position.y } else { position.x }
}

/// Splits every triangle that crosses `coordinate = plane` on the station axis into pieces on each
/// side, keeping positions and normals.
fn clip_at_station(mesh: &MeshData, plane: f64, axis_index: usize) -> MeshData {
    let mut builder = MeshBuilder::new(mesh.normals.len() == mesh.positions.len());
    let has_normals = !mesh.normals.is_empty();
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let Some(vertices) = triangle_vertices(mesh, triangle) else {
            continue;
        };
        let negative = vertices.iter().all(|vertex| station_of(vertex.position, axis_index) <= plane + CLIP_EPSILON_MM);
        let positive = vertices.iter().all(|vertex| station_of(vertex.position, axis_index) >= plane - CLIP_EPSILON_MM);
        if negative || positive {
            builder.push_triangle(vertices, has_normals);
            continue;
        }
        for keep_negative in [true, false] {
            let polygon = clip_polygon(&vertices, plane, keep_negative, axis_index);
            if polygon.len() < 3 {
                continue;
            }
            let first = polygon[0];
            for index in 1..polygon.len() - 1 {
                if let (Some(second), Some(third)) = (polygon.get(index), polygon.get(index + 1)) {
                    builder.push_triangle([first, *second, *third], has_normals);
                }
            }
        }
    }
    builder.finish()
}

fn triangle_vertices(mesh: &MeshData, triangle: &[u32; 3]) -> Option<[ClipVertex; 3]> {
    let mut vertices = [ClipVertex { position: DVec3::ZERO, normal: None }; 3];
    for (slot, index) in vertices.iter_mut().zip(triangle.iter()) {
        let position = mesh.positions.get(*index as usize)?;
        let normal = mesh
            .normals
            .get(*index as usize)
            .map(|normal| DVec3::new(f64::from(normal[0]), f64::from(normal[1]), f64::from(normal[2])));
        *slot = ClipVertex {
            position: DVec3::new(f64::from(position[0]), f64::from(position[1]), f64::from(position[2])),
            normal,
        };
    }
    Some(vertices)
}

/// Clips a convex polygon against `station <= plane` (or `station >= plane`) by Sutherland–Hodgman.
fn clip_polygon(vertices: &[ClipVertex; 3], plane: f64, keep_negative: bool, axis_index: usize) -> Vec<ClipVertex> {
    let inside = |vertex: &ClipVertex| {
        let distance = station_of(vertex.position, axis_index) - plane;
        if keep_negative { distance <= CLIP_EPSILON_MM } else { distance >= -CLIP_EPSILON_MM }
    };
    let mut out = Vec::with_capacity(4);
    for index in 0..vertices.len() {
        let current = vertices[index];
        let next = vertices[(index + 1) % vertices.len()];
        let current_in = inside(&current);
        let next_in = inside(&next);
        if current_in {
            out.push(current);
        }
        if current_in != next_in {
            let dc = station_of(current.position, axis_index) - plane;
            let dn = station_of(next.position, axis_index) - plane;
            let denominator = dc - dn;
            if denominator.abs() > 1.0e-15 {
                let t = (dc / denominator).clamp(0.0, 1.0);
                out.push(current.lerp(next, t));
            }
        }
    }
    out
}

/// Builds a clipped mesh with shared vertices keyed on position and normal so seams do not open.
struct MeshBuilder {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    indices: Vec<u32>,
    lookup: HashMap<([i64; 3], [i64; 3]), u32>,
    has_normals: bool,
}

impl MeshBuilder {
    fn new(has_normals: bool) -> Self {
        Self { positions: Vec::new(), normals: Vec::new(), indices: Vec::new(), lookup: HashMap::new(), has_normals }
    }

    fn push_triangle(&mut self, triangle: [ClipVertex; 3], _has_normals: bool) {
        for vertex in triangle {
            let index = self.vertex(vertex);
            self.indices.push(index);
        }
    }

    fn vertex(&mut self, vertex: ClipVertex) -> u32 {
        let position_key = quantize(vertex.position);
        let normal = vertex.normal.unwrap_or(DVec3::Z);
        let normal_key = quantize(normal);
        if let Some(index) = self.lookup.get(&(position_key, normal_key)) {
            return *index;
        }
        let index = self.positions.len() as u32;
        self.positions.push([vertex.position.x as f32, vertex.position.y as f32, vertex.position.z as f32]);
        if self.has_normals {
            self.normals.push([normal.x as f32, normal.y as f32, normal.z as f32]);
        }
        self.lookup.insert((position_key, normal_key), index);
        index
    }

    fn finish(self) -> MeshData {
        MeshData { positions: self.positions, normals: self.normals, indices: self.indices }
    }
}

fn quantize(value: DVec3) -> [i64; 3] {
    let channel = |component: f64| -> i64 {
        let scaled = component * KEY_QUANTUM_INV;
        if scaled.is_finite() { scaled.round() as i64 } else { 0 }
    };
    [channel(value.x), channel(value.y), channel(value.z)]
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use model::BentForm;
    use units::Degrees;
    use units::Length;

    fn mm(value: i64) -> Length {
        Length::from_millimetres(value).expect("a length")
    }

    /// A flat rectangular plate of `length_mm` by `width_mm` by `18` mm, two triangles a face.
    fn flat_plate(length_mm: f64, width_mm: f64, thickness_mm: f64) -> MeshData {
        let x = length_mm as f32;
        let y = width_mm as f32;
        let z = thickness_mm as f32;
        MeshData {
            positions: vec![
                [0.0, 0.0, 0.0],
                [x, 0.0, 0.0],
                [x, y, 0.0],
                [0.0, y, 0.0],
                [0.0, 0.0, z],
                [x, 0.0, z],
                [x, y, z],
                [0.0, y, z],
            ],
            normals: vec![[0.0, 0.0, 1.0]; 8],
            indices: vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7],
        }
    }

    fn wall_form() -> BentForm {
        BentForm::Wall {
            leg_a: mm(200),
            leg_b: mm(200),
            angle: Degrees::from_millidegrees(90_000),
            radius: mm(100),
            width: mm(100),
            symmetric: true,
            axis: BendAxis::Y,
            concave: false,
        }
    }

    #[test]
    fn a_flat_strip_deforms_onto_the_wall_arc() {
        let form = wall_form();
        let shape = form.shape().expect("a wall");
        let developed = form.developed_length().expect("developed");
        let thickness = mm(18);
        let mut mesh = flat_plate(developed.millimetres_f64(), 100.0, 18.0);
        deform_bent_mesh(&mut mesh, form, developed, thickness).expect("the wall fits");
        assert!(mesh.triangle_count() > 4, "stations split the flat faces");
        let half = thickness.millimetres_f64() * 0.5;
        let r = shape.radius_mm();
        let cx = shape.first_run_mm();
        let cz = half + r;
        let arc_vertices = mesh
            .positions
            .iter()
            .filter(|position| {
                let x = f64::from(position[0]);
                let z = f64::from(position[2]);
                let distance = ((x - cx).powi(2) + (z - cz).powi(2)).sqrt();
                distance >= r - half - 0.6 && distance <= r + half + 0.6
            })
            .count();
        assert!(arc_vertices >= 4, "vertices follow the arc: {arc_vertices}");
        let max_x = mesh.positions.iter().map(|p| f64::from(p[0])).fold(f64::NEG_INFINITY, f64::max);
        assert!((max_x - (cx + r + half)).abs() < 0.5, "the bend ends at the arc end: {max_x}");
        let max_z = mesh.positions.iter().map(|p| f64::from(p[2])).fold(f64::NEG_INFINITY, f64::max);
        let expected = half + r + shape.second_run_mm();
        assert!((max_z - expected).abs() < 0.5, "the second run climbs straight up: {max_z} vs {expected}");
        let min_z = mesh.positions.iter().map(|p| f64::from(p[2])).fold(f64::INFINITY, f64::min);
        assert!(min_z >= -0.01, "a positive bend stays above the base plane: {min_z}");
    }

    #[test]
    fn a_flat_strip_deforms_onto_the_arc_of_a_chord_and_sagitta() {
        let sagitta = mm(120);
        let chord = mm(1200);
        let form =
            BentForm::Arc { chord, sagitta, width: mm(400), shift: Length::ZERO, axis: BendAxis::Y, concave: false };
        let shape = form.shape().expect("fits");
        let developed = form.developed_length().expect("developed");
        let thickness = mm(18);
        let mut mesh = flat_plate(developed.millimetres_f64(), 400.0, 18.0);
        deform_bent_mesh(&mut mesh, form, developed, thickness).expect("the arc fits");
        let max_z = mesh.positions.iter().map(|p| f64::from(p[2])).fold(f64::NEG_INFINITY, f64::max);
        let expected = sagitta.millimetres_f64() + thickness.millimetres_f64();
        assert!((max_z - expected).abs() < 0.5, "the bulge reaches the sagitta: {max_z} vs {expected}");
        let min_x = mesh.positions.iter().map(|p| f64::from(p[0])).fold(f64::INFINITY, f64::min);
        let max_x = mesh.positions.iter().map(|p| f64::from(p[0])).fold(f64::NEG_INFINITY, f64::max);
        assert!(max_x - min_x > shape.chord_mm() - 1.0, "the chord survives the thickness: {}", max_x - min_x);
        assert!(max_x - min_x < shape.chord_mm() + thickness.millimetres_f64() + 1.0);
        assert!((max_x + min_x - shape.chord_mm()).abs() < 1.0, "the arc is centred on the chord");
    }

    #[test]
    fn a_bend_along_x_curves_the_y_direction() {
        let form = BentForm::Wall {
            leg_a: mm(200),
            leg_b: mm(200),
            angle: Degrees::from_millidegrees(90_000),
            radius: mm(100),
            width: mm(300),
            symmetric: true,
            axis: BendAxis::X,
            concave: false,
        };
        let developed = form.developed_length().expect("developed");
        let size = form.nominal_size().expect("size");
        assert_eq!(size.length(), mm(300), "width W runs along X when the bend axis is X");
        assert_eq!(size.width(), developed, "developed length runs along Y");
        let mut mesh = flat_plate(size.length().millimetres_f64(), size.width().millimetres_f64(), 18.0);
        deform_bent_mesh(&mut mesh, form, developed, mm(18)).expect("fits");
        let min_x = mesh.positions.iter().map(|p| f64::from(p[0])).fold(f64::INFINITY, f64::min);
        let max_x = mesh.positions.iter().map(|p| f64::from(p[0])).fold(f64::NEG_INFINITY, f64::max);
        assert!((max_x - min_x - 300.0).abs() < 0.5, "the width stays straight along X");
        let max_z = mesh.positions.iter().map(|p| f64::from(p[2])).fold(f64::NEG_INFINITY, f64::max);
        assert!(max_z > 250.0, "the slab curves out of plane along Y: {max_z}");
    }

    #[test]
    fn an_impossible_wall_is_refused_before_the_mesh_moves() {
        let form = BentForm::Wall {
            leg_a: mm(300),
            leg_b: mm(0),
            angle: Degrees::from_millidegrees(90_000),
            radius: mm(200),
            width: mm(100),
            symmetric: false,
            axis: BendAxis::Y,
            concave: false,
        };
        let mut mesh = flat_plate(400.0, 100.0, 18.0);
        let before = mesh.positions.clone();
        let error = deform_bent_mesh(&mut mesh, form, mm(400), mm(18)).expect_err("a zero leg is refused");
        assert!(error.to_string().contains("positive"), "{error}");
        assert_eq!(mesh.positions, before, "a refused deform leaves the mesh untouched");
    }
}
