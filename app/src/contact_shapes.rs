//! The geometry kernel service that measures a panel or constructive body by its real surface.
//!
//! The document model names a [`ShapeProvider`] and never reaches the kernel itself, exactly as it
//! names the contact adapter and the kernel cut service: `mesh::panel_shape` and
//! `mesh::constructive_shape` compile the body's own parameters and tessellate it through the one
//! kernel the window owns under a lock. A poisoned lock falls back to the world-box reading rather
//! than a panic.

use std::sync::{Arc, Mutex, PoisonError};

use geom::Shape;
use model::{Constructive, ItemId, Panel, ShapeProvider};
use units::Length;

/// The shape provider every session of this shell measures a panel or constructive body with.
#[derive(Clone)]
pub struct TruckShapes {
    kernel: Arc<Mutex<kernel_truck::TruckKernel>>,
}

impl std::fmt::Debug for TruckShapes {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("TruckShapes")
    }
}

impl Default for TruckShapes {
    fn default() -> Self {
        Self::new()
    }
}

impl TruckShapes {
    /// A provider with an empty kernel.
    pub fn new() -> Self {
        Self { kernel: Arc::new(Mutex::new(kernel_truck::TruckKernel::new())) }
    }
}

impl ShapeProvider for TruckShapes {
    fn handle(&self) -> Arc<dyn ShapeProvider> {
        Arc::new(self.clone())
    }

    fn panel_shape(&self, panel: &Panel) -> Option<Shape> {
        self.panel_shape_with(panel, &|_| None)
    }

    fn panel_shape_with(&self, panel: &Panel, cutters: &dyn Fn(ItemId) -> Option<Length>) -> Option<Shape> {
        let mut kernel = match self.kernel.lock() {
            Ok(kernel) => kernel,
            Err(poisoned) => PoisonError::into_inner(poisoned),
        };
        mesh::panel_shape_with(panel, &mut *kernel, cutters)
    }

    fn constructive_shape(&self, constructive: &Constructive) -> Option<Shape> {
        let mut kernel = match self.kernel.lock() {
            Ok(kernel) => kernel,
            Err(poisoned) => PoisonError::into_inner(poisoned),
        };
        mesh::constructive_shape(constructive, &mut *kernel)
    }
}

/// The shape provider a session of this shell is built with.
pub fn contact_shapes_engine() -> Arc<dyn ShapeProvider> {
    Arc::new(TruckShapes::new())
}
