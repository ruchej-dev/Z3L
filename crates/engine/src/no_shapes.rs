//! The shape provider of a session that never had one installed.
//!
//! It builds no panel or constructive surface, so the model falls back to the world box it has always
//! measured (H4, ADR 0363). The shell replaces it once, exactly as it installs the contact adapter and
//! the kernel service.
use std::sync::Arc;

use geom::Shape;
use model::{Constructive, Panel, ShapeProvider};

/// The shape provider a session starts with when the shell installed none.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoShapes;

impl ShapeProvider for NoShapes {
    fn handle(&self) -> Arc<dyn ShapeProvider> {
        Arc::new(NoShapes)
    }

    fn panel_shape(&self, _panel: &Panel) -> Option<Shape> {
        None
    }

    fn constructive_shape(&self, _constructive: &Constructive) -> Option<Shape> {
        None
    }
}
