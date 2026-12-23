mod order;
use super::{
    Frame, Instance, ParticleMesh, SurfaceKey, WORKGROUP,
    bake::{Sample, Vertex},
};
use bevy::{
    app::SubApp,
    asset::LoadState,
    camera::{MainPassResolutionOverride, Viewport, visibility::RenderLayers},
    core_pipeline::{
        core_3d::main_transparent_pass_3d,
        schedule::{Core3d, Core3dSystems},
    },
    diagnostic::FrameCount,
    prelude::*,
    render::{
        Render, RenderStartup, RenderSystems,
        camera::ExtractedCamera,
        render_resource::{
            BindGroup, BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries,
            BlendState, Buffer, BufferDescriptor, BufferInitDescriptor, BufferUsages,
            CachedComputePipelineId, CachedPipelineState, CachedRenderPipelineId, ColorTargetState,
            ColorWrites, CompareFunction, ComputePassDescriptor, ComputePipelineDescriptor,
            DepthStencilState, FragmentState, MultisampleState, PipelineCache, PrimitiveState,
            PrimitiveTopology, RenderPassDescriptor, RenderPipelineDescriptor, ShaderStages,
            ShaderType, StoreOp, TextureFormat, VertexState,
            binding_types::{storage_buffer, storage_buffer_read_only, uniform_buffer},
        },
        renderer::{
            RenderContext, RenderDevice, RenderGraph, RenderGraphSystems, RenderQueue, ViewQuery,
        },
        view::{ViewDepthStencilTexture, ViewTarget, ViewUniform, ViewUniformOffset, ViewUniforms},
    },
    shader::ShaderCacheError,
};
use bytemuck::{Pod, Zeroable, bytes_of, cast_slice};
use order::ViewBatch;
use roundo_user_config::{ParticleConfig, ParticleLayerConfig};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

pub(super) fn install(app: &mut SubApp) {
    app.add_systems(RenderStartup, init)
        .add_systems(Render, prepare.in_set(RenderSystems::PrepareBindGroups))
        // One simulation per frame, not per camera.
        .add_systems(RenderGraph, simulate.in_set(RenderGraphSystems::Begin))
        .add_systems(
            Core3d,
            draw.in_set(Core3dSystems::MainPass)
                .before(main_transparent_pass_3d)
                .after(bevy::core_pipeline::core_3d::main_opaque_pass_3d),
        );
}

#[derive(Clone, Copy, Pod, Zeroable, ShaderType)]
#[repr(C)]
pub(super) struct Parameters {
    color: Vec4,
    center_integrity: Vec4,
    simulation: Vec4,
    body: Vec4,
    mist: Vec4,
    turbulence: Vec4,
}

impl Parameters {
    pub(super) fn new(
        config: &ParticleConfig,
        time: &Time,
        integrity: crate::VisualIntegrity,
        center: Vec3,
        color: LinearRgba,
    ) -> Self {
        let layer =
            |p: ParticleLayerConfig| Vec4::new(p.sigma, p.opacity, p.response_seconds, p.inertia);
        let phase = |hz: f32| {
            (time.elapsed_secs_f64() * f64::from(hz)).fract() as f32 * std::f32::consts::TAU
        };
        Self {
            color: color.to_vec4(),
            center_integrity: center.extend(integrity.into()),
            simulation: Vec4::new(
                time.delta_secs(),
                config.scatter_radius,
                config.mist_fraction,
                0.0,
            ),
            body: layer(config.body),
            mist: layer(config.mist),
            turbulence: Vec4::new(
                config.body.turbulence,
                phase(config.body.frequency_hz),
                config.mist.turbulence,
                phase(config.mist.frequency_hz),
            ),
        }
    }
}

// Matches Particle in both shaders: position/sigma, color, velocity, previous goal.
pub(super) type ParticleState = [Vec4; 4];

#[derive(Resource)]
struct Pipelines {
    compute_layout: BindGroupLayoutDescriptor,
    view_layout: BindGroupLayoutDescriptor,
    particle_layout: BindGroupLayoutDescriptor,
    order_layout: BindGroupLayoutDescriptor,
    order: CachedComputePipelineId,
    compute: Handle<Shader>,
    billboard: Handle<Shader>,
    skin: CachedComputePipelineId,
    advance: CachedComputePipelineId,
    draw: HashMap<(TextureFormat, u32), CachedRenderPipelineId>,
}

