//! Exact predicates are shared from `geom`; the adapter keeps the local `orient2d` name for its
//! coplanar overlap test.
pub(crate) use geom::predicates::orient2d;
