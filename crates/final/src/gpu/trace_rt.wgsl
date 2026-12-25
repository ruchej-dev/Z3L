// The hardware ray-query traversal of the integrator (Y85, Y86).
//
// This file replaces the software BVH block of `shader.wgsl` when the device enables
// `EXPERIMENTAL_RAY_QUERY`: the same `trace()`, `trace_any_hit()` and `visibility_transport()`
// contract, answered by a BLAS per geometry template and a TLAS over every placement (Y84). The
// integrator, materials, NEE/MIS, analytic lights, portals and spheres are untouched; a ray query
// meets only the triangles in the acceleration structures, and the hit is mapped back to the
// existing `Face` record and interpolated with its barycentrics, exactly as the software intersection
// did.
//
// Every geometry is `OPAQUE` in wgpu 30.0.2, so a transparent pane cannot be skipped by candidate
// traversal. An opaque scene (`scene_flags.x == 0`) asks the shadow question once with
// `RAY_FLAG_TERMINATE_ON_FIRST_HIT`; a scene with glass asks repeated closest-hit queries along one
// ray, advancing `tmin` past each interface and pricing Fresnel and Beer-Lambert absorption as the
// software loop does (Y86). Camera-hidden faces (`decline`) are skipped by advancing `tmin` past the
// refused hit rather than by changing the BLAS.

@group(2) @binding(0) var scene_tlas: acceleration_structure;
@group(2) @binding(1) var<storage, read> rt_tables: array<u32>;

// The smallest step past a declined or unresolved hit, growing with distance so a far hit does not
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

// The nearest valid acceleration-structure hit at or after `tmin`, mapped to the same `Hit` contract
// as the software BVH. `decline` skips camera-hidden faces by retrying past them.
fn rt_closest(ray: Ray, tmin_start: f32, t_max: f32, decline: bool) -> Hit {
    if (camera.counts.y == 0u || camera.rt.y == 0u || camera.rt.w == 0u) {
        return rt_miss();
    }
    var tmin = tmin_start;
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

// The nearest acceleration-structure hit mapped to the same `Hit` contract as the software BVH.
fn trace(ray: Ray, t_max: f32, decline: bool) -> Hit {
    return rt_closest(ray, T_MIN, t_max, decline);
}

// Whether the segment meets any triangle before `t_max`: the opaque shadow path of `visibility()`.
// The BVH stored every face, including camera-hidden ones, because a hidden shell still casts its
// shadow. All geometry is `OPAQUE`, so a single `RAY_FLAG_TERMINATE_ON_FIRST_HIT` query answers the
// any-hit question without resolving the nearest hit (Y86).
fn trace_any_hit(ray: Ray, t_max: f32) -> bool {
    if (camera.counts.y == 0u || camera.rt.y == 0u || camera.rt.w == 0u || !(t_max > T_MIN)) {
        return false;
    }
    var tmin = T_MIN;
    loop {
        if (tmin >= t_max) {
            return false;
        }
        var query: ray_query;
        var desc: RayDesc;
        desc.flags = RAY_FLAG_TERMINATE_ON_FIRST_HIT;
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
            return false;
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
        return true;
    }
    return false;
}

// The RT visibility path (Y86): an opaque scene asks one terminate-on-first-hit query; a scene with
// glass walks one fixed ray with repeated closest-hit queries, advancing `tmin` past each interface
// instead of moving the origin, so a pane cannot re-meet its own triangle at f32 precision. The
// Fresnel/absorption accumulation is the same model as the software loop.
fn visibility_transport(
    origin: vec3<f32>,
    direction: vec3<f32>,
    distance: f32,
    inside: bool,
    absorption: vec3<f32>,
) -> vec3<f32> {
    var through = vec3<f32>(1.0);
    if (!(distance > T_MIN)) {
        return through;
    }
    let ray = make_ray(origin, direction);
    if (camera.scene_flags.x == 0u) {
        return select(through, vec3<f32>(0.0), trace_any_hit(ray, distance));
    }
    var within = inside;
    var tint = absorption;
    var scale = 1.0;
    var travelled = 0.0;
    var tmin = T_MIN;
    for (var step = 0u; step < 32u; step = step + 1u) {
        if (!(distance > tmin)) {
            return through;
        }
        let hit = rt_closest(ray, tmin, distance, false);
        if (hit.t <= 0.0) {
            return through;
        }
        let segment = max(hit.t - travelled, 0.0);
        if (within) {
            through = through * exp(-tint * segment * scale);
        }
        let position = origin + ray.direction * hit.t;
        let face = hit_face(hit);
        let material = material_of(face, position);
        if (!is_pane(material)) {
            return vec3<f32>(0.0);
        }
        let cosine = clamp(-dot(hit.normal, ray.direction), 0.0, 1.0);
        let reflectance = fresnel_dielectric_rgb(cosine, material, false);
        through = through * material.transmission * (vec3<f32>(1.0) - reflectance);
        if (!within) {
            tint = material.absorption;
            let ratio = max(material.ior, 1.0);
            let sin2 = max(1.0 - cosine * cosine, 0.0) / (ratio * ratio);
            let cos_t = sqrt(max(1.0 - sin2, 1.0e-8));
            scale = cosine / max(cos_t, 1.0e-6);
        }
        within = !within;
        travelled = hit.t;
        tmin = rt_advance(hit.t);
    }
    return vec3<f32>(0.0);
}
