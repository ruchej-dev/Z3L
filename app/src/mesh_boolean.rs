//! The geometry kernel service a session cuts a baked body with.
//!
//! A boolean against a mesh cannot be stored as a parameter: the mesh has no feature history, so the
//! operation is applied once and the result becomes the body (W2, ADR 0266). Applying it needs the
//! geometry kernel, which is a stateful engine and not a value a document can carry — so the engine
//! crate asks a service for the work, and this is the composition root that installs the real one,
//! exactly as it installs the contact adapter.
//!
//! The service owns one kernel for the window and takes it under a lock: a command, a preview and an
//! agent's call all come through here, and `truck` is not re-entrant. A poisoned lock is reported as
//! a refusal rather than a panic — the rule of §4.4 holds at the last door too.

use std::sync::{Arc, Mutex, PoisonError};

use model::{Boolean, Mesh};
use param::{MeshBoolean, ParamError};

/// The kernel service every session of this shell cuts a baked body with.
///
/// One kernel for the window: a body is built, cut and tessellated inside one call and the kernel is
/// cleared before the call returns, so no solid outlives the operation.
pub struct TruckService {
    kernel: Mutex<kernel_truck::TruckKernel>,
}

impl std::fmt::Debug for TruckService {
    /// The kernel holds no name of its own, so the service prints what it is and not what it holds.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("TruckService")
    }
}

impl Default for TruckService {
    fn default() -> Self {
        Self::new()
    }
}

impl TruckService {
    /// A service with an empty kernel.
    pub fn new() -> Self {
        Self { kernel: Mutex::new(kernel_truck::TruckKernel::new()) }
    }
}

impl MeshBoolean for TruckService {
    fn boolean(&self, base: &Mesh, boolean: &Boolean) -> Result<Mesh, ParamError> {
        let mut kernel = match self.kernel.lock() {
            Ok(kernel) => kernel,
            Err(poisoned) => PoisonError::into_inner(poisoned),
        };
        param::boolean_mesh(&mut *kernel, base, boolean)
    }
}

/// The kernel service a session of this shell is built with.
pub fn mesh_boolean_engine() -> Arc<dyn MeshBoolean> {
    Arc::new(TruckService::new())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use units::Length;

    use super::*;

    /// A baked cube of `size` micrometres at the origin.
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

    #[test]
    fn the_installed_service_cuts_a_baked_body_and_leaves_no_solid_behind() {
        let service = TruckService::new();
        let base = cube(20_000);
        let path = model::Path::rectangle(
            [Length::ZERO, Length::ZERO],
            [Length::from_micrometres(10_000), Length::from_micrometres(10_000)],
        )
        .expect("a square");
        let body = model::Constructive::extrude(path, Length::from_micrometres(40_000)).expect("an extrusion");
        let at = model::Placement::IDENTITY
            .with_translation(Length::from_micrometres(5_000), Length::from_micrometres(5_000), Length::ZERO)
            .expect("a placement");
        let tool = model::BooleanTool::new("cutter", model::ToolBody::Constructive(body), at).expect("a tool");
        let cut = service.boolean(&base, &Boolean::new(model::BooleanOp::Difference, tool)).expect("the cut builds");
        assert!(
            cut.faces().len() > base.faces().len(),
            "the cut adds faces: {} of {}",
            cut.faces().len(),
            base.faces().len()
        );
        // The kernel is empty again: one operation leaves no solid behind for the next one.
        let kernel = service.kernel.lock().expect("no thread panicked holding the lock");
        assert_eq!(kernel.body_count(), 0);
    }

    #[test]
    fn an_open_body_is_refused_in_words_and_not_answered_with_nothing() {
        let service = TruckService::new();
        let corner = |x: i64, y: i64| [Length::from_micrometres(x), Length::from_micrometres(y), Length::ZERO];
        let sheet = Mesh::new(
            vec![corner(5_000, 5_000), corner(0, 0), corner(10_000, 0), corner(10_000, 10_000), corner(0, 10_000)],
            vec![vec![0, 1, 2], vec![0, 2, 3], vec![0, 3, 4], vec![0, 4, 1]],
        )
        .expect("a sheet");
        let path = model::Path::rectangle(
            [Length::ZERO, Length::ZERO],
            [Length::from_micrometres(5_000), Length::from_micrometres(5_000)],
        )
        .expect("a square");
        let body = model::Constructive::extrude(path, Length::from_micrometres(20_000)).expect("an extrusion");
        let tool = model::BooleanTool::new("cutter", model::ToolBody::Constructive(body), model::Placement::IDENTITY)
            .expect("a tool");
        let refusal = service
            .boolean(&sheet, &Boolean::new(model::BooleanOp::Difference, tool))
            .expect_err("a sheet is not a solid");
        assert!(refusal.to_string().contains("open"), "{refusal}");
    }
}
