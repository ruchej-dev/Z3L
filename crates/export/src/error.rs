//! Why an order package could not be built or written.
//!
//! Every failure is a value the command line can print: a document whose geometry does not resolve,
//! a placement that is not a rigid transform, a table whose record does not match its columns, or
//! the operating system refusing a file. The exporter never panics and never writes half a table.

use std::path::PathBuf;

use model::{ContourSegmentError, PanelContourError, PanelGeometryError, PlacementError};
use thiserror::Error;

/// Why an order package could not be built or written.
#[derive(Debug, Error)]
pub enum ExportError {
    /// A mechanism record's rule did not resolve its parts.
    #[error("mechanism: {0}")]
    Mechanism(#[from] catalog::CatalogError),
    /// The panel's nominal outline does not resolve to a ring.
    #[error("panel outline: {0}")]
    Contour(#[from] PanelContourError),
    /// A contour segment cannot be read back as a point or a curve.
    #[error("contour segment: {0}")]
    Segment(#[from] ContourSegmentError),
    /// The panel's core and overall regions do not resolve.
    #[error("panel geometry: {0}")]
    Geometry(#[from] PanelGeometryError),
    /// A placement cannot be composed or inverted.
    #[error("placement: {0}")]
    Placement(#[from] PlacementError),
    /// A record does not carry one value per declared column.
    #[error("table `{table}` record has {got} values but {expected} columns")]
    ColumnCount {
        /// The table whose record was rejected.
        table: &'static str,
        /// The number of values the record carried.
        got: usize,
        /// The number of columns the table declares.
        expected: usize,
    },
    /// A value does not have the type its column declares.
    #[error("table `{table}` column `{column}` expects {expected}, got {got}")]
    ColumnType {
        /// The table whose record was rejected.
        table: &'static str,
        /// The column whose type did not match.
        column: &'static str,
        /// The declared type.
        expected: &'static str,
        /// The type of the value the row builder passed.
        got: &'static str,
    },
    /// The package builder tried to fill a table the column table does not declare.
    #[error("the package declares no table `{0}`")]
    MissingTable(&'static str),
    /// The operating system refused a file or a directory.
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    /// A manifest or a table could not be serialized.
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    /// The system clock is before the Unix epoch, so no export time can be written.
    #[error("the system clock is before the Unix epoch")]
    Clock,
    /// The mesh export holds no triangle geometry at all.
    #[error("the mesh export has no triangle geometry")]
    NoGeometry,
    /// One mesh part is not valid geometry the writer can export.
    #[error("mesh part {part} `{name}` is invalid: {reason}")]
    InvalidMesh {
        /// The zero-based index of the part in the export.
        part: usize,
        /// The name of the part.
        name: String,
        /// What was wrong with it.
        reason: String,
    },
    /// The output file already exists and the caller did not allow overwriting it.
    #[error("the file `{}` already exists; ask to overwrite it explicitly", path.display())]
    FileExists {
        /// The path that already exists.
        path: PathBuf,
    },
    /// A mesh export has more triangles or bytes than the format can count.
    #[error("the mesh export has {count} triangles, more than the format can count")]
    TooManyTriangles {
        /// The number of triangles that did not fit.
        count: usize,
    },
    /// The output path has no file name the writer can place a temporary sibling beside.
    #[error("`{}` is not a file path a mesh can be written to", path.display())]
    InvalidPath {
        /// The rejected path.
        path: PathBuf,
    },
}
