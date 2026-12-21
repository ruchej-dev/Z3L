//! Tests for the drawing draft: each tool's grammar, the closing rule and the refusals.
//!
//! Changes when: a drawing tool, its point grammar or the closing rule changes.

#![allow(clippy::expect_used)]

use testkit::millimetres;

use super::*;
use text::Lang;

#[test]
fn a_drawing_draft_builds_an_open_path_from_its_clicks() {
    let mut draft = DrawDraft::new(DrawTool::Polyline);
    assert!(draft.is_empty());
    assert!(!draft.can_close());
    assert_eq!(draft.to_path(), Err(DrawDraftError::TooFewPoints { need: 2, got: 0 }));

    let points =
        [[millimetres(0), millimetres(0)], [millimetres(600), millimetres(0)], [millimetres(600), millimetres(400)]];
    for point in points {
        draft.push(point).expect("a fresh point");
    }
    assert_eq!(draft.len(), 2, "the first click starts the chain, the next two make segments");
    assert!(!draft.is_closed());
    assert!(draft.can_close(), "two segments enclose an area");

    let path = draft.to_path().expect("an open path");
    assert!(!path.is_closed());
    assert_eq!(path.entries().len(), 2);
    let mut ends = path.segments().map(|segment| segment.start().expect("start"));
    assert_eq!(ends.next(), Some(points[0]));
    assert_eq!(path.entries().last().and_then(|entry| entry.segment().end().ok()), Some(points[2]));
}

#[test]
fn an_arc_mixed_with_lines_closes_and_reaches_a_contour() {
    // A rounded corner: a straight run, an arc through a control point, then the rest of the box.
    let mut draft = DrawDraft::new(DrawTool::Polyline);
    draft.push([millimetres(0), millimetres(0)]).expect("start");
    draft.push([millimetres(600), millimetres(0)]).expect("straight run");
    draft.push_arc_through([millimetres(700), millimetres(100)]).expect("arc through");
    draft.push([millimetres(600), millimetres(400)]).expect("arc end");
    draft.push([millimetres(0), millimetres(400)]).expect("top run");
    draft.close().expect("the chain closes");

    let path = draft.to_path().expect("a mixed path");
    assert!(path.is_closed());
    assert_eq!(path.entries().len(), 4, "three clicks then the closing segment");
    assert_eq!(
        path.entries().iter().filter(|entry| entry.segment().is_arc()).count(),
        1,
        "the arc survives as one segment"
    );
    let ring = path.to_contour().expect("a mixed chain becomes a ring");
    assert_eq!(ring.entries().len(), 4);
}

#[test]
fn the_next_segment_starts_at_the_stored_arc_end() {
    let mut draft = DrawDraft::new(DrawTool::Polyline);
    draft.push([millimetres(0), millimetres(0)]).expect("start");
    draft.push_arc_through([millimetres(50), millimetres(50)]).expect("arc through");
    draft.push([millimetres(100), millimetres(0)]).expect("the far end");
    let arc_end = draft.segments().last().and_then(|segment| segment.end().ok()).expect("a stored end");
    // The stored end is rounded to whole document units, so it can differ from the click.
    assert!((arc_end[0].micrometres() - millimetres(100).micrometres()).abs() <= 1);
    draft.push([millimetres(100), millimetres(400)]).expect("the next straight segment");
    let line = draft.segments().last().expect("a line");
    assert_eq!(line.start().ok(), Some(arc_end), "the line starts on the stored arc end");
}

#[test]
fn a_one_micrometre_gap_still_becomes_a_ring() {
    // A rounded arc end can miss the clicked point by one micrometre. `Path` accepts that joint
    // and, since ADR 0072, so does the ring assembler, so `to_contour` — the only way to an
    // extrusion — takes the chain the user drew instead of refusing it.
    let stored = [millimetres(600), millimetres(400)];
    let gap = [stored[0], Length::from_micrometres(stored[1].micrometres() + 1)];
    let chain = |end: [Length; 2], next_start: [Length; 2]| {
        Path::new(
            vec![
                ContourSegment::line([millimetres(0), millimetres(0)], [millimetres(600), millimetres(0)])
                    .expect("bottom"),
                ContourSegment::line([millimetres(600), millimetres(0)], end).expect("right"),
                ContourSegment::line(next_start, [millimetres(0), millimetres(400)]).expect("top"),
                ContourSegment::line([millimetres(0), millimetres(400)], [millimetres(0), millimetres(0)])
                    .expect("left"),
            ],
            true,
        )
    };
    let drawn = chain(gap, stored).expect("a path tolerates one micrometre");
    assert!(drawn.to_contour().is_ok(), "the ring takes the same tolerance as the path");
    assert!(chain(stored, stored).expect("an exact chain").to_contour().is_ok(), "the exact joint closes");
}

#[test]
fn a_closing_arc_click_finishes_the_ring() {
    // A chain of two lines, then an arc back to the first point. The stored arc end is derived
    // from a rounded centre, radius and angle, so it misses the click by a few micrometres on a
    // long radius; the closing click still finishes the ring (ADR 0072).
    let mut draft = DrawDraft::new(DrawTool::Polyline);
    let first = [millimetres(0), millimetres(0)];
    draft.push(first).expect("start");
    draft.push([millimetres(600), millimetres(0)]).expect("bottom");
    draft.push([millimetres(600), millimetres(400)]).expect("right");
    assert!(draft.toggle_arc_mode());
    draft.push_arc_through([millimetres(300), millimetres(300)]).expect("arm the closing arc");
    draft.push(first).expect("the arc ends on the first point");

    let stored_end = draft.segments().last().and_then(|segment| segment.end().ok()).expect("a stored end");
    assert_ne!(stored_end, first, "the derived arc end is rounded away from the click");
    assert!(draft.is_closed(), "the rounded end still closes the ring");
    let path = draft.to_path().expect("a closed path");
    assert_eq!(path.entries().len(), 3, "the closing joint needs no sliver segment");
    assert_eq!(path.to_contour().expect("a ring").entries().len(), 3);
}

