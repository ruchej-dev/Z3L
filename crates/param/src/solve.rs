//! The geometry kernel a command or a preview borrows, and the one operation it answers.
//!
//! A body that no parameter describes — a baked mesh, an imported supplier's part — has no feature
//! history to append a step to: a boolean against it is applied once and the result *is* the body.
//! Applying it needs the geometry kernel, and the kernel is a stateful engine the shell owns, not a
//! value a document can carry. So the work is asked of a service the session holds beside its
//! contact adapter: the shell installs the engine-backed one, a session that never had it refuses in
//! words, and the command, the preview and a client all go through the same door (ADR 0266).
//!
//! Nothing here talks to a third-party kernel: the plan is built by [`boolean_plan`] and evaluated
//! through the [`SolidKernel`] port, so this module knows only our own types.

use geom::{Frame, MeshData};
use kernel::{KernelError, SolidKernel, TessOptions};
use model::{Boolean, Mesh};
use units::Length;

use crate::solid::{PlanBuilder, SolidPlan};
use crate::{ParamError, constructive, primitive};

/// The chordal deviation a boolean's result is stored at, in millimetres.
///
/// Ten micrometres: a result laid into the document is geometry a person keeps, so it follows a bore
/// far more closely than the frame needs — the frame's deflection is a display choice, and a body
/// stored from it would carry the display's error into every later boolean.
pub const RESULT_DEFLECTION_MM: f64 = 0.01;

/// Micrometres in one millimetre, the boundary factor of the geometry layer.
const MICROMETRES_PER_MILLIMETRE: f64 = 1_000.0;

/// The geometry kernel a caller can borrow for one operation.
///
/// The same shape as the contact adapter: a service the session owns, installed once by the shell,
/// and refused in words by a session that never had one. It is `Send + Sync` and answers through
/// `&self`, because one session is read by a command, a frame and an agent's call.
pub trait MeshBoolean: std::fmt::Debug + Send + Sync {
    /// Applies one boolean step to a baked body and answers the body that results.
    ///
    /// The base is in the target's own frame and the step's tool carries its own placement in that
    /// same frame, so the answer is in the target's frame and the caller stores it as it stands.
    fn boolean(&self, base: &Mesh, boolean: &Boolean) -> Result<Mesh, ParamError>;
}

/// The service of a session that never had a kernel installed.
///
/// It refuses in a sentence rather than answering an empty body: a mesh that a boolean silently
/// turned into nothing is worse than a rule that says why nothing was done (ADR 0266).
#[derive(Clone, Copy, Debug, Default)]
pub struct NoMeshBoolean;

impl MeshBoolean for NoMeshBoolean {
    fn boolean(&self, _base: &Mesh, _boolean: &Boolean) -> Result<Mesh, ParamError> {
        Err(ParamError::Kernel(KernelError::Unsupported(
            "no geometry kernel is installed in this session, so a baked body cannot be cut",
        )))
    }
}

/// The plan that applies one boolean step to a baked body.
///
/// The base is a mesh body in the target's own frame; the step's tool is compiled where the step
/// stored it, exactly as a drawn body's own history places it. Both callers — the command that
/// stores the result and the preview that draws it — build this same plan, so what a person sees
/// before the ✓ is what the ✓ writes.
pub fn boolean_plan(base: &Mesh, boolean: &Boolean) -> Result<SolidPlan, ParamError> {
    let body = primitive::mesh_body(base, Frame::WORLD, 0.0)?;
    let tool = constructive::compile_tool(boolean.tool(), Frame::WORLD, 0)?;
    Ok(PlanBuilder::new().mesh(body)?.boolean(constructive::operation(boolean), tool).build()?)
}

/// Applies one boolean step to a baked body through `kernel`.
///
/// The kernel is left clean: every body the evaluation built is dropped before the answer returns,
/// so a caller that keeps one kernel for a session does not accumulate a solid per operation.
pub fn boolean_mesh(kernel: &mut dyn SolidKernel, base: &Mesh, boolean: &Boolean) -> Result<Mesh, ParamError> {
    let plan = boolean_plan(base, boolean)?;
    let handle = crate::solid::evaluate(&plan, kernel)?;
    let options = TessOptions::new(RESULT_DEFLECTION_MM)?;
    let data = kernel.tessellate(handle, &options);
    kernel.clear();
    mesh_from_data(&data?)
}

/// Turns a tessellated body into the document's own mesh.
///
/// The kernel works in millimetres as `f32`; the document stores whole micrometres, so the
/// conversion happens here, once, at the boundary — exactly as a reader's vertex does.
pub fn mesh_from_data(data: &MeshData) -> Result<Mesh, ParamError> {
    let mut positions = Vec::with_capacity(data.positions.len());
    for point in &data.positions {
        positions.push([
            micrometres(f64::from(point[0]))?,
            micrometres(f64::from(point[1]))?,
            micrometres(f64::from(point[2]))?,
        ]);
    }
    let mut faces = Vec::with_capacity(data.indices.len() / 3);
    for triangle in data.indices.as_chunks::<3>().0 {
        faces.push(vec![triangle[0], triangle[1], triangle[2]]);
    }
    // The kernel triangulates every face on its own, so a shared corner is spelled once per face.
    // The document stores a shell, which is what makes the result a body another boolean can cut.
    Mesh::new(positions, faces).and_then(Mesh::welded).map_err(ParamError::Mesh)
}

