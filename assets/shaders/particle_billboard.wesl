import bevy_render::view::View;

struct Particle {
    position_sigma: vec4<f32>,
    color: vec4<f32>,
    velocity: vec4<f32>,
    previous_goal: vec4<f32>,
}

@group(0) @binding(0) var<uniform> view: View;
@group(1) @binding(0) var<storage, read> particles: array<Particle>;

struct DepthKey {
    z: f32,
    index: u32,
}

@group(1) @binding(1) var<storage, read> keys: array<DepthKey>;
@group(2) @binding(0) var<storage, read_write> sorted: array<DepthKey>;
@group(2) @binding(1) var<uniform> pass_width: vec4<u32>;

// All billboards are parallel to the view plane. More negative view-space Z
// is farther away. Equal depths use the stable primitive/sample order.
fn precedes(a: DepthKey, b: DepthKey) -> bool {
    return a.z < b.z || (a.z == b.z && a.index < b.index);
}

@compute @workgroup_size(64)
fn order_particles(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    let n = arrayLength(&particles);
    if (i >= n) { return; }
    let width = pass_width.x;
    if (width == 0u) {
        let p = particles[i].position_sigma.xyz;
        let z = (view.view_from_world * vec4(p, 1.0)).z;
        sorted[i] = DepthKey(z, i);
        return;
    }

    // Parallel merge: own rank plus the lower bound in the other sorted run.
    // A partial final pair needs neither padding nor a sentinel particle.
    let start = (i / (2u * width)) * (2u * width);
    let middle = min(start + width, n);
    let left = i < middle;
    let own = select(middle, start, left);
    let other = select(start, middle, left);
    let key = keys[i];
    var low = other;
    var high = select(middle, min(start + 2u * width, n), left);
    while (low < high) {
        let mid = (low + high) / 2u;
        if (precedes(keys[mid], key)) {
            low = mid + 1u;
        } else {
            high = mid;
        }
    }
    sorted[start + (i - own) + (low - other)] = key;
}

struct Billboard {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) offset_sigma: vec2<f32>,
    @location(1) color: vec4<f32>,
}

@vertex
fn vertex(@builtin(vertex_index) corner: u32, @builtin(instance_index) rank: u32) -> Billboard {
    let i = keys[rank].index;
    let p = particles[i].position_sigma;
    // A four-vertex triangle strip truncated at three standard deviations.
    let offset = vec2(f32(corner & 1u), f32(corner >> 1u)) * 6.0 - vec2(3.0);
    let right = view.world_from_view[0].xyz;
    let up = view.world_from_view[1].xyz;
    let world_position = p.xyz + (right * offset.x + up * offset.y) * p.w;
    return Billboard(view.clip_from_world * vec4(world_position, 1.0), offset, particles[i].color);
}

@fragment
fn fragment(input: Billboard) -> @location(0) vec4<f32> {
    let radius_squared = dot(input.offset_sigma, input.offset_sigma);
    if (radius_squared > 9.0) { discard; }
    let alpha = input.color.a * exp(-0.5 * radius_squared);
    return vec4(input.color.rgb * alpha, alpha);
}
