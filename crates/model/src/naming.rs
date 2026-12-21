//! Readable names a node takes from what its geometry is (U182).
//!
//! An import or the name-by-geometry command names a node the source left unnamed from the shape
//! its own geometry states and the size that tells two of them apart — a panel, a board, a profile,
//! a frame, a cylinder, a sphere or a cone, or a mesh with its size. The pass never invents a brand
//! or an appliance: a word a file states for a node (a fridge, a tableware template) is kept because
//! the source named it, and this module only derives words from measurements.
//!
//! Changes when: the words a geometric shape is called, or the tolerance a mesh is fitted with,
//! changes.

use crate::{
    Constructive, Container, Contours, Geometry, Id, Mesh, Node, PanelNominalSize, Path, Primitive, PrimitiveShape,
    ProfileMember, Project,
};
use units::Length;

/// The millimetre spelling of `length`: the whole number when it is whole, up to two decimals
/// otherwise, with no trailing zeroes.
pub fn millimetres(length: Length) -> String {
    format_mm(length.micrometres() as f64 / 1_000.0)
}

/// One millimetre value as its shortest readable spelling, at most two decimals.
fn format_mm(value: f64) -> String {
    if !value.is_finite() {
        return "0".to_owned();
    }
    let rounded = (value * 100.0).round() / 100.0;
    if rounded.fract().abs() < 1e-9 {
        format!("{rounded:.0}")
    } else {
        let text = format!("{rounded:.2}");
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

/// `600 × 400 mm`.
pub fn size2(first: Length, second: Length) -> String {
    format!("{} × {} mm", millimetres(first), millimetres(second))
}

/// `600 × 400 × 18 mm`.
pub fn size3(first: Length, second: Length, third: Length) -> String {
    format!("{} × {} × {} mm", millimetres(first), millimetres(second), millimetres(third))
}

/// The name a panel takes from its nominal length, width and thickness.
pub fn panel(size: PanelNominalSize, thickness: Length) -> String {
    format!("Panel {}", size3(size.length(), size.width(), thickness))
}

/// The name an extruded profile takes from its ring's extent and height.
pub fn extruded(width: Length, depth: Length, height: Length) -> String {
    format!("Profile {}", size3(width, depth, height))
}

/// The name an open guide line takes from its length; `from` and `to` are in millimetres.
pub fn guide(from: [f64; 3], to: [f64; 3]) -> String {
    let deltas = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let length = deltas.iter().map(|delta| delta * delta).sum::<f64>().sqrt();
    if length.is_finite() { format!("Profile {} mm", format_mm(length)) } else { "Profile".to_owned() }
}

/// The diameter of a sphere or a circle as a `Length`.
pub fn diameter(radius: Length) -> Length {
    Length::from_micrometres(radius.micrometres().saturating_mul(2))
}

/// The name a parametric primitive takes: its shape and numbers.
pub fn primitive(primitive: &Primitive) -> String {
    match primitive.base() {
        PrimitiveShape::Sphere(sphere) => format!("Sphere Ø{} mm", millimetres(diameter(sphere.radius()))),
        PrimitiveShape::Cone(cone) => {
            format!("Cone Ø{} × {} mm", millimetres(diameter(cone.base_radius())), millimetres(cone.height()))
        }
    }
}

/// The name a profile member takes: its section size and its developed length.
pub fn profile_member(member: &ProfileMember) -> String {
    let (min, max) = member.section().bounds_micrometres();
    let width = Length::from_micrometres(max[0].saturating_sub(min[0]));
    let height = Length::from_micrometres(max[1].saturating_sub(min[1]));
    format!("Profile {}", size3(width, height, member.developed_length()))
}

/// The name a baked mesh takes: the shape its surface is when it is a shape the editor draws,
/// otherwise a mesh with its own bounding size.
pub fn mesh(mesh: &Mesh) -> String {
    let (min, max) = mesh.bounds_micrometres();
    let sides = [0usize, 1, 2].map(|axis| Length::from_micrometres(max[axis].saturating_sub(min[axis])));
    if let Some(name) = box_shape(mesh, min, max, sides) {
        return name;
    }
    if let Some(name) = round_shape(mesh, min, max, sides) {
        return name;
    }
    format!("Mesh {}", size3(sides[0], sides[1], sides[2]))
}

/// A mesh whose every vertex is one of the eight corners of its own box is a board.
fn box_shape(mesh: &Mesh, min: [i64; 3], max: [i64; 3], sides: [Length; 3]) -> Option<String> {
    if sides.iter().any(|side| !side.is_positive()) {
        return None;
    }
    let mut corners = std::collections::BTreeSet::new();
    for position in mesh.positions() {
        let mut corner = [0i64; 3];
        for axis in 0..3 {
            let value = position.get(axis)?.micrometres();
            if value != min[axis] && value != max[axis] {
                return None;
            }
            corner[axis] = value;
        }
        if corners.insert(corner) && corners.len() > 8 {
            return None;
        }
    }
    (corners.len() == 8).then(|| format!("Board {}", size3(sides[0], sides[1], sides[2])))
}

/// The tolerance, in micrometres, a vertex may stand off a circle of `radius_mm`: a rounded corner
/// moves up to a micrometre and a tessellated circle is inscribed by a small share of its radius.
fn circle_tolerance(radius_mm: f64) -> f64 {
    2.0 + radius_mm.abs() * 0.01
}

/// A mesh that fits a ball, a cylinder or a cone around one of its axes, as the word for it.
fn round_shape(mesh: &Mesh, min: [i64; 3], max: [i64; 3], sides: [Length; 3]) -> Option<String> {
    // A ball: all three sides the same and every vertex at the radius from the box centre.
    if sides[0].is_positive() && sides[0] == sides[1] && sides[1] == sides[2] {
        let centre = [0usize, 1, 2].map(|axis| (min[axis] + max[axis]) as f64 / 2_000.0);
        let radius = sides[0].millimetres_f64() / 2.0;
        let tolerance = circle_tolerance(radius);
        let on_sphere = mesh.positions().iter().all(|position| {
            let squared: f64 = (0..3)
                .map(|axis| {
                    let delta = position.get(axis).map_or(f64::NAN, |value| value.millimetres_f64()) - centre[axis];
                    delta * delta
                })
                .sum();
            squared >= 0.0 && ((squared.sqrt() - radius).abs() <= tolerance)
        });
        if on_sphere {
            return Some(format!("Sphere Ø{} mm", millimetres(sides[0])));
        }
    }
    // A cylinder or a cone: two equal extents around one axis, every vertex on one of the two caps
    // and each cap's vertices at one radius from the axis.
    for axis in 0..3 {
        let first = (axis + 1) % 3;
        let second = (axis + 2) % 3;
        let diameter = sides[first];
        let height = sides[axis];
        if !diameter.is_positive() || !height.is_positive() {
            continue;
        }
        let span = diameter.micrometres() - sides[second].micrometres();
        if span.abs() > 2 + diameter.micrometres() / 100 {
            continue;
        }
        let centre_first = (min[first] + max[first]) as f64 / 2_000.0;
        let centre_second = (min[second] + max[second]) as f64 / 2_000.0;
        let mut radii: [Vec<f64>; 2] = [Vec::new(), Vec::new()];
        let mut on_caps = true;
        for position in mesh.positions() {
            let along = position.get(axis).map_or(i64::MAX, |value| value.micrometres());
            let cap = if along.abs_diff(min[axis]) <= 1 {
                0
            } else if along.abs_diff(max[axis]) <= 1 {
                1
            } else {
                on_caps = false;
                break;
            };
            let delta_first = position.get(first).map_or(f64::NAN, |value| value.millimetres_f64()) - centre_first;
            let delta_second = position.get(second).map_or(f64::NAN, |value| value.millimetres_f64()) - centre_second;
            let radius = (delta_first * delta_first + delta_second * delta_second).sqrt();
            if !radius.is_finite() {
                on_caps = false;
                break;
            }
            radii[cap].push(radius);
        }
        if !on_caps || radii[0].is_empty() || radii[1].is_empty() {
            continue;
        }
        let mut means = [0.0f64; 2];
        let mut circular = true;
        for (cap, group) in radii.iter().enumerate() {
            let mean = group.iter().sum::<f64>() / group.len() as f64;
            means[cap] = mean;
            let tolerance = circle_tolerance(mean);
            // A cap is a circle of at least three vertices, or a cone's apex standing on the axis;
            // one vertex off the axis is a corner of some other shape, not a cap.
            if group.iter().any(|radius| (radius - mean).abs() > tolerance) || (group.len() < 3 && mean > tolerance) {
                circular = false;
                break;
            }
        }
        if !circular {
            continue;
        }
        let tolerance = circle_tolerance(means[0].max(means[1]));
        if (means[0] - means[1]).abs() <= tolerance {
            let round = Length::from_micrometres(((means[0] + means[1]) * 1_000.0).round() as i64);
            return Some(format!("Cylinder Ø{} × {} mm", millimetres(round), millimetres(height)));
        }
        let base = means[0].max(means[1]);
        let base = Length::from_micrometres((base * 2_000.0).round() as i64);
        return Some(format!("Cone Ø{} × {} mm", millimetres(base), millimetres(height)));
    }
    None
}

/// The name an open or closed path takes: a profile when open, a frame when closed.
pub fn path(path: &Path) -> String {
    let (min, max) = path.bounds_micrometres();
    let width = Length::from_micrometres(max[0].saturating_sub(min[0]));
    let depth = Length::from_micrometres(max[1].saturating_sub(min[1]));
    let word = if path.is_closed() { "Frame" } else { "Profile" };
    if depth.is_positive() {
        format!("{word} {}", size2(width, depth))
    } else {
        format!("{word} {} mm", millimetres(width))
    }
}

/// The name a contour set takes: a frame with the bounds of every ring.
pub fn contours(contours: &Contours) -> String {
    let (min, max) = contours.bounds_micrometres();
    let width = Length::from_micrometres(max[0].saturating_sub(min[0]));
    let depth = Length::from_micrometres(max[1].saturating_sub(min[1]));
    if depth.is_positive() {
        format!("Frame {}", size2(width, depth))
    } else {
        format!("Frame {} mm", millimetres(width))
    }
}

/// The name a constructive body takes: its profile's extent and height, or a sweep's length.
pub fn constructive(constructive: &Constructive) -> String {
    if let Some(sweep) = constructive.sweep_feature() {
        let length = geom::sweep::sweep_frames(
            &sweep.geom_stations(),
            sweep.orientation().radians_f64(),
            None,
            sweep.geom_ends(),
        )
        .ok()
        .and_then(|frames| frames.last().map(|frame| frame.station));
        return match length {
            Some(length) => {
                let length = Length::from_micrometres((length * 1_000.0).round() as i64);
                format!("Sweep {} mm", millimetres(length))
            }
            None => "Sweep".to_owned(),
        };
    }
    let (min, max) = constructive.path().bounds_micrometres();
    let width = Length::from_micrometres(max[0].saturating_sub(min[0]));
    let depth = Length::from_micrometres(max[1].saturating_sub(min[1]));
    match constructive.height() {
        Some(height) if height.is_positive() => extruded(width, depth, height),
        _ => format!("Profile {}", size2(width, depth)),
    }
}

/// The name a container takes when it has no geometry of its own.
pub fn container(container: &Container) -> String {
    if container.is_product() {
        "Product".to_owned()
    } else if container.is_component() {
        "Component".to_owned()
    } else {
        "Group".to_owned()
    }
}

/// Whether a name the source states reads as a machine tag rather than a name (I8).
///
/// A tag has no letter at all (`81_1`, `214`), or it is one of the placeholders an older import
/// wrote (`Part 12`, `Group 3`, `Imported model`). A word the shop wrote — a part, a supplier, a
/// brand, a size with a letter in it — is never machine-like and is left to the caller's geometry
/// check.
pub fn machine_like(name: &str) -> bool {
    let text = name.trim();
    if text.is_empty() {
        return true;
    }
    if !text.chars().any(char::is_alphabetic) {
        return true;
    }
    let numbered = |prefix: &str| {
        text.strip_prefix(prefix)
            .map(str::trim)
            .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|character| character.is_ascii_digit()))
    };
    numbered("Part ") || numbered("Group ") || text == "Imported model"
}

