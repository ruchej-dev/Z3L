//! Merging coplanar adjacent planar faces into maximal planar faces.
//!
//! A triangle-shell solid gives every triangle its own face, and a boolean leaves the planar pieces
//! of two coplanar operands as separate faces. Both are the same defect: a planar region covered by
//! a triangulated patch instead of one face. This pass groups adjacent planar faces that lie in one
//! plane and rebuilds each group as one face bounded by its outer wire and holes, reusing the
//! original edges along the group boundary so neighbouring faces stay topologically shared and the
//! shell remains closed. Non-planar faces (NURBS, B-splines, revolved surfaces) are left untouched.

use std::collections::HashMap;

use geom::DVec3;
use truck_modeling as tm;

use crate::tolerance::TolerancePolicy;

/// One planar face of a shell, with the values the coplanarity test reads.
struct PlanarFace {
    normal: DVec3,
    offset: f64,
}

enum EdgeState {
    Seen(tm::Edge),
    Cancelled,
    Invalid,
}

/// Rebuilds every shell of `solid`, merging adjacent coplanar planar faces into maximal faces.
///
/// The pass is best effort: if a group cannot be rebuilt into a valid face, its original faces
/// stand, so an unusual topology never regresses a solid that was valid before.
pub(crate) fn merge_coplanar_faces(solid: &tm::Solid, policy: TolerancePolicy) -> tm::Solid {
    let mut shells: Vec<tm::Shell> = Vec::with_capacity(solid.boundaries().len());
    for shell in solid.boundaries() {
        shells.push(merge_shell(shell, policy));
    }
    tm::Solid::try_new(shells).unwrap_or_else(|_| solid.clone())
}

fn merge_shell(shell: &tm::Shell, policy: TolerancePolicy) -> tm::Shell {
    let faces: Vec<tm::Face> = shell.face_iter().cloned().collect();
    let infos: Vec<Option<PlanarFace>> = faces.iter().map(planar_info).collect();
    let mut parent: Vec<usize> = (0..faces.len()).collect();

    let mut edge_users: HashMap<tm::EdgeID, Vec<usize>> = HashMap::new();
    for (index, info) in infos.iter().enumerate() {
        let Some(_) = info else { continue };
        for wire in faces.get(index).map(tm::Face::boundaries).unwrap_or_default() {
            for edge in wire.edge_iter() {
                let users = edge_users.entry(edge.id()).or_default();
                if !users.contains(&index) {
                    users.push(index);
                }
            }
        }
    }
    for users in edge_users.values() {
        for pair in users.windows(2) {
            let (Some(&left), Some(&right)) = (pair.first(), pair.get(1)) else { continue };
            let (Some(a), Some(b)) =
                (infos.get(left).and_then(Option::as_ref), infos.get(right).and_then(Option::as_ref))
            else {
                continue;
            };
            if coplanar(a, b, policy) {
                union(&mut parent, left, right);
            }
        }
    }

    let mut root_to_group: HashMap<usize, usize> = HashMap::new();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut group_of = vec![usize::MAX; faces.len()];
    for (index, info) in infos.iter().enumerate() {
        let Some(_) = info else { continue };
        let root = find(&mut parent, index);
        let group = *root_to_group.entry(root).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len().saturating_sub(1)
        });
        if let Some(members) = groups.get_mut(group) {
            members.push(index);
        }
        if let Some(slot) = group_of.get_mut(index) {
            *slot = group;
        }
    }

    let mut emitted = vec![false; faces.len()];
    let mut output: Vec<tm::Face> = Vec::with_capacity(faces.len());
    for index in 0..faces.len() {
        let group = group_of.get(index).copied().unwrap_or(usize::MAX);
        if group == usize::MAX {
            if let Some(face) = faces.get(index) {
                output.push(face.clone());
            }
            continue;
        }
        if emitted.get(index).copied().unwrap_or(false) {
            continue;
        }
        let Some(members) = groups.get(group) else { continue };
        for &member in members {
            if let Some(slot) = emitted.get_mut(member) {
                *slot = true;
            }
        }
        if members.len() <= 1 {
            if let Some(face) = faces.get(index) {
                output.push(face.clone());
            }
            continue;
        }
        match merge_group(&faces, members) {
            Some(merged) => output.push(merged),
            None => {
                for &member in members {
                    if let Some(face) = faces.get(member) {
                        output.push(face.clone());
                    }
                }
            }
        }
    }
    output.into_iter().collect()
}

