// The hardware ray-query traversal of the integrator (Y85).
//
// This file replaces the software BVH block of `shader.wgsl` when the device enables
// `EXPERIMENTAL_RAY_QUERY`: the same `trace()` and `trace_any_hit()` contract, answered by a BLAS
// per geometry template and a TLAS over every placement (Y84). The integrator, materials, NEE/MIS,
// analytic lights, portals and spheres are untouched; a ray query meets only the triangles in the
// acceleration structures, and the hit is mapped back to the existing `Face` record and interpolated
// with its barycentrics, exactly as the software intersection did.
//
// Every geometry is `OPAQUE` in wgpu 30.0.2, so glass cannot be skipped by candidate traversal; the
// shadow-pane loop keeps its repeated closest-hit structure and asks this same `trace()` (Y86).
// Camera-hidden faces (`decline`) are skipped by advancing `tmin` past the refused hit rather than by
// changing the BLAS.

@group(2) @binding(0) var scene_tlas: acceleration_structure;
@group(2) @binding(1) var<storage, read> rt_tables: array<u32>;

// The smallest step past a declined or unmapped hit, growing with distance so a far hit does not
// re-meet the same triangle at f32 precision.
fn rt_advance(t: f32) -> f32 {
    return t + max(t * 1.0e-5, 1.0e-3);
}

fn rt_miss() -> Hit {
    var miss: Hit;
    miss.t = -1.0;
    miss.normal = vec3<f32>(0.0);
    miss.geometric = vec3<f32>(0.0);
    miss.face = 0u;
    miss.instance = 0u;
    return miss;
}

// The nearest acceleration-structure hit mapped to the same `Hit` contract as the software BVH.
fn trace(ray: Ray, t_max: f32, decline: bool) -> Hit {
    if (camera.counts.y == 0u || camera.rt.y == 0u || camera.rt.w == 0u) {
        return rt_miss();
    }
    var tmin = T_MIN;
    loop {
        if (tmin >= t_max) {
            return rt_miss();
        }
        var query: ray_query;
        var desc: RayDesc;
        desc.flags = 0u;
        desc.cull_mask = 0xFFu;
        desc.tmin = tmin;
        desc.tmax = t_max;
        desc.origin = ray.origin;
        desc.dir = ray.direction;
        rayQueryInitialize(&query, scene_tlas, desc);
        loop {
            if (!rayQueryProceed(&query)) {
                break;
            }
        }
        let intersection = rayQueryGetCommittedIntersection(&query);
        if (intersection.kind != RAY_QUERY_INTERSECTION_TRIANGLE) {
            return rt_miss();
        }
        let key = intersection.instance_custom_data;
        if (key >= camera.rt.w) {
            tmin = rt_advance(intersection.t);
            continue;
        }
        let template_id = rt_tables[camera.rt.z + key];
        if (template_id >= camera.rt.y) {
            tmin = rt_advance(intersection.t);
            continue;
        }
        let info = camera.rt.x + template_id * 4u;
        let map_start = rt_tables[info];
        let primitive_count = rt_tables[info + 1u];
        let geometry_count = rt_tables[info + 2u];
        if (intersection.geometry_index != 0u
            || geometry_count == 0u
            || intersection.primitive_index >= primitive_count)
        {
            tmin = rt_advance(intersection.t);
            continue;
        }
        let face_index = rt_tables[map_start + intersection.primitive_index];
        if (face_index >= camera.counts.x) {
            tmin = rt_advance(intersection.t);
            continue;
        }
        if (decline && faces[face_index].flags.x != 0u) {
            tmin = rt_advance(intersection.t);
            continue;
        }
        let face = world_face(face_index, key);
        let u = intersection.barycentrics.x;
        let v = intersection.barycentrics.y;
        let edge1 = face.b.xyz - face.a.xyz;
        let edge2 = face.c.xyz - face.a.xyz;
        var geometric = safe_normalize(cross(edge1, edge2));
        var normal = geometric;
        let shade = face.normal_a.xyz * (1.0 - u - v) + face.normal_b.xyz * u + face.normal_c.xyz * v;
        if (dot(shade, shade) > 1.0e-12) {
            normal = safe_normalize(shade);
        }
        if (dot(normal, ray.direction) > 0.0) {
            normal = -normal;
        }
        if (dot(geometric, ray.direction) > 0.0) {
            geometric = -geometric;
        }
        var hit: Hit;
        hit.t = intersection.t;
        hit.normal = normal;
        hit.geometric = geometric;
        hit.face = face_index;
        hit.instance = key;
        return hit;
    }
    return rt_miss();
}

// Whether the segment meets any triangle before `t_max`: the opaque shadow path of `visibility()`.
// The BVH stored every face, including camera-hidden ones, because a hidden shell still casts its
// shadow. All geometry is `OPAQUE`, so one committed closest-hit answers the any-hit question.
fn trace_any_hit(ray: Ray, t_max: f32) -> bool {
    if (camera.counts.y == 0u || camera.rt.y == 0u || camera.rt.w == 0u || !(t_max > T_MIN)) {
        return false;
    }
    var query: ray_query;
    var desc: RayDesc;
    desc.flags = 0u;
    desc.cull_mask = 0xFFu;
    desc.tmin = T_MIN;
    desc.tmax = t_max;
    desc.origin = ray.origin;
    desc.dir = ray.direction;
    rayQueryInitialize(&query, scene_tlas, desc);
    loop {
        if (!rayQueryProceed(&query)) {
            break;
        }
    }
    let intersection = rayQueryGetCommittedIntersection(&query);
    if (intersection.kind != RAY_QUERY_INTERSECTION_TRIANGLE) {
        return false;
    }
    let key = intersection.instance_custom_data;
    if (key >= camera.rt.w) {
        return false;
    }
    let template_id = rt_tables[camera.rt.z + key];
    if (template_id >= camera.rt.y) {
        return false;
    }
    let info = camera.rt.x + template_id * 4u;
    return intersection.geometry_index == 0u
        && rt_tables[info + 2u] != 0u
        && intersection.primitive_index < rt_tables[info + 1u];
}
