struct SourceVertex {
    position: vec4<f32>,
    joints: vec4<u32>,
    weights: vec4<f32>,
}

struct SurfaceSample {
    triangle: vec4<u32>,
    barycentric_layer: vec4<f32>,
    scatter_phase: vec4<f32>,
}

struct Parameters {
    color: vec4<f32>,
    center_integrity: vec4<f32>,
    // delta time, scatter radius, fraction of mist samples
    simulation: vec4<f32>,
    // sigma, opacity, response time, inertia
    body: vec4<f32>,
    mist: vec4<f32>,
    // amplitude and phase for each layer
    turbulence: vec4<f32>,
}

struct Particle {
    position_sigma: vec4<f32>,
    color: vec4<f32>,
    velocity: vec4<f32>,
    previous_goal: vec4<f32>,
}

@group(0) @binding(0) var<storage, read> vertices: array<SourceVertex>;
@group(0) @binding(1) var<storage, read> anchors: array<SurfaceSample>;
@group(0) @binding(2) var<storage, read> joints: array<mat4x4<f32>>;
@group(0) @binding(3) var<storage, read_write> skinned: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> particles: array<Particle>;
@group(0) @binding(5) var<uniform> params: Parameters;

@compute @workgroup_size(64)
fn skin(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= arrayLength(&vertices)) { return; }
    let v = vertices[id.x];
    let m = joints[v.joints.x] * v.weights.x
          + joints[v.joints.y] * v.weights.y
          + joints[v.joints.z] * v.weights.z
          + joints[v.joints.w] * v.weights.w;
    skinned[id.x] = m * v.position;
}

@compute @workgroup_size(64)
fn advance(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= arrayLength(&anchors)) { return; }
    let anchor = anchors[i];
    let tri = anchor.triangle;
    let w = anchor.barycentric_layer;
    let surface = skinned[tri.x].xyz * w.x + skinned[tri.y].xyz * w.y + skinned[tri.z].xyz * w.z;
    let dispersed = params.center_integrity.xyz + params.simulation.y * anchor.scatter_phase.xyz;
    let is_mist = w.w < params.simulation.z;
    let layer = select(params.body, params.mist, is_mist);
    let wave = select(params.turbulence.xy, params.turbulence.zw, is_mist);
    let tau = 6.283185307179586;
    let phase = wave.y + tau * anchor.scatter_phase.w;
    let drift = wave.x * sin(vec3(phase) + anchor.scatter_phase.xyz * tau);
    let goal = mix(dispersed, surface, params.center_integrity.w) + drift;

    // A new storage buffer is zero-initialized. Start at this frame's goal,
    // never at the world origin, including when a hidden avatar returns.
    let old = particles[i];
    var position = goal;
    var velocity = vec3(0.0);
    if (old.previous_goal.w != 0.0) {
        // Translate the non-inertial part with the anchor. Integrate the residual
        // as a critically damped spring analytically rather than Euler stepping.
        let offset = (old.position_sigma.xyz - old.previous_goal.xyz)
                   + layer.w * (old.previous_goal.xyz - goal);
        let dt = params.simulation.x;
        let omega = 1.0 / layer.z;
        let decay = exp(-omega * dt);
        let slope = old.velocity.xyz + omega * offset;
        position = goal + (offset + slope * dt) * decay;
        velocity = (old.velocity.xyz - slope * (dt * omega)) * decay;
    }
    particles[i] = Particle(vec4(position, layer.x), vec4(params.color.rgb, params.color.a * layer.y),
                            vec4(velocity, 0.0), vec4(goal, 1.0));
}