fn planar_info(face: &tm::Face) -> Option<PlanarFace> {
    if !matches!(face.surface(), tm::Surface::Plane(_)) {
        return None;
    }
    let boundaries = face.boundaries();
    let outer = boundaries.first()?;
    let mut points: Vec<DVec3> = outer.edge_iter().map(|edge| to_dvec(edge.front().point())).collect();
    if points.len() < 3 {
        return None;
    }
    // Newell's normal of the oriented outer wire follows the face normal, including an inverted
    // face, and is stable on a planar loop with a collinear start.
    points.shrink_to_fit();
    let mut normal = DVec3::ZERO;
    for index in 0..points.len() {
        let current = *points.get(index)?;
        let next = *points.get((index + 1) % points.len())?;
        normal.x += (current.y - next.y) * (current.z + next.z);
        normal.y += (current.z - next.z) * (current.x + next.x);
        normal.z += (current.x - next.x) * (current.y + next.y);
    }
    if !normal.is_finite() || normal.length_squared() <= 1.0e-24 {
        return None;
    }
    let normal = normal.normalize();
    let offset = normal.dot(*points.first()?);
    Some(PlanarFace { normal, offset })
}

fn coplanar(a: &PlanarFace, b: &PlanarFace, policy: TolerancePolicy) -> bool {
    let dot = a.normal.dot(b.normal);
    if dot <= 0.0 {
        return false;
    }
    if a.normal.cross(b.normal).length() > policy.coplanar_angle {
        return false;
    }
    (a.offset - b.offset).abs() <= policy.coplanar_distance
}

fn merge_group(faces: &[tm::Face], members: &[usize]) -> Option<tm::Face> {
    let mut edges: HashMap<tm::EdgeID, EdgeState> = HashMap::new();
    for &member in members {
        let face = faces.get(member)?;
        for wire in face.boundaries() {
            for edge in wire.edge_iter() {
                let id = edge.id();
                match edges.remove(&id) {
                    None => {
                        edges.insert(id, EdgeState::Seen(edge.clone()));
                    }
                    Some(EdgeState::Seen(previous)) => {
                        if previous.orientation() == edge.orientation() {
                            edges.insert(id, EdgeState::Invalid);
                        } else {
                            edges.insert(id, EdgeState::Cancelled);
                        }
                    }
                    Some(EdgeState::Cancelled | EdgeState::Invalid) => {
                        edges.insert(id, EdgeState::Invalid);
                    }
                }
            }
        }
    }
    let mut kept: Vec<tm::Edge> = Vec::new();
    for state in edges.into_values() {
        match state {
            EdgeState::Seen(edge) => kept.push(edge),
            EdgeState::Cancelled => {}
            EdgeState::Invalid => return None,
        }
    }
    if kept.is_empty() {
        return None;
    }
    let total = kept.len();
    let mut outgoing: HashMap<tm::VertexID, Vec<tm::Edge>> = HashMap::new();
    let mut order: Vec<tm::VertexID> = Vec::new();
    for edge in kept {
        let from = edge.front().id();
        if !outgoing.contains_key(&from) {
            order.push(from);
        }
        outgoing.entry(from).or_default().push(edge);
    }
    let mut wires: Vec<tm::Wire> = Vec::new();
    let mut used = 0usize;
    for start in order {
        while let Some(bucket) = outgoing.get_mut(&start) {
            let Some(first) = bucket.pop() else { break };
            used += 1;
            let mut loop_edges = vec![first.clone()];
            let mut current = first.back().id();
            while current != start {
                let bucket = outgoing.get_mut(&current)?;
                let next = bucket.pop()?;
                used += 1;
                loop_edges.push(next.clone());
                current = next.back().id();
                if loop_edges.len() > total {
                    return None;
                }
            }
            wires.push(loop_edges.into_iter().collect::<tm::Wire>());
        }
    }
    if used != total || wires.is_empty() {
        return None;
    }
    let surface = faces.get(*members.first()?)?.oriented_surface();
    tm::Face::try_new(wires, surface).ok()
}

fn find(parent: &mut [usize], mut index: usize) -> usize {
    while let Some(&next) = parent.get(index) {
        if next == index {
            return index;
        }
        let grandparent = parent.get(next).copied().unwrap_or(next);
        if let Some(slot) = parent.get_mut(index) {
            *slot = grandparent;
        }
        index = grandparent;
    }
    index
}

fn union(parent: &mut [usize], left: usize, right: usize) {
    let left_root = find(parent, left);
    let right_root = find(parent, right);
    if left_root != right_root
        && let Some(slot) = parent.get_mut(right_root)
    {
        *slot = left_root;
    }
}

fn to_dvec(point: tm::Point3) -> DVec3 {
    DVec3::new(point.x, point.y, point.z)
}
