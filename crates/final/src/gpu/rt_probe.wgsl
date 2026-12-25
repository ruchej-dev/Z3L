enable wgpu_ray_query;

struct ProbeRay {
    origin: vec3<f32>,
    tmax: f32,
    direction: vec3<f32>,
    pad: u32,
};

struct ProbeHit {
    t: f32,
    instance: u32,
    instance_index: u32,
    template_index: u32,
    geometry: u32,
    primitive: u32,
    face: u32,
    front_face: u32,
    bary_u: f32,
    bary_v: f32,
    hit: u32,
    pad: u32,
};

@group(0) @binding(0)
var scene_tlas: acceleration_structure;

@group(0) @binding(1)
var<storage, read> rays: array<ProbeRay>;

@group(0) @binding(2)
var<storage, read_write> hits: array<ProbeHit>;

@group(0) @binding(3)
var<storage, read> rt_tables: array<u32>;

// [template_base, template_count, instance_base, instance_count] (Y85 combined table layout).
@group(0) @binding(4)
var<storage, read> params: array<u32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let index = id.x;
    if (index >= arrayLength(&rays)) {
        return;
    }
    let input = rays[index];
    var out: ProbeHit;
    out.t = 0.0;
    out.instance = 0u;
    out.instance_index = 0u;
    out.template_index = 0u;
    out.geometry = 0u;
    out.primitive = 0u;
    out.face = 0u;
    out.front_face = 0u;
    out.bary_u = 0.0;
    out.bary_v = 0.0;
    out.hit = 0u;
    out.pad = 0u;

    var query: ray_query;
    var ray: RayDesc;
    ray.flags = 0u;
    ray.cull_mask = 0xFFu;
    ray.tmin = 0.001;
    ray.tmax = input.tmax;
    ray.origin = input.origin;
    ray.dir = input.direction;

    rayQueryInitialize(&query, scene_tlas, ray);
    loop {
        if (!rayQueryProceed(&query)) {
            break;
        }
    }
    let intersection = rayQueryGetCommittedIntersection(&query);
    if (intersection.kind == RAY_QUERY_INTERSECTION_TRIANGLE) {
        out.hit = 1u;
        out.t = intersection.t;
        out.instance = intersection.instance_custom_data;
        out.instance_index = intersection.instance_index;
        out.geometry = intersection.geometry_index;
        out.primitive = intersection.primitive_index;
        out.front_face = select(0u, 1u, intersection.front_face);
        out.bary_u = intersection.barycentrics.x;
        out.bary_v = intersection.barycentrics.y;
        let instance = intersection.instance_custom_data;
        if (instance < params[3]) {
            let template_id = rt_tables[params[2] + instance];
            out.template_index = template_id;
            if (template_id < params[1]) {
                let info = params[0] + template_id * 4u;
                let map_start = rt_tables[info];
                let primitive_count = rt_tables[info + 1u];
                let geometry_count = rt_tables[info + 2u];
                if (intersection.geometry_index == 0u
                    && geometry_count != 0u
                    && intersection.primitive_index < primitive_count)
                {
                    out.face = rt_tables[map_start + intersection.primitive_index];
                }
            }
        }
    }
    hits[index] = out;
}