/// The word spelling of one count of something, e.g. `1 panel` or `5 panels`.
fn count_of(count: usize, one: &str, many: &str) -> Option<String> {
    (count > 0).then(|| format!("{count} {}", if count == 1 { one } else { many }))
}

/// The counts of what a container holds, written as geometry words, or `None` when it is empty.
fn contents(panels: usize, parts: usize, drillings: usize, guides: usize) -> Option<String> {
    let mut words: Vec<String> = Vec::new();
    for (count, one, many) in [
        (panels, "panel", "panels"),
        (parts, "part", "parts"),
        (drillings, "drilling", "drillings"),
        (guides, "guide", "guides"),
    ] {
        if let Some(text) = count_of(count, one, many) {
            words.push(text);
        }
    }
    (!words.is_empty()).then(|| words.join(", "))
}

/// The name a group takes from the geometry below it, when the source named it nothing usable (I8).
///
/// It summarizes what the group holds instead of copying the file's own name: `Group · 1 panel`,
/// `Group · 12 panels, 90 parts`. An empty group is just `Group`.
pub fn group(panels: usize, parts: usize, drillings: usize, guides: usize) -> String {
    match contents(panels, parts, drillings, guides) {
        Some(words) => format!("Group · {words}"),
        None => "Group".to_owned(),
    }
}