#[test]
fn undo_cancels_a_pending_arc_before_the_last_segment() {
    let mut draft = DrawDraft::new(DrawTool::Polyline);
    draft.push([millimetres(0), millimetres(0)]).expect("start");
    draft.push([millimetres(600), millimetres(0)]).expect("a line");
    draft.push_arc_through([millimetres(650), millimetres(50)]).expect("a pending arc");
    assert!(draft.pending_arc().is_some());
    assert!(!draft.is_finished(), "an arc still waits for its end");
    assert_eq!(
        draft.close(),
        Err(DrawDraftError::TooFewPoints { need: 3, got: 2 }),
        "one line plus the closing arc is still two segments, not a ring"
    );

    // The next click ends the arc instead of starting a straight segment.
    draft.push([millimetres(700), millimetres(0)]).expect("the arc end");
    assert!(draft.pending_arc().is_none());
    assert_eq!(draft.len(), 2);
    assert!(draft.segments().last().is_some_and(|segment| segment.is_arc()));

    assert!(draft.undo(), "the last segment goes");
    assert_eq!(draft.len(), 1, "the line before the arc survives");
    assert!(draft.undo());
    assert!(draft.is_empty());
}

#[test]
fn a_pending_arc_closes_the_chain_the_user_already_curved() {
    // Two straight runs, then Tab puts the pointer into arc mode and the user places the
    // midpoint. The *Close* button must finish the ring with that arc: the chain already has the
    // two segments a ring needs and the arc is the third (ADR 0077).
    let mut draft = DrawDraft::new(DrawTool::Polyline);
    let first = [millimetres(0), millimetres(0)];
    draft.push(first).expect("start");
    draft.push([millimetres(600), millimetres(0)]).expect("bottom run");
    draft.push([millimetres(600), millimetres(400)]).expect("right run");
    assert!(draft.can_close());
    assert!(draft.toggle_arc_mode());
    let through = [millimetres(300), millimetres(300)];
    draft.push_arc_through(through).expect("arm the closing arc");

    assert!(draft.pending_arc().is_some());
    assert!(draft.can_close(), "the pending arc is the closing segment");
    assert!(!draft.is_finished(), "the arc still waits for a click that ends it");
    draft.close().expect("close through the arc");

    assert!(draft.is_closed());
    assert!(draft.is_finished(), "a closed draft is finished even with the arc waiting");
    let path = draft.to_path().expect("a closed path");
    assert!(path.is_closed());
    assert_eq!(path.entries().len(), 3, "two straight runs and the closing arc");
    assert!(path.entries().last().is_some_and(|entry| entry.segment().is_arc()), "the close used the arc");
    let arc_end = path.entries().last().and_then(|entry| entry.segment().end().ok()).expect("the arc end");
    // The arc stores a rounded centre, radius and angle, so its derived end lands within the
    // drawing joint tolerance of the first point rather than exactly on it (ADR 0072).
    assert!(
        (arc_end[0].micrometres() - first[0].micrometres()).abs() <= 10
            && (arc_end[1].micrometres() - first[1].micrometres()).abs() <= 10,
        "the closing arc ends on the first point: {arc_end:?}"
    );
    let ring = path.to_contour().expect("the arc closes the ring");
    assert_eq!(ring.entries().len(), 3);
}

#[test]
fn a_degenerate_pending_arc_is_refused_by_close() {
    // The midpoint sits on the straight line from the stored end to the first start, so no arc
    // can pass through it. The refusal leaves the draft open, editable and waiting.
    let mut draft = DrawDraft::new(DrawTool::Polyline);
    draft.push([millimetres(0), millimetres(0)]).expect("start");
    draft.push([millimetres(600), millimetres(0)]).expect("bottom run");
    draft.push([millimetres(600), millimetres(400)]).expect("right run");
    assert!(draft.toggle_arc_mode());
    let collinear = [millimetres(300), millimetres(200)];
    draft.push_arc_through(collinear).expect("arm the collinear arc");

    assert!(draft.close().is_err(), "three collinear points are no arc");
    assert!(!draft.is_closed(), "a refused close leaves the draft open");
    assert_eq!(draft.pending_arc(), Some(collinear), "the arc waits for a usable end");
    assert_eq!(draft.len(), 2, "no segment was stored");
    assert!(draft.can_close(), "the draft can still be closed once the midpoint moves");
}

#[test]
fn undoing_a_close_keeps_the_closing_arc() {
    // A close through a pending arc leaves that arc waiting, because the segment is derived from
    // it on demand. Undo must reopen the chain before it takes the arc, or the arc that closed
    // the ring disappears and the chain looks straight.
    let mut draft = DrawDraft::new(DrawTool::Polyline);
    draft.push([millimetres(0), millimetres(0)]).expect("start");
    draft.push([millimetres(600), millimetres(0)]).expect("bottom run");
    draft.push([millimetres(600), millimetres(400)]).expect("right run");
    assert!(draft.toggle_arc_mode());
    let through = [millimetres(300), millimetres(300)];
    draft.push_arc_through(through).expect("arm the closing arc");
    draft.close().expect("close through the arc");

    assert!(draft.undo(), "the first undo reopens the chain");
    assert!(!draft.is_closed());
    assert_eq!(draft.pending_arc(), Some(through), "the closing arc is still waiting");
    assert!(draft.can_close(), "the reopened chain can close again");
    draft.close().expect("close it again through the same arc");
    assert!(draft.undo(), "a second close is undone before the arc");
    assert!(!draft.is_closed());
    assert_eq!(draft.pending_arc(), Some(through));
    assert!(draft.undo(), "the next undo takes the arc that would have closed it");
    assert_eq!(draft.pending_arc(), None);
}

