//! A parametric array: one source object repeated on a three-axis grid.
//!
//! An array is a container node carrying one validated [`ArrayRecord`] in its `array` system
//! property. Its children are the source node followed by the repeated members, so the frame,
//! picking, bounds, the tree and undo all read ordinary nodes and no consumer grows a second walk
//! (N48, ADR 0381).
//!
//! The record keeps the counts, the spacing along the container's own axes and the mode: copies
//! are independent nodes whose content no later source edit touches, while linked members are
//! refreshed from the source after a command changed it. The record also carries a snapshot of the
//! source it was last synchronised to, which is what lets the model tell a real source edit from an
//! unrelated command without walking or rewriting the members every frame.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use units::Length;

use crate::{Id, Node};

/// The most members one array may hold, the source included.
///
/// A furniture row is a few dozen chairs or shelves; the cap stops a hostile count triple from
/// sizing an allocation or a tree walk before anything is allocated.
pub const MAX_ARRAY_MEMBERS: u64 = 512;

/// The largest magnitude one spacing component may have.
///
/// It is the scene's own 1 km coordinate ceiling, the same bound a placement obeys, so a spacing
/// that could never place a member is refused at the record instead of during the tree mutation.
pub const MAX_ARRAY_SPACING: Length = Length::from_micrometres(1_000_000_000);

/// How the members of an array relate to the source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ArrayMode {
    /// Every member is an ordinary independent copy; a later source edit does not reach it.
    #[default]
    Copies,
    /// Every member mirrors the source and is refreshed when the source changes.
    Linked,
}

impl ArrayMode {
    /// Every mode, in the order a control offers them.
    pub const ALL: [Self; 2] = [Self::Copies, Self::Linked];

    /// The stable serialized word for the mode.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Copies => "copies",
            Self::Linked => "linked",
        }
    }
}

/// Why an array record or an array operation was refused.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ArrayError {
    /// One axis carries a zero count, so there would be no member to draw.
    #[error("array count on the {axis} axis must be at least 1")]
    CountZero {
        /// The axis, `x`, `y` or `z`.
        axis: &'static str,
    },
    /// The product of the three counts is past the array ceiling.
    #[error("an array of {total} members is past the {max}-member limit")]
    TooMany {
        /// The requested total.
        total: u64,
        /// The largest total one array may hold.
        max: u64,
    },
    /// One spacing component is past the scene's physical bound.
    #[error("array spacing on the {axis} axis is {value}, outside the {max} limit")]
    SpacingOutOfRange {
        /// The axis, `x`, `y` or `z`.
        axis: &'static str,
        /// The rejected spacing.
        value: Length,
        /// The largest accepted magnitude.
        max: Length,
    },
    /// The node is not an array controller.
    #[error("node {id} is not an array")]
    NotAnArray {
        /// The node that carries no array record.
        id: Id,
    },
    /// A source that is itself an array, or hangs inside one, cannot seed a second array.
    #[error("node {id} is already part of an array; bake it first")]
    NestedSource {
        /// The refused source.
        id: Id,
    },
    /// The record's source is not a direct child of the controller.
    #[error("array {array} no longer holds its source node {node} as a child")]
    SourceNotChild {
        /// The controller.
        array: Id,
        /// The source it names.
        node: Id,
    },
    /// One repeated member's placement would leave the scene's physical bound.
    #[error("array member {index} would stand outside the placement coordinate bound")]
    MemberOutOfRange {
        /// The zero-based grid index of the member, the source being index 0.
        index: u64,
    },
    /// The record could not be encoded as a structured property value.
    #[error("the array record could not be stored")]
    Unencodable,
}

/// The typed array record stored in the controller's `array` system property.
///
/// `source_snapshot` is the source node as it stood when the members were last synchronised; it is
/// part of the record so a scene file reopens with the knowledge needed to ignore unrelated
/// commands and refresh the linked members only when the source really changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArrayRecord {
    source: Id,
    counts: [u32; 3],
    spacing: [Length; 3],
    mode: ArrayMode,
    source_snapshot: Node,
}

impl ArrayRecord {
    /// Builds and validates a record, carrying the source snapshot the array was made from.
    pub fn new(
        source: Id,
        counts: [u32; 3],
        spacing: [Length; 3],
        mode: ArrayMode,
        source_snapshot: Node,
    ) -> Result<Self, ArrayError> {
        Self::validate_settings(counts, spacing)?;
        Ok(Self { source, counts, spacing, mode, source_snapshot })
    }

    /// Checks the counts and spacings without building a record.
    ///
    /// Each count is at least one and their product is inside [`MAX_ARRAY_MEMBERS`]; each spacing
    /// component stays inside [`MAX_ARRAY_SPACING`].
    pub fn validate_settings(counts: [u32; 3], spacing: [Length; 3]) -> Result<(), ArrayError> {
        for (axis, value) in ["x", "y", "z"].into_iter().zip(counts) {
            if value == 0 {
                return Err(ArrayError::CountZero { axis });
            }
        }
        let total = Self::total_of(counts)?;
        if total > MAX_ARRAY_MEMBERS {
            return Err(ArrayError::TooMany { total, max: MAX_ARRAY_MEMBERS });
        }
        for (axis, value) in ["x", "y", "z"].into_iter().zip(spacing) {
            if value.micrometres().unsigned_abs() > MAX_ARRAY_SPACING.micrometres().unsigned_abs() {
                return Err(ArrayError::SpacingOutOfRange { axis, value, max: MAX_ARRAY_SPACING });
            }
        }
        Ok(())
    }

    /// The total member count, the source included, after the checked product.
    pub fn total_of(counts: [u32; 3]) -> Result<u64, ArrayError> {
        let x = u64::from(counts[0]);
        let y = u64::from(counts[1]);
        let z = u64::from(counts[2]);
        let total = x
            .checked_mul(y)
            .and_then(|xy| xy.checked_mul(z))
            .ok_or(ArrayError::TooMany { total: u64::MAX, max: MAX_ARRAY_MEMBERS })?;
        Ok(total)
    }

    /// The source node the array repeats.
    pub const fn source(&self) -> Id {
        self.source
    }

    /// The member count on each axis, the source's axis included.
    pub const fn counts(&self) -> [u32; 3] {
        self.counts
    }

    /// The spacing along each axis in the controller's own frame.
    pub const fn spacing(&self) -> [Length; 3] {
        self.spacing
    }

    /// The copies or linked mode.
    pub const fn mode(&self) -> ArrayMode {
        self.mode
    }

    /// The source node as it stood when the members were last synchronised.
    pub const fn source_snapshot(&self) -> &Node {
        &self.source_snapshot
    }

    /// The total member count, the source included.
    pub fn total(&self) -> Result<u64, ArrayError> {
        Self::total_of(self.counts)
    }

    /// The same record with new counts, spacing and mode, keeping the source and snapshot.
    pub fn with_settings(&self, counts: [u32; 3], spacing: [Length; 3], mode: ArrayMode) -> Result<Self, ArrayError> {
        Self::validate_settings(counts, spacing)?;
        Ok(Self { source: self.source, counts, spacing, mode, source_snapshot: self.source_snapshot.clone() })
    }

    /// The same record refreshed to a newer source snapshot.
    pub fn with_snapshot(&self, source_snapshot: Node) -> Self {
        Self { source_snapshot, ..self.clone() }
    }

    /// Points the record at the source's new id when a copied controller is remapped.
    pub(crate) fn remap_source(&mut self, map: &std::collections::BTreeMap<Id, Id>) {
        if let Some(new) = map.get(&self.source) {
            self.source = *new;
        }
    }
}