/// The name a product takes from the geometry below it, when its source name contradicts it (I8).
///
/// The word is `Product`, as [`container`] names a product, followed by the same counts [`group`]
/// prints.
pub fn product(panels: usize, parts: usize, drillings: usize, guides: usize) -> String {
    match contents(panels, parts, drillings, guides) {
        Some(words) => format!("Product · {words}"),
        None => "Product".to_owned(),
    }
}

/// The name `id` takes from what its geometry is, for the name-by-geometry command (U182).
///
/// A panel is its nominal size and thickness, an object the shape its payload states with its
/// numbers, a container its role, a camera, a light, an instance or a drilling its own kind. The
/// words never name a brand or an appliance: those come from the source's own name, which a node
/// already carries when the file stated one.
pub fn of_node(project: &Project, id: Id) -> String {
    match project.node(id) {
        Some(Node::Panel(panel_node)) => panel(panel_node.nominal_size(), panel_node.last_known_thickness()),
        Some(Node::BentPanel(panel_node)) => panel(panel_node.nominal_size(), panel_node.last_known_thickness()),
        Some(Node::Object(object)) => match object.geometry() {
            Geometry::Mesh(asset) => mesh(asset.as_mesh()),
            Geometry::Constructive(body) => constructive(body),
            Geometry::Primitive(shape) => primitive(shape),
            Geometry::Path(drawn) => path(drawn),
            Geometry::Contours(rings) => contours(rings),
            Geometry::Profile(member) => profile_member(member),
        },
        Some(Node::Container(container_node)) => container(container_node),
        Some(Node::Camera(_)) => "Camera".to_owned(),
        Some(Node::Light(_)) => "Light".to_owned(),
        Some(Node::Instance(_)) => "Instance".to_owned(),
        Some(Node::Drilling(_)) => "Drilling".to_owned(),
        None => "Node".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn mm(value: i64) -> Length {
        Length::from_millimetres(value).expect("a length")
    }

    #[test]
    fn a_millimetre_is_whole_when_it_is_whole_and_short_otherwise() {
        assert_eq!(millimetres(mm(600)), "600");
        assert_eq!(millimetres(Length::from_micrometres(18_500)), "18.5");
        assert_eq!(millimetres(Length::from_micrometres(12_250)), "12.25");
        assert_eq!(millimetres(Length::ZERO), "0");
        assert_eq!(size3(mm(600), mm(400), mm(18)), "600 × 400 × 18 mm");
    }

    #[test]
    fn a_panel_and_an_extrusion_name_their_shape_and_size() {
        let size = PanelNominalSize::new(mm(600), mm(400)).expect("a size");
        assert_eq!(panel(size, mm(18)), "Panel 600 × 400 × 18 mm");
        assert_eq!(extruded(mm(600), mm(400), mm(18)), "Profile 600 × 400 × 18 mm");
        assert_eq!(guide([0.0; 3], [300.0, 400.0, 0.0]), "Profile 500 mm");
    }

    #[test]
    fn a_machine_tag_is_not_a_name_and_a_group_summarizes_what_it_holds() {
        for tag in ["81_1", "214", "Part 12", "Group 3", "Imported model", "  "] {
            assert!(machine_like(tag), "`{tag}` is a machine tag");
        }
        for name in ["Полка", "фсГл", "Стол открытый угловой", "Hettich Rastex 15", "Изделие № 1"]
        {
            assert!(!machine_like(name), "`{name}` is a name");
        }
        assert_eq!(group(1, 0, 0, 0), "Group · 1 panel");
        assert_eq!(group(12, 90, 2, 3), "Group · 12 panels, 90 parts, 2 drillings, 3 guides");
        assert_eq!(group(0, 0, 0, 0), "Group");
        assert_eq!(product(2, 1, 0, 0), "Product · 2 panels, 1 part");
        assert_eq!(product(0, 0, 0, 0), "Product");
    }

    #[test]
    fn a_mesh_names_the_shape_it_fits_or_its_own_size() {
        let cube = crate::testing::cube_mesh(mm(100));
        assert_eq!(mesh(&cube), "Board 100 × 100 × 100 mm");
        // A tetrahedron inside its box is no box: it keeps the mesh word with its size.
        let positions =
            vec![[mm(0), mm(0), mm(0)], [mm(100), mm(0), mm(0)], [mm(0), mm(100), mm(0)], [mm(0), mm(0), mm(100)]];
        let tetra =
            Mesh::new(positions, vec![vec![0, 2, 1], vec![0, 1, 3], vec![1, 2, 3], vec![0, 3, 2]]).expect("a mesh");
        assert_eq!(mesh(&tetra), "Mesh 100 × 100 × 100 mm");
    }
}
