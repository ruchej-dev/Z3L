enable wgpu_ray_query;

struct ProbeResult {
    t: f32,
    primitive_index: u32,
    instance_custom_data: u32,
    hit: u32,
};

@group(0) @binding(0)
var scene_tlas: acceleration_structure;

@group(0) @binding(1)
var<storage, read_write> result: ProbeResult;

@compute @workgroup_size(1)
fn main() {
    var query: ray_query;
    var ray: RayDesc;
    ray.flags = 0u;
    ray.cull_mask = 0xFFu;
    ray.tmin = 0.001;
    ray.tmax = 100.0;
    ray.origin = vec3<f32>(0.0, 0.0, 1.0);
    ray.dir = vec3<f32>(0.0, 0.0, -1.0);

    rayQueryInitialize(&query, scene_tlas, ray);
    loop {
        if (!rayQueryProceed(&query)) {
            break;
        }
    }
    let intersection = rayQueryGetCommittedIntersection(&query);
    result.hit = select(0u, 1u, intersection.kind == RAY_QUERY_INTERSECTION_TRIANGLE);
    result.t = intersection.t;
    result.primitive_index = intersection.primitive_index;
    result.instance_custom_data = intersection.instance_custom_data;
}