#[derive(Resource, Default)]
struct GpuFrame {
    surfaces: Vec<SharedBuffers>,
    simulations: HashMap<SurfaceKey, Simulation>,
    batches: HashMap<Entity, ViewBatch>,
    view: Option<BindGroup>,
    simulated: bool,
    compiled_views: usize,
}

struct SharedBuffers {
    source: Weak<ParticleMesh>,
    vertices: Buffer,
    samples: Buffer,
}

struct Simulation {
    joints: Buffer,
    parameters: Buffer,
    compute: BindGroup,
    particles: Buffer,
}

fn init(mut commands: Commands, assets: Res<AssetServer>, cache: Res<PipelineCache>) {
    let compute = assets.load("shaders/particle_simulation.wesl");
    let billboard: Handle<Shader> = assets.load("shaders/particle_billboard.wesl");
    let compute_layout = BindGroupLayoutDescriptor::new(
        "particle simulation",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                storage_buffer_read_only::<Vertex>(false),
                storage_buffer_read_only::<Sample>(false),
                storage_buffer_read_only::<Mat4>(false),
                storage_buffer::<Vec4>(false),
                storage_buffer::<ParticleState>(false),
                uniform_buffer::<Parameters>(false),
            ),
        ),
    );
    let compile = |entry: &'static str| {
        cache.queue_compute_pipeline(ComputePipelineDescriptor {
            label: Some(entry.into()),
            layout: vec![compute_layout.clone()],
            shader: compute.clone(),
            entry_point: Some(entry.into()),
            ..Default::default()
        })
    };
    let stages = ShaderStages::VERTEX | ShaderStages::COMPUTE;
    let view_layout = BindGroupLayoutDescriptor::new(
        "particle view",
        &BindGroupLayoutEntries::single(stages, uniform_buffer::<ViewUniform>(true)),
    );
    let particle_layout = BindGroupLayoutDescriptor::new(
        "particle billboards",
        &BindGroupLayoutEntries::sequential(
            stages,
            (
                storage_buffer_read_only::<ParticleState>(false),
                storage_buffer_read_only::<UVec2>(false),
            ),
        ),
    );
    let order_layout = BindGroupLayoutDescriptor::new(
        "particle order",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::COMPUTE,
            (
                storage_buffer::<UVec2>(false),
                uniform_buffer::<UVec4>(true),
            ),
        ),
    );
    let order = cache.queue_compute_pipeline(ComputePipelineDescriptor {
        label: Some("particle depth ordering".into()),
        layout: vec![
            view_layout.clone(),
            particle_layout.clone(),
            order_layout.clone(),
        ],
        shader: billboard.clone(),
        entry_point: Some("order_particles".into()),
        ..Default::default()
    });
    commands.insert_resource(Pipelines {
        skin: compile("skin"),
        advance: compile("advance"),
        compute_layout,
        view_layout,
        particle_layout,
        order_layout,
        order,
        compute,
        billboard,
        draw: HashMap::new(),
    });
    // RenderStartup also runs after device recovery: discard all old device buffers.
    commands.insert_resource(GpuFrame::default());
}