#[test]
fn closing_a_drawing_draft_adds_the_last_segment_once() {
    let mut draft = DrawDraft::new(DrawTool::Polyline);
    for point in
        [[millimetres(0), millimetres(0)], [millimetres(600), millimetres(0)], [millimetres(600), millimetres(400)]]
    {
        draft.push(point).expect("point");
    }
    draft.close().expect("a triangle closes");
    assert!(draft.is_closed());
    assert!(!draft.can_close());
    assert_eq!(draft.len(), 2, "the closing segment is built on demand, not stored as a click");

    let path = draft.to_path().expect("a closed path");
    assert!(path.is_closed());
    assert_eq!(path.entries().len(), 3);
    let last = path.entries().last().expect("the closing segment");
    assert_eq!(last.segment().end().ok(), Some([millimetres(0), millimetres(0)]));

    assert_eq!(draft.close(), Err(DrawDraftError::AlreadyClosed));
    assert_eq!(draft.push([millimetres(1), millimetres(1)]), Err(DrawDraftError::AlreadyClosed));
}

#[test]
fn tab_switches_a_polyline_between_a_line_and_an_arc() {
    let mut draft = DrawDraft::new(DrawTool::Polyline);
    assert!(!draft.arc_mode(), "a fresh chain draws straight segments");
    draft.push([millimetres(0), millimetres(0)]).expect("start");
    draft.push([millimetres(600), millimetres(0)]).expect("straight run");
    assert!(draft.toggle_arc_mode());
    assert!(draft.arc_mode());
    draft.push_arc_through([millimetres(700), millimetres(100)]).expect("arc through");
    draft.push([millimetres(600), millimetres(400)]).expect("arc end");

    assert_eq!(draft.len(), 2);
    assert!(!draft.segments().first().expect("line").is_arc());
    assert!(draft.segments().get(1).expect("arc").is_arc(), "Tab made the second segment an arc");
    assert!(!draft.toggle_arc_mode());
    assert!(!draft.arc_mode());

    // Only a polyline has a second input mode; a circle keeps its own gesture.
    let mut circle = DrawDraft::new(DrawTool::Circle);
    assert!(!circle.toggle_arc_mode());
}

#[test]
fn an_arc_that_returns_to_the_start_closes_the_chain() {
    let mut draft = DrawDraft::new(DrawTool::Polyline);
    draft.toggle_arc_mode();
    draft.push([millimetres(0), millimetres(0)]).expect("start");
    draft.push([millimetres(40), millimetres(0)]).expect("straight run");
    draft.push_arc_through([millimetres(50), millimetres(10)]).expect("first arc");
    draft.push([millimetres(40), millimetres(40)]).expect("first arc end");
    draft.push_arc_through([millimetres(20), millimetres(50)]).expect("closing arc");
    draft.push([millimetres(0), millimetres(0)]).expect("the arc ends on the start");

    assert!(draft.is_closed(), "an arc that reaches the first start closes the chain");
    let path = draft.to_path().expect("a closed path");
    assert!(path.is_closed());
    // The stored arc end is derived from rounded angles, so it meets the exact first start only
    // within the joint tolerance; that tolerance is the closing joint itself, so the ring holds
    // exactly the three drawn segments and no sliver tie (ADR 0072).
    assert_eq!(path.entries().len(), 3, "three drawn segments and no closing tie");
    assert_eq!(path.entries().iter().filter(|entry| entry.segment().is_arc()).count(), 2);
}

#[test]
fn a_degenerate_arc_step_is_refused_and_the_arc_waits() {
    let mut draft = DrawDraft::new(DrawTool::Polyline);
    draft.push([millimetres(0), millimetres(0)]).expect("start");
    draft.push([millimetres(400), millimetres(0)]).expect("straight run");
    let through = [millimetres(200), millimetres(100)];
    draft.push_arc_through(through).expect("arc through");
    assert_eq!(draft.push(through), Err(DrawDraftError::DuplicatePoint));
    assert_eq!(draft.pending_arc(), Some(through), "the refused click leaves the arc waiting");
    assert_eq!(draft.len(), 1, "no segment was stored");

    draft.push([millimetres(400), millimetres(200)]).expect("a valid end finishes the arc");
    assert_eq!(draft.pending_arc(), None);
    assert_eq!(draft.len(), 2);
}

