//! Merge every visible surface into one depth-ordered draw for this camera.
use super::*;
use bevy::render::render_resource::DynamicUniformBuffer;

pub(super) struct ViewBatch {
    pub count: u32,
    // Only the allocation is reusable by count. An equally sized replacement
    // avatar must still supply every byte of the next draw.
    pub sources: Vec<SurfaceKey>,
    particles: Buffer,
    inputs: [BindGroup; 2],
    outputs: [BindGroup; 2],
    offsets: Vec<u32>,
}

impl ViewBatch {
    pub fn new(
        count: u32,
        device: &RenderDevice,
        queue: &RenderQueue,
        cache: &PipelineCache,
        pipelines: &Pipelines,
    ) -> Self {
        let limits = device.limits();
        let size = u64::from(count) * size_of::<ParticleState>() as u64;
        assert!(
            count > 0
                && size <= limits.max_buffer_size
                && size <= u64::from(limits.max_storage_buffer_binding_size)
                && count.div_ceil(WORKGROUP) <= limits.max_compute_workgroups_per_dimension,
            "visible particle batch exceeds device limits: {count} particles"
        );
        let particles = device.create_buffer(&BufferDescriptor {
            label: Some("visible particles"),
            size,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let keys: [Buffer; 2] = std::array::from_fn(|_| {
            device.create_buffer(&BufferDescriptor {
                label: Some("particle depth keys"),
                size: u64::from(count) * size_of::<UVec2>() as u64,
                usage: BufferUsages::STORAGE,
                mapped_at_creation: false,
            })
        });
        // encase requires at least 32-byte alignment, even on devices allowing less.
        let mut widths = DynamicUniformBuffer::new_with_alignment(u64::from(
            limits.min_uniform_buffer_offset_alignment.max(32),
        ));
        // First dispatch creates the keys, then each dispatch doubles the sorted run.
        let mut offsets = vec![widths.push(&UVec4::ZERO)];
        let mut width = 1;
        while width < count {
            offsets.push(widths.push(&UVec4::splat(width)));
            width *= 2;
        }
        widths.write_buffer(device, queue);
        let inputs = std::array::from_fn(|i| {
            device.create_bind_group(
                Some("particle order input"),
                &cache.get_bind_group_layout(&pipelines.particle_layout),
                &BindGroupEntries::sequential((
                    particles.as_entire_binding(),
                    keys[i].as_entire_binding(),
                )),
            )
        });
        let outputs = std::array::from_fn(|i| {
            device.create_bind_group(
                Some("particle order output"),
                &cache.get_bind_group_layout(&pipelines.order_layout),
                &BindGroupEntries::sequential((
                    keys[i].as_entire_binding(),
                    widths.binding().expect("uploaded widths"),
                )),
            )
        });
        Self {
            count,
            sources: Vec::new(),
            particles,
            inputs,
            outputs,
            offsets,
        }
    }

    pub fn order<'a>(
        &'a self,
        context: &mut RenderContext,
        pipeline: &bevy::render::render_resource::ComputePipeline,
        view: &BindGroup,
        view_offset: u32,
        simulations: &HashMap<SurfaceKey, Simulation>,
    ) -> &'a BindGroup {
        let encoder = context.command_encoder();
        let mut offset = 0;
        for key in &self.sources {
            let source = &simulations[key].particles;
            encoder.copy_buffer_to_buffer(source, 0, &self.particles, offset, source.size());
            offset += source.size();
        }
        assert_eq!(offset, self.particles.size(), "incomplete particle batch");
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("order particles back to front"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, view, &[view_offset]);
        let mut src = 0;
        for &offset in &self.offsets {
            pass.set_bind_group(1, &self.inputs[src], &[]);
            src ^= 1;
            pass.set_bind_group(2, &self.outputs[src], &[offset]);
            pass.dispatch_workgroups(self.count.div_ceil(WORKGROUP), 1, 1);
        }
        &self.inputs[src]
    }
}