impl Pipelines {
    fn prepare_view(&mut self, cache: &PipelineCache, format: TextureFormat, samples: u32) {
        self.draw.entry((format, samples)).or_insert_with(|| {
            cache.queue_render_pipeline(RenderPipelineDescriptor {
                label: Some("particle billboards".into()),
                layout: vec![self.view_layout.clone(), self.particle_layout.clone()],
                vertex: VertexState {
                    shader: self.billboard.clone(),
                    entry_point: Some("vertex".into()),
                    ..Default::default()
                },
                primitive: PrimitiveState {
                    topology: PrimitiveTopology::TriangleStrip,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(DepthStencilState {
                    format: TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(CompareFunction::GreaterEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: MultisampleState {
                    count: samples,
                    ..Default::default()
                },
                fragment: Some(FragmentState {
                    shader: self.billboard.clone(),
                    entry_point: Some("fragment".into()),
                    targets: vec![Some(ColorTargetState {
                        format,
                        blend: Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: ColorWrites::ALL,
                    })],
                    ..Default::default()
                }),
                ..Default::default()
            })
        });
    }
}

impl SharedBuffers {
    fn upload(device: &RenderDevice, mesh: &Arc<ParticleMesh>) -> Self {
        let storage = |label, contents| {
            device.create_buffer_with_data(&BufferInitDescriptor {
                label: Some(label),
                contents,
                usage: BufferUsages::STORAGE,
            })
        };
        Self {
            source: Arc::downgrade(mesh),
            vertices: storage("particle bind pose", cast_slice(&mesh.source.vertices)),
            samples: storage("particle surface samples", cast_slice(&mesh.samples)),
        }
    }
}

impl Simulation {
    fn new(
        device: &RenderDevice,
        cache: &PipelineCache,
        pipelines: &Pipelines,
        shared: &SharedBuffers,
        instance: &Instance,
    ) -> Self {
        let buffer = |label, size: usize, usage| {
            device.create_buffer(&BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage,
                mapped_at_creation: false,
            })
        };
        let joints = buffer(
            "particle joints",
            size_of_val(instance.matrices.as_slice()),
            BufferUsages::STORAGE | BufferUsages::COPY_DST,
        );
        let parameters = buffer(
            "particle parameters",
            size_of::<Parameters>(),
            BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        );
        let positions = buffer(
            "skinned positions",
            instance.mesh.source.vertices.len() * size_of::<Vec4>(),
            BufferUsages::STORAGE,
        );
        let particles = buffer(
            "particle state",
            instance.mesh.samples.len() * size_of::<ParticleState>(),
            BufferUsages::STORAGE | BufferUsages::COPY_SRC,
        );
        let compute = device.create_bind_group(
            Some("particle simulation"),
            &cache.get_bind_group_layout(&pipelines.compute_layout),
            &BindGroupEntries::sequential((
                shared.vertices.as_entire_binding(),
                shared.samples.as_entire_binding(),
                joints.as_entire_binding(),
                positions.as_entire_binding(),
                particles.as_entire_binding(),
                parameters.as_entire_binding(),
            )),
        );
        Self {
            joints,
            parameters,
            compute,
            particles,
        }
    }
}

fn prepare(
    mut gpu: ResMut<GpuFrame>,
    frame: Res<Frame>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut pipelines: ResMut<Pipelines>,
    cache: Res<PipelineCache>,
    views: Query<(
        Entity,
        &ViewTarget,
        &Msaa,
        Has<Camera3d>,
        Option<&RenderLayers>,
    )>,
    uniforms: Res<ViewUniforms>,
) {
    let gpu = &mut *gpu;
    gpu.batches.retain(|camera, _| views.contains(*camera));
    for (camera, target, msaa, is_3d, layers) in &views {
        pipelines.prepare_view(&cache, target.main_texture_format(), msaa.samples());
        if !is_3d {
            gpu.batches.remove(&camera);
            continue;
        }
        let visible = frame.visible(layers.unwrap_or_default());
        let count = visible
            .clone()
            .map(|(_, i)| i.mesh.samples.len())
            .sum::<usize>();
        if count == 0 {
            gpu.batches.remove(&camera);
            continue;
        }
        let count = u32::try_from(count).expect("particle draw exceeds instance index range");
        if gpu
            .batches
            .get(&camera)
            .is_none_or(|batch| batch.count != count)
        {
            gpu.batches.insert(
                camera,
                ViewBatch::new(count, &device, &queue, &cache, &pipelines),
            );
        }
        let batch = gpu
            .batches
            .get_mut(&camera)
            .expect("prepared particle batch");
        batch.sources.clear();
        batch.sources.extend(visible.map(|(&key, _)| key));
    }
    gpu.simulated = false;
    gpu.simulations
        .retain(|entity, _| frame.0.contains_key(entity));
    gpu.surfaces.retain(|s| s.source.strong_count() != 0);
    if frame.0.is_empty() {
        return;
    }
    gpu.view = uniforms.uniforms.binding().map(|binding| {
        device.create_bind_group(
            Some("particle view"),
            &cache.get_bind_group_layout(&pipelines.view_layout),
            &BindGroupEntries::single(binding),
        )
    });
    for (&entity, instance) in &frame.0 {
        let sim = gpu.simulations.entry(entity).or_insert_with(|| {
            let shared = if let Some(index) = gpu
                .surfaces
                .iter()
                .position(|s| s.source.as_ptr() == Arc::as_ptr(&instance.mesh))
            {
                &gpu.surfaces[index]
            } else {
                gpu.surfaces
                    .push(SharedBuffers::upload(&device, &instance.mesh));
                gpu.surfaces.last().unwrap()
            };
            Simulation::new(&device, &cache, &pipelines, shared, instance)
        });
        queue.write_buffer(&sim.joints, 0, cast_slice(&instance.matrices));
        queue.write_buffer(&sim.parameters, 0, bytes_of(&instance.parameters));
    }
}

fn simulate(
    mut gpu: ResMut<GpuFrame>,
    frame: Res<Frame>,
    pipelines: Res<Pipelines>,
    cache: Res<PipelineCache>,
    server: Res<AssetServer>,
    mut context: RenderContext,
) {
    let mut ready = !pipelines.draw.is_empty();
    for state in [pipelines.skin, pipelines.advance, pipelines.order]
        .map(|id| cache.get_compute_pipeline_state(id))
        .into_iter()
        .chain(
            pipelines
                .draw
                .values()
                .map(|&id| cache.get_render_pipeline_state(id)),
        )
    {
        match state {
            CachedPipelineState::Ok(_) => {}
            CachedPipelineState::Queued
            | CachedPipelineState::Creating(_)
            | CachedPipelineState::Err(
                ShaderCacheError::ShaderNotLoaded(_)
                | ShaderCacheError::ShaderImportNotYetAvailable,
            ) => ready = false,
            CachedPipelineState::Err(error) => {
                panic!("particle shader compilation failed: {error}")
            }
        }
    }
    if !ready {
        for shader in [&pipelines.compute, &pipelines.billboard] {
            if let Some(LoadState::Failed(error)) = server.get_load_state(shader.id()) {
                panic!("particle shader {:?}: {error}", shader.path());
            }
        }
    } else if gpu.compiled_views != pipelines.draw.len() {
        gpu.compiled_views = pipelines.draw.len();
        info!(
            "Particle pipelines ready: skin, advance, order_particles, {} billboard variants",
            gpu.compiled_views
        );
    }
    if frame.0.is_empty() {
        return;
    }
    let (Some(skin), Some(advance)) = (
        cache.get_compute_pipeline(pipelines.skin),
        cache.get_compute_pipeline(pipelines.advance),
    ) else {
        return;
    };
    let mut pass = context
        .command_encoder()
        .begin_compute_pass(&ComputePassDescriptor {
            label: Some("skin and advance particle avatars"),
            timestamp_writes: None,
        });
    for (entity, instance) in &frame.0 {
        pass.set_bind_group(0, &gpu.simulations[entity].compute, &[]);
        pass.set_pipeline(skin);
        pass.dispatch_workgroups(
            (instance.mesh.source.vertices.len() as u32).div_ceil(WORKGROUP),
            1,
            1,
        );
        pass.set_pipeline(advance);
        pass.dispatch_workgroups(
            (instance.mesh.samples.len() as u32).div_ceil(WORKGROUP),
            1,
            1,
        );
    }
    gpu.simulated = true;
}

fn draw(
    view: ViewQuery<(
        &ViewTarget,
        &ViewDepthStencilTexture,
        &ViewUniformOffset,
        &ExtractedCamera,
        &Msaa,
        Option<&MainPassResolutionOverride>,
    )>,
    frame: Res<FrameCount>,
    gpu: Res<GpuFrame>,
    pipelines: Res<Pipelines>,
    cache: Res<PipelineCache>,
    mut context: RenderContext,
) {
    if !gpu.simulated {
        return;
    }
    let view_entity = view.entity();
    let Some(batch) = gpu.batches.get(&view_entity) else {
        return;
    };
    let (target, depth, offset, camera, msaa, resolution) = view.into_inner();
    let id = pipelines.draw[&(target.main_texture_format(), msaa.samples())];
    let (Some(pipeline), Some(sort), Some(group)) = (
        cache.get_render_pipeline(id),
        cache.get_compute_pipeline(pipelines.order),
        &gpu.view,
    ) else {
        return;
    };
    let ordered = batch.order(&mut context, sort, group, offset.offset, &gpu.simulations);
    let attachments = [Some(target.get_color_attachment())];
    let mut pass = context.begin_tracked_render_pass(RenderPassDescriptor {
        label: Some("particle billboards"),
        color_attachments: &attachments,
        depth_stencil_attachment: Some(depth.get_attachment(StoreOp::Store)),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_render_pipeline(pipeline);
    pass.set_bind_group(0, group, &[offset.offset]);
    if let Some(viewport) =
        Viewport::from_viewport_and_override(camera.viewport.as_ref(), resolution)
    {
        pass.set_camera_viewport(&viewport);
    }
    pass.set_bind_group(1, ordered, &[]);
    pass.draw(0..4, 0..batch.count);
    trace!(
        "Particle draw encoded: frame={}, view={view_entity}, samples={}, sources={:?}",
        frame.0, batch.count, batch.sources
    );
}