#[test]
fn every_new_tool_builds_its_own_figure() {
    let mut arc = DrawDraft::new(DrawTool::ArcFromCenter);
    for point in [
        [millimetres(100), millimetres(100)],
        [millimetres(200), millimetres(100)],
        [millimetres(100), millimetres(200)],
    ] {
        arc.push(point).expect("an arc from centre");
    }
    let path = arc.to_path().expect("one open arc");
    assert!(!path.is_closed());
    let ContourSegment::Arc { center, radius, .. } = path.entries().first().expect("arc").segment() else {
        panic!("the figure is one arc");
    };
    assert_eq!(center, [millimetres(100), millimetres(100)]);
    assert_eq!(radius, millimetres(100));

    let mut rectangle = DrawDraft::new(DrawTool::RectangleFromCenter);
    rectangle.push([millimetres(100), millimetres(100)]).expect("centre");
    rectangle.push([millimetres(300), millimetres(200)]).expect("corner");
    let path = rectangle.to_path().expect("a rectangle");
    assert!(path.is_closed());
    assert_eq!(path.entries().len(), 4);

    let mut directed = DrawDraft::new(DrawTool::RectangleFromCenterDirected);
    directed.push([millimetres(100), millimetres(100)]).expect("centre");
    directed.push([millimetres(200), millimetres(100)]).expect("side direction");
    directed.push([millimetres(200), millimetres(200)]).expect("corner");
    assert!(directed.to_path().expect("a directed rectangle").is_closed());

    let mut circle = DrawDraft::new(DrawTool::CircleThreePoints);
    for point in
        [[millimetres(0), millimetres(0)], [millimetres(100), millimetres(0)], [millimetres(50), millimetres(100)]]
    {
        circle.push(point).expect("a circle through three points");
    }
    assert!(circle.to_path().expect("a circle").is_closed());

    let mut polygon = DrawDraft::with_sides(DrawTool::RegularPolygon, 5);
    polygon.push([millimetres(100), millimetres(100)]).expect("centre");
    polygon.push([millimetres(200), millimetres(100)]).expect("rim");
    assert_eq!(polygon.sides(), 5);
    let path = polygon.to_path().expect("a pentagon");
    assert!(path.is_closed());
    assert_eq!(path.entries().len(), 5);

    // The ribbon may hand over any number; the draft holds what the model accepts.
    assert_eq!(DrawDraft::with_sides(DrawTool::RegularPolygon, 2).sides(), MIN_POLYGON_SIDES);
    assert_eq!(DrawDraft::with_sides(DrawTool::RegularPolygon, 999).sides(), MAX_POLYGON_SIDES);

    let mut apothem = DrawDraft::new(DrawTool::PolygonApothem);
    apothem.push([millimetres(0), millimetres(0)]).expect("centre");
    apothem.push([millimetres(0), millimetres(50)]).expect("a side");
    assert_eq!(apothem.to_path().expect("a hexagon").entries().len(), 6);

    let mut edge = DrawDraft::new(DrawTool::PolygonByEdge);
    edge.push([millimetres(0), millimetres(0)]).expect("corner");
    edge.push([millimetres(100), millimetres(0)]).expect("the other corner");
    assert_eq!(edge.to_path().expect("a hexagon").entries().len(), 6);

    let mut tilted = DrawDraft::new(DrawTool::RectangleTilted);
    tilted.push([millimetres(0), millimetres(0)]).expect("corner");
    tilted.push([millimetres(200), millimetres(100)]).expect("the other corner");
    tilted.push([millimetres(0), millimetres(150)]).expect("height");
    let path = tilted.to_path().expect("a rectangle");
    assert!(path.is_closed());
    assert_eq!(path.entries().len(), 4);
}

#[test]
fn the_three_polygon_methods_build_the_same_ring() {
    // A hexagon with a 100 mm edge: one ring described three ways. The method is a construction, so
    // the stored figure is the same regular polygon whichever pair of points the person clicked
    // (ADR 0131), and each method agrees with the model's own vertices to the micrometre a rounded
    // vertex costs.
    let mut by_edge = DrawDraft::with_sides(DrawTool::PolygonByEdge, 6);
    by_edge.push([millimetres(0), millimetres(0)]).expect("corner");
    by_edge.push([millimetres(100), millimetres(0)]).expect("the other corner");
    let expected = by_edge.to_path().expect("a hexagon");
    assert_eq!(expected.entries().len(), 6);

    let center = [millimetres(50), Length::from_micrometres(86_603)];
    let mut inscribed = DrawDraft::with_sides(DrawTool::RegularPolygon, 6);
    inscribed.push(center).expect("centre");
    inscribed.push([millimetres(0), millimetres(0)]).expect("a vertex");
    let mut circumscribed = DrawDraft::with_sides(DrawTool::PolygonApothem, 6);
    circumscribed.push(center).expect("centre");
    circumscribed.push([millimetres(50), millimetres(0)]).expect("the bottom side");

    // The vertex the ring starts at is the one the person clicked, so the two rings are compared as
    // figures: every vertex of one lies on a vertex of the other, and they hold the same count.
    let wanted = expected.entries().iter().filter_map(|entry| entry.segment().start().ok()).collect::<Vec<_>>();
    for (name, draft) in [("inscribed", inscribed), ("circumscribed", circumscribed)] {
        let path = draft.to_path().unwrap_or_else(|error| panic!("the {name} hexagon: {error}"));
        let built = path.entries().iter().filter_map(|entry| entry.segment().start().ok()).collect::<Vec<_>>();
        assert_eq!(built.len(), wanted.len(), "the {name} method names the same six sides");
        for (index, vertex) in built.iter().enumerate() {
            let near = wanted.iter().any(|other| {
                (0..2).all(|axis| (vertex[axis].micrometres() - other[axis].micrometres()).abs() <= 2_000)
            });
            assert!(near, "the {name} vertex {index} {vertex:?} lies on no vertex of the edge-built hexagon");
        }
    }
}

#[test]
fn a_typed_side_count_rebuilds_the_polygon_and_keeps_the_model_range() {
    // The count is the figure's own number: it is written into the draft, clamped exactly as the
    // ribbon's count is, and the ring follows it without a point being placed for it.
    let mut draft = DrawDraft::new(DrawTool::RegularPolygon);
    draft.push([millimetres(0), millimetres(0)]).expect("centre");
    draft.push([millimetres(100), millimetres(0)]).expect("rim");
    assert_eq!(draft.to_path().expect("a hexagon").entries().len(), 6);
    assert_eq!(draft.set_sides(8), 8);
    assert_eq!(draft.to_path().expect("an octagon").entries().len(), 8);
    assert_eq!(draft.set_sides(2), MIN_POLYGON_SIDES, "a count under the model's floor is the floor");
    assert_eq!(draft.set_sides(4096), MAX_POLYGON_SIDES, "and a count over its ceiling is the ceiling");
}

