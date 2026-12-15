use super::{AtomicVoxelId, AtomicVoxelRegistry, DEBUG_VOXEL, UNIT_CUBE_MODEL, VoxelChoice};

impl AtomicVoxelRegistry {
    pub fn profiles(&self, id: AtomicVoxelId) -> Option<(&str, impl Iterator<Item = &str>)> {
        Some(self.profiles.get(&id)?.names())
    }

    pub fn select_profile(&mut self, id: AtomicVoxelId, name: &str) -> Result<(), String> {
        let placed = id == self.default_placed_voxel();
        let set = self
            .profiles
            .get_mut(&id)
            .ok_or("unknown voxel profile set")?;
        let next = set
            .candidate(name)?
            .definition(self.definitions[&id].name.clone());
        if placed && !next.placeable {
            return Err("The default placement voxel must be placeable.".into());
        }
        next.resolved_collider()?;
        set.select(name)?;
        self.definitions.insert(id, next);
        Ok(())
    }

    pub fn create_profile(&mut self, id: AtomicVoxelId, name: &str) -> Result<(), String> {
        self.profiles
            .get_mut(&id)
            .ok_or("unknown voxel profile set")?
            .create(name)
    }

    pub fn apply_choice(&mut self, id: AtomicVoxelId, choice: VoxelChoice) -> Result<(), String> {
        let set = self
            .profiles
            .get_mut(&id)
            .ok_or("unknown voxel profile set")?;
        let mut voxel = set.active().clone();
        match choice {
            VoxelChoice::Models => voxel.procedure_generator.clear(),
            VoxelChoice::DebugGenerator => voxel.procedure_generator = DEBUG_VOXEL.into(),
            VoxelChoice::InheritCollider => voxel.collider_model.clear(),
            VoxelChoice::UnitCubeCollider => voxel.collider_model = UNIT_CUBE_MODEL.into(),
        }
        let next = voxel.definition(self.definitions[&id].name.clone());
        next.resolved_collider()?;
        set.save(voxel)?;
        self.definitions.insert(id, next);
        Ok(())
    }
}