/// Converts a millimetre coordinate to a whole document length.
fn micrometres(value_mm: f64) -> Result<Length, ParamError> {
    let value = (value_mm * MICROMETRES_PER_MILLIMETRE).round();
    if !value.is_finite() || !(i64::MIN as f64..=i64::MAX as f64).contains(&value) {
        return Err(ParamError::Kernel(KernelError::InvalidInput(
            "a tessellated point lies outside the document range".into(),
        )));
    }
    Ok(Length::from_micrometres(value as i64))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use geom::DVec3;
    use kernel::SolidKernel;
    use kernel_truck::TruckKernel;

    use super::*;

    /// A baked cube of `size` micrometres at the origin, as the document stores it.
    fn cube(size: i64) -> Mesh {
        let corners = [
            [0, 0, 0],
            [size, 0, 0],
            [size, size, 0],
            [0, size, 0],
            [0, 0, size],
            [size, 0, size],
            [size, size, size],
            [0, size, size],
        ];
        let positions = corners
            .iter()
            .map(|[x, y, z]| [Length::from_micrometres(*x), Length::from_micrometres(*y), Length::from_micrometres(*z)])
            .collect();
        // Every face is wound counter-clockwise seen from outside the cube.
        let faces = vec![
            vec![0, 2, 1],
            vec![0, 3, 2],
            vec![4, 5, 6],
            vec![4, 6, 7],
            vec![0, 1, 5],
            vec![0, 5, 4],
            vec![1, 2, 6],
            vec![1, 6, 5],
            vec![2, 3, 7],
            vec![2, 7, 6],
            vec![3, 0, 4],
            vec![3, 4, 7],
        ];
        Mesh::new(positions, faces).expect("a cube")
    }

    /// A drawn square body `size` millimetres wide and `height` tall, frozen as a cutter standing at
    /// `(x, y)` millimetres: a cutter flush with the target's own faces is the case the kernel
    /// answers with nothing, so a test about cutting stands it inside the body.
    fn cutter(size_mm: i64, height_mm: i64, x_mm: i64, y_mm: i64) -> Boolean {
        let size = Length::from_micrometres(size_mm * 1_000);
        let path = model::Path::rectangle([Length::ZERO, Length::ZERO], [size, size]).expect("a square path");
        let body =
            model::Constructive::extrude(path, Length::from_micrometres(height_mm * 1_000)).expect("an extrusion");
        let at = model::Placement::IDENTITY
            .with_translation(
                Length::from_micrometres(x_mm * 1_000),
                Length::from_micrometres(y_mm * 1_000),
                Length::ZERO,
            )
            .expect("a placement");
        let tool = model::BooleanTool::new("cutter", model::ToolBody::Constructive(body), at).expect("a tool");
        Boolean::new(model::BooleanOp::Difference, tool)
    }

    #[test]
    fn a_mesh_target_loses_the_material_its_cutter_covers() {
        let base = cube(20_000);
        let mut kernel = TruckKernel::new();
        let cut = boolean_mesh(&mut kernel, &base, &cutter(10, 40, 5, 5)).expect("the cut builds");
        assert_eq!(kernel.body_count(), 0, "the service leaves no solid behind");
        // A 20 mm cube cut by a 10 mm square that runs through it keeps three quarters of its volume.
        let volume = volume_of(&cut);
        assert!((volume - 6_000.0).abs() < 60.0, "three quarters of the cube is left, measured {volume}");
    }

    #[test]
    fn a_closed_mesh_that_is_open_is_refused_before_the_kernel_sees_it() {
        // A sheet of four triangles: a surface, not the closed shell that bounds a volume.
        let corner = |x: i64, y: i64| [Length::from_micrometres(x), Length::from_micrometres(y), Length::ZERO];
        let open = Mesh::new(
            vec![corner(5_000, 5_000), corner(0, 0), corner(10_000, 0), corner(10_000, 10_000), corner(0, 10_000)],
            vec![vec![0, 1, 2], vec![0, 2, 3], vec![0, 3, 4], vec![0, 4, 1]],
        )
        .expect("a sheet");
        let refusal = boolean_plan(&open, &cutter(5, 5, 1, 1)).expect_err("a sheet is not a body");
        assert!(refusal.to_string().contains("open"), "{refusal}");
    }

    #[test]
    fn a_session_without_a_kernel_refuses_in_a_sentence() {
        let refusal = NoMeshBoolean.boolean(&cube(10_000), &cutter(5, 5, 1, 1)).expect_err("no kernel");
        assert!(refusal.to_string().contains("no geometry kernel"), "{refusal}");
    }

    /// The volume of a document mesh, measured by the kernel that stores it.
    fn volume_of(mesh: &Mesh) -> f64 {
        let positions = mesh
            .positions()
            .iter()
            .map(|point| DVec3::new(point[0].millimetres_f64(), point[1].millimetres_f64(), point[2].millimetres_f64()))
            .collect();
        let triangles = mesh.faces().iter().map(|face| [face[0], face[1], face[2]]).collect();
        let body = kernel::MeshBody::new(positions, triangles).expect("a closed body");
        let mut kernel = TruckKernel::new();
        let handle = kernel.mesh(&body).expect("the kernel takes the body");
        kernel.measure(handle).expect("measured").volume
    }
}