#[test]
fn a_drawing_draft_needs_two_segments_before_it_can_close() {
    let mut draft = DrawDraft::new(DrawTool::Polyline);
    draft.push([millimetres(0), millimetres(0)]).expect("point");
    assert_eq!(draft.to_path(), Err(DrawDraftError::TooFewPoints { need: 2, got: 0 }));
    draft.push([millimetres(600), millimetres(0)]).expect("point");
    // One drawn segment plus the closing one is two, and a ring needs three.
    assert_eq!(draft.close(), Err(DrawDraftError::TooFewPoints { need: 3, got: 2 }));
    assert!(!draft.can_close(), "one segment cannot close");
    draft.push([millimetres(600), millimetres(400)]).expect("a second segment");
    assert!(draft.can_close(), "two segments plus the closing one make a ring");
    draft.close().expect("the triangle closes");
}

#[test]
fn undoing_a_drawing_draft_reopens_before_it_drops_a_segment() {
    let mut draft = DrawDraft::new(DrawTool::Polyline);
    for point in
        [[millimetres(0), millimetres(0)], [millimetres(600), millimetres(0)], [millimetres(600), millimetres(400)]]
    {
        draft.push(point).expect("point");
    }
    draft.close().expect("close");

    assert!(draft.undo(), "the first undo opens the chain");
    assert!(!draft.is_closed());
    assert_eq!(draft.len(), 2, "opening keeps every segment");
    assert!(draft.undo(), "the next undo drops the last segment");
    assert_eq!(draft.len(), 1);
    assert!(draft.undo());
    assert!(draft.is_empty());
    assert!(!draft.undo(), "an empty open draft has nothing to undo");
}

#[test]
fn a_drawing_draft_refuses_a_repeat_and_a_point_out_of_range() {
    let mut draft = DrawDraft::new(DrawTool::Polyline);
    draft.push([millimetres(0), millimetres(0)]).expect("point");
    draft.push([millimetres(600), millimetres(0)]).expect("point");
    assert_eq!(draft.push([millimetres(600), millimetres(0)]), Err(DrawDraftError::DuplicatePoint));
    draft.push([millimetres(600), millimetres(400)]).expect("a chain may touch an earlier point");
    draft.push([millimetres(0), millimetres(0)]).expect("a path need not be simple");

    let too_far = MAX_CONTOUR_COORDINATE.checked_add(Length::from_micrometres(1)).expect("length");
    assert_eq!(
        draft.push([too_far, Length::ZERO]),
        Err(DrawDraftError::PointOutOfRange),
        "a point outside the document range never enters a draft"
    );
}

#[test]
fn a_drawing_draft_stops_at_the_ring_cap() {
    let mut draft = DrawDraft::new(DrawTool::Polyline);
    // The first click anchors the chain, so one more click than the segment cap is tried.
    for index in 0..=MAX_CONTOUR_SEGMENTS {
        let x = Length::from_micrometres(i64::try_from(index).expect("index") * 1_000);
        let result = draft.push([x, Length::ZERO]);
        if index == MAX_CONTOUR_SEGMENTS {
            assert_eq!(result, Err(DrawDraftError::Full), "a click past the cap is refused");
        } else {
            result.expect("a point below the cap");
        }
    }
    assert_eq!(draft.len(), MAX_CONTOUR_SEGMENTS - 1);
    assert_eq!(
        draft.push([Length::from_micrometres(MAX_CONTOUR_SEGMENTS as i64 * 1_000), Length::ZERO]),
        Err(DrawDraftError::Full),
        "the anchor click fills the count, so the next one is past the cap"
    );
}

#[test]
fn a_drawing_draft_refuses_a_close_that_cannot_form_a_path() {
    let mut draft = DrawDraft::new(DrawTool::Polyline);
    for point in
        [[millimetres(0), millimetres(0)], [millimetres(600), millimetres(0)], [millimetres(0), millimetres(0)]]
    {
        draft.push(point).expect("a path need not be simple");
    }
    assert!(draft.close().is_err(), "two segments cannot become a ring");
    assert!(!draft.is_closed(), "a refused close leaves the draft open and editable");
    assert_eq!(draft.len(), 2);
}

#[test]
fn the_line_tool_makes_one_open_segment() {
    let mut draft = DrawDraft::new(DrawTool::Line);
    assert_eq!(draft.tool(), DrawTool::Line);
    assert!(!draft.is_complete());
    draft.push([millimetres(0), millimetres(0)]).expect("first point");
    assert_eq!(draft.to_path(), Err(DrawDraftError::TooFewPoints { need: 2, got: 1 }));
    draft.push([millimetres(600), millimetres(0)]).expect("second point");
    assert!(draft.is_complete());
    assert_eq!(
        draft.push([millimetres(600), millimetres(400)]),
        Err(DrawDraftError::Complete { tool: DrawTool::Line }),
        "a fixed tool stops at its point count"
    );

    let path = draft.to_path().expect("a line");
    assert!(!path.is_closed());
    assert_eq!(path.entries().len(), 1);
    assert_eq!(draft.close(), Err(DrawDraftError::NotClosable { tool: DrawTool::Line }), "a line is always open");
}

#[test]
fn the_arc_tool_makes_one_open_arc_through_its_middle_point() {
    let mut draft = DrawDraft::new(DrawTool::Arc);
    for point in
        [[millimetres(0), millimetres(0)], [millimetres(50), millimetres(50)], [millimetres(100), millimetres(0)]]
    {
        draft.push(point).expect("an arc point");
    }
    assert!(draft.is_complete());
    assert_eq!(draft.push([millimetres(0), millimetres(100)]), Err(DrawDraftError::Complete { tool: DrawTool::Arc }));
    let path = draft.to_path().expect("an arc");
    assert!(!path.is_closed());
    assert_eq!(path.entries().len(), 1);
    assert!(path.entries()[0].segment().is_arc());
}

#[test]
fn the_rectangle_tool_closes_two_corners() {
    let mut draft = DrawDraft::new(DrawTool::Rectangle);
    draft.push([millimetres(600), millimetres(400)]).expect("first corner");
    draft.push([millimetres(0), millimetres(0)]).expect("opposite corner");
    assert!(draft.tool().is_closed(), "the tool produces a closed path");
    assert!(!draft.is_closed(), "the user did not close anything");
    assert!(!draft.can_close(), "there is nothing left to close");
    let path = draft.to_path().expect("a rectangle");
    assert!(path.is_closed());
    assert_eq!(path.entries().len(), 4);
    assert_eq!(path.bounds_micrometres(), ([0, 0], [600_000, 400_000]));
}

#[test]
fn the_circle_tool_closes_a_centre_and_a_rim_point() {
    let mut draft = DrawDraft::new(DrawTool::Circle);
    draft.push([millimetres(100), millimetres(50)]).expect("centre");
    draft.push([millimetres(130), millimetres(90)]).expect("rim");
    assert!(draft.is_complete());
    let path = draft.to_path().expect("a circle");
    assert!(path.is_closed());
    assert_eq!(path.entries().len(), 4);
    assert!(path.entries().iter().all(|entry| entry.segment().is_arc()));
    assert_eq!(path.bounds_micrometres(), ([50_000, 0], [150_000, 100_000]));
}

#[test]
fn the_circle_by_diameter_tool_draws_half_the_number_it_was_given() {
    // The plate places the rim point half the typed diameter from the centre, so the two circle
    // cells differ in what the person types and never in the ring they commit.
    let mut draft = DrawDraft::new(DrawTool::CircleDiameter);
    draft.push([millimetres(100), millimetres(100)]).expect("centre");
    draft.push([millimetres(200), millimetres(100)]).expect("a rim point 100 mm out");
    assert!(draft.is_finished());
    let path = draft.to_path().expect("a circle");
    assert!(path.is_closed());
    let ContourSegment::Arc { center, radius, .. } = path.entries()[0].segment() else {
        panic!("a circle is four arcs");
    };
    assert_eq!(center, [millimetres(100), millimetres(100)]);
    assert_eq!(radius, millimetres(100), "a 200 mm diameter is a 100 mm radius");
}

#[test]
fn the_arc_by_radius_tool_takes_the_centre_from_the_third_click() {
    // A 100 mm chord and a centre 100 mm out: the radius is that distance, the centre sits on the
    // side the third click is on, and the arc bows away from it.
    let mut above = DrawDraft::new(DrawTool::ArcByRadius);
    above.push([millimetres(0), millimetres(0)]).expect("start");
    above.push([millimetres(100), millimetres(0)]).expect("end");
    above.push([millimetres(0), millimetres(100)]).expect("the centre's side, one radius out");
    assert!(above.is_finished());
    let path = above.to_path().expect("an arc");
    assert!(!path.is_closed());
    let ContourSegment::Arc { center, radius, sweep, .. } = path.entries()[0].segment() else {
        panic!("the figure is one arc");
    };
    assert_eq!(radius, millimetres(100));
    assert!(center[1] > Length::ZERO, "the centre is on the side the third click chose");
    assert!(sweep.millidegrees() > 0, "the arc bows away from it");

    // The other side mirrors the figure.
    let mut below = DrawDraft::new(DrawTool::ArcByRadius);
    below.push([millimetres(0), millimetres(0)]).expect("start");
    below.push([millimetres(100), millimetres(0)]).expect("end");
    below.push([millimetres(0), millimetres(-100)]).expect("the other side");
    let ContourSegment::Arc { center, sweep, .. } = below.to_path().expect("an arc").entries()[0].segment() else {
        panic!("the figure is one arc");
    };
    assert!(center[1] < Length::ZERO);
    assert!(sweep.millidegrees() < 0);
}

#[test]
fn an_arc_radius_under_half_its_chord_is_a_reason_the_draft_keeps() {
    let mut draft = DrawDraft::new(DrawTool::ArcByRadius);
    draft.push([millimetres(0), millimetres(0)]).expect("start");
    draft.push([millimetres(100), millimetres(0)]).expect("end");
    // A third click 14 mm from the start cannot reach a 100 mm chord. The click is refused with the
    // model's own sentence and the two ends stay, so the figure can be named again.
    let error = draft.push([millimetres(10), millimetres(10)]).expect_err("a 100 mm chord needs a 50 mm radius");
    assert_eq!(
        error.to_string(),
        "an arc needs a radius of at least half its chord: 14.142 mm is under half of 100 mm"
    );
    assert_eq!(draft.points().len(), 2, "the refused click wrote nothing");
    assert!(!draft.is_complete(), "the draft still waits for its radius");
    draft.push([millimetres(0), millimetres(-100)]).expect("a radius that reaches both ends");
    assert!(draft.is_finished());
    assert!(draft.to_path().is_ok());
}

#[test]
fn a_last_point_that_cannot_build_the_figure_is_refused() {
    // The same rule for every fixed tool: three points on one line make no circle, and the refused
    // click leaves the draft with the points that can still be corrected.
    let mut circle = DrawDraft::new(DrawTool::CircleThreePoints);
    circle.push([millimetres(0), millimetres(0)]).expect("first");
    circle.push([millimetres(100), millimetres(0)]).expect("second");
    assert!(circle.push([millimetres(200), millimetres(0)]).is_err(), "three collinear points make no circle");
    assert_eq!(circle.points().len(), 2, "the refused click wrote nothing");
}

#[test]
fn the_polyline_tool_takes_points_until_it_is_closed() {
    let mut draft = DrawDraft::new(DrawTool::Polyline);
    assert!(!draft.is_complete(), "a polyline needs two points");
    draft.push([millimetres(0), millimetres(0)]).expect("first");
    assert!(!draft.is_complete());
    draft.push([millimetres(600), millimetres(0)]).expect("second");
    assert!(draft.is_complete());
    draft.push([millimetres(600), millimetres(400)]).expect("a polyline keeps taking points");
    assert!(draft.can_close());
    draft.close().expect("close the triangle");
    let path = draft.to_path().expect("a closed polyline");
    assert!(path.is_closed());
    assert_eq!(path.entries().len(), 3);
}

#[test]
fn a_draft_finishes_when_its_tool_is_done() {
    let mut line = DrawDraft::new(DrawTool::Line);
    line.push([millimetres(0), millimetres(0)]).expect("first");
    assert!(!line.is_finished());
    line.push([millimetres(600), millimetres(0)]).expect("second");
    assert!(line.is_finished(), "a complete line commits on its last click");

    let mut polyline = DrawDraft::new(DrawTool::Polyline);
    for point in
        [[millimetres(0), millimetres(0)], [millimetres(600), millimetres(0)], [millimetres(600), millimetres(400)]]
    {
        polyline.push(point).expect("point");
    }
    assert!(!polyline.is_finished(), "an open chain waits for close or commit");
    polyline.close().expect("close");
    assert!(polyline.is_finished());

    let mut circle = DrawDraft::new(DrawTool::Circle);
    circle.push([millimetres(100), millimetres(50)]).expect("centre");
    assert!(!circle.is_finished());
    circle.push([millimetres(130), millimetres(90)]).expect("rim");
    assert!(circle.is_finished());
}

#[test]
fn every_tool_states_its_point_count_and_name() {
    let cases = [
        (DrawTool::Line, Some(2), false, false, "Line"),
        (DrawTool::LineByAngle, Some(2), false, false, "Line"),
        (DrawTool::Polyline, None, true, true, "Polyline"),
        (DrawTool::Arc, Some(3), false, false, "Arc"),
        (DrawTool::ArcFromCenter, Some(3), false, false, "Arc from centre"),
        (DrawTool::ArcByRadius, Some(3), false, false, "Arc"),
        (DrawTool::Rectangle, Some(2), false, false, "Rectangle"),
        (DrawTool::RectangleFromCenter, Some(2), false, false, "Rectangle from centre"),
        (DrawTool::RectangleFromCenterDirected, Some(3), false, false, "Directed rectangle"),
        (DrawTool::Circle, Some(2), false, false, "Circle"),
        (DrawTool::CircleDiameter, Some(2), false, false, "Circle"),
        (DrawTool::CircleThreePoints, Some(3), false, false, "Circle through 3 points"),
        (DrawTool::CircleTangent, Some(4), false, false, "Circle"),
        (DrawTool::RegularPolygon, Some(2), false, false, "Polygon"),
        (DrawTool::PolygonApothem, Some(2), false, false, "Polygon"),
        (DrawTool::PolygonByEdge, Some(2), false, false, "Polygon"),
        (DrawTool::RectangleTilted, Some(3), false, false, "Rectangle"),
        (DrawTool::Sphere, Some(2), false, false, "Sphere"),
        (DrawTool::SphereDiameter, Some(2), false, false, "Sphere"),
        (DrawTool::SphereThreePoints, Some(3), false, false, "Sphere"),
    ];
    for (tool, need, closes, open_ended, label) in cases {
        assert_eq!(tool.points(), need, "{}", tool.label().text(Lang::En));
        assert_eq!(tool.closes(), closes, "{}", tool.label().text(Lang::En));
        assert_eq!(tool.points().is_none(), open_ended, "{}", tool.label().text(Lang::En));
        assert_eq!(tool.label().text(Lang::En), label);
        assert!(!DrawDraft::new(tool).is_complete(), "a fresh {} draft is empty", tool.label().text(Lang::En));
    }
}

#[test]
fn the_circle_tangent_tool_touches_both_lines_of_its_corner() {
    // A right-angled corner and a centre 100 mm from each line: a 100 mm circle in the wedge the
    // centre was placed in, touching both lines.
    let mut draft = DrawDraft::new(DrawTool::CircleTangent);
    draft.push([millimetres(0), millimetres(0)]).expect("the corner");
    draft.push([millimetres(200), millimetres(0)]).expect("a point on the first line");
    draft.push([millimetres(0), millimetres(200)]).expect("a point on the second line");
    assert!(!draft.is_complete(), "the centre is still to be placed");
    draft.push([millimetres(100), millimetres(100)]).expect("the centre");
    assert!(draft.is_complete() && draft.is_finished());

    let path = draft.to_path().expect("a tangent circle");
    assert!(path.is_closed());
    assert_eq!(path.entries().len(), 4, "a circle is four arcs");
    let ContourSegment::Arc { center, radius, .. } = path.entries()[0].segment() else {
        panic!("a circle is four arcs");
    };
    assert_eq!(center, [millimetres(100), millimetres(100)]);
    assert_eq!(radius, millimetres(100), "the radius is the centre's distance to either line");
}

#[test]
fn a_tangent_circle_is_built_in_the_wedge_the_centre_sits_in() {
    // The same corner, and a centre on the other side of both lines: the circle touches the same two
    // lines from the opposite wedge, so one tube of clicks names two figures by where it ends.
    let mut draft = DrawDraft::new(DrawTool::CircleTangent);
    draft.push([millimetres(0), millimetres(0)]).expect("the corner");
    draft.push([millimetres(200), millimetres(0)]).expect("the first line");
    draft.push([millimetres(0), millimetres(200)]).expect("the second line");
    draft.push([millimetres(-100), millimetres(-100)]).expect("the opposite wedge");
    let path = draft.to_path().expect("a tangent circle");
    let ContourSegment::Arc { center, radius, .. } = path.entries()[0].segment() else {
        panic!("a circle is four arcs");
    };
    assert_eq!(center, [millimetres(-100), millimetres(-100)]);
    assert_eq!(radius, millimetres(100));
}

#[test]
fn two_legs_on_one_line_are_a_corner_with_no_circle() {
    // The third click lands on the line the first one already named, so there is no wedge and no
    // circle: the click is refused with the reason and the three points stay, so the corner can be
    // named again without starting over.
    let mut draft = DrawDraft::new(DrawTool::CircleTangent);
    draft.push([millimetres(0), millimetres(0)]).expect("the corner");
    draft.push([millimetres(200), millimetres(0)]).expect("the first line");
    draft.push([millimetres(400), millimetres(0)]).expect("the same line again");
    assert_eq!(draft.preview([millimetres(100), millimetres(100)]), Err(DrawDraftError::NoWedge));
    let error = draft.push([millimetres(100), millimetres(100)]).expect_err("one line has no wedge");
    assert_eq!(error, DrawDraftError::NoWedge);
    assert_eq!(draft.points().len(), 3, "the refused click wrote nothing");
}

#[test]
fn a_figure_short_of_its_points_previews_nothing_instead_of_complaining() {
    // The pointer of an unfinished fixed figure has nothing to show and nothing to warn about: the
    // status line names a refusal only when a click would really be refused.
    let mut arc = DrawDraft::new(DrawTool::Arc);
    arc.push([millimetres(0), millimetres(0)]).expect("the start");
    assert_eq!(arc.preview([millimetres(100), millimetres(0)]), Ok(None));
    let mut tangent = DrawDraft::new(DrawTool::CircleTangent);
    tangent.push([millimetres(0), millimetres(0)]).expect("the corner");
    assert_eq!(tangent.preview([millimetres(200), millimetres(0)]), Ok(None));
}

#[test]
fn a_drawing_draft_shows_its_reason_to_a_user() {
    assert_eq!(DrawDraftError::NotStarted.to_string(), "no drawing is in progress");
    assert_eq!(
        DrawDraftError::TooFewPoints { need: 3, got: 1 }.to_string(),
        "the drawing needs at least 3 points, it has 1"
    );
    assert_eq!(DrawDraftError::Complete { tool: DrawTool::Arc }.to_string(), "the Arc tool is complete");
    assert_eq!(DrawDraftError::NotClosable { tool: DrawTool::Line }.to_string(), "the Line tool cannot be closed");
    assert_eq!(
        DrawDraftError::NoWedge.to_string(),
        "the two lines of the corner are parallel, so no circle is tangent to both"
    );
    assert!(!DrawDraftError::Full.to_string().is_empty());
    assert!(!DrawDraftError::DuplicatePoint.to_string().is_empty());
    assert!(!DrawDraftError::PointOutOfRange.to_string().is_empty());
    assert!(!DrawDraftError::AlreadyClosed.to_string().is_empty());
}

#[test]
fn every_sphere_method_builds_one_round_from_its_own_clicks() {
    // A sphere is the circle it is built around (ADR 0139), so each method must produce the same
    // centre and radius from the clicks its own grammar takes: the centre and a rim point, the same
    // pair typed as a diameter, and the circumcircle of three points.
    let centre = [millimetres(100), millimetres(50)];
    let rim = [millimetres(140), millimetres(50)];
    for tool in [DrawTool::Sphere, DrawTool::SphereDiameter] {
        let mut draft = DrawDraft::new(tool);
        assert!(!draft.is_finished(), "{tool:?}: one click is only the centre");
        draft.push(centre).expect("the centre");
        assert!(draft.preview(rim).expect("a preview").is_some(), "{tool:?}: the round previews");
        draft.push(rim).expect("the rim");
        assert!(draft.is_finished(), "{tool:?}: the second click finishes the figure");
        let path = draft.to_path().expect("the round the sphere is built around");
        assert!(path.is_closed(), "{tool:?}: the figure closes itself");
        assert_eq!(
            path.circle_center_radius(),
            Some((centre, millimetres(40))),
            "{tool:?}: the centre and the rim's distance"
        );
    }

    // Three points on one rim: (0, 0), (100, 0) and (50, 50) lie on the circle about (50, 0) with a
    // radius of 50, so the sphere through them has that radius (a known set, not a measured one).
    let mut through = DrawDraft::new(DrawTool::SphereThreePoints);
    for point in
        [[millimetres(0), millimetres(0)], [millimetres(100), millimetres(0)], [millimetres(50), millimetres(50)]]
    {
        through.push(point).expect("a rim point");
    }
    assert!(through.is_finished(), "the third point finishes the figure");
    assert_eq!(
        through.to_path().expect("the circumcircle").circle_center_radius(),
        Some(([millimetres(50), millimetres(0)], millimetres(50))),
        "the radius is the circumradius of the three points"
    );
}

#[test]
fn a_draw_tool_names_the_next_point_its_count_and_cancel() {
    let mut draft = DrawDraft::new(DrawTool::Rectangle);
    let hint = draft.step_hint(Lang::En);
    assert!(hint.contains("Click point 1 of 2"), "{hint}");
    assert!(hint.contains("Esc cancels"), "{hint}");
    draft.push([units::Length::ZERO, units::Length::ZERO]).expect("first corner");
    let hint = draft.step_hint(Lang::En);
    assert!(hint.contains("Click point 2 of 2"), "{hint}");
    let polyline = DrawDraft::new(DrawTool::Polyline);
    let hint = polyline.step_hint(Lang::En);
    assert!(hint.contains("click the next point"), "{hint}");
    assert!(hint.contains("Enter finishes"), "{hint}");
    assert!(hint.contains("Esc cancels"), "{hint}");
}
