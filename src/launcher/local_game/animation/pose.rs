use bevy::{
    animation::{
        AnimatedBy, AnimationTargetId, VariableCurve, animated_field,
        animation_curves::AnimatableProperty,
    },
    gltf::Gltf,
    mesh::skinning::SkinnedMesh,
    prelude::*,
    world_serialization::WorldAsset,
};
use roundo_infrastructure::user_config::ClientCharacterSettingsConfig;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

pub(super) struct PoseGraph {
    pub handle: Handle<AnimationGraph>,
    pub head: AnimationTargetId,
    pub head_idle: AnimationNodeIndex,
    action_ids: BTreeMap<String, usize>,
    actions: Vec<SkeletalAction>,
    partitions: Vec<PosePartition>,
    ground_axes: [usize; 2], // right, forward (the x and y of the ground direction)
}

pub(super) struct PoseSelection {
    actions: BTreeSet<usize>,
    ground_direction: Vec2,
}

struct SkeletalAction {
    joints: BTreeSet<String>,
    looping: bool,
    duration: f32,
    nodes: Vec<AnimationNodeIndex>,
}

#[derive(Clone, Default, Eq, Ord, PartialEq, PartialOrd)]
struct PartitionKey {
    owners: Vec<usize>,
    writers: Vec<usize>,
}

#[derive(Default)]
struct PartitionClips {
    idle: AnimationClip,
    writers: BTreeMap<usize, AnimationClip>,
}

struct PosePartition {
    idle: AnimationNodeIndex,
    owners: Vec<usize>,
    writers: Vec<PoseWriter>,
}

struct PoseWriter {
    action: usize,
    node: AnimationNodeIndex,
    owns_joint: bool,
}

impl PoseGraph {
    pub(super) fn build(
        model: &Gltf,
        scene: &WorldAsset,
        config: &ClientCharacterSettingsConfig,
        clips: &mut Assets<AnimationClip>,
        graphs: &mut Assets<AnimationGraph>,
    ) -> Result<Self, String> {
        let targets = bind_joints(scene, &config.joints)?;
        let head = *targets
            .get(config.head_look.head_joint.as_str())
            .ok_or_else(|| {
                format!(
                    "head_look.head_joint: `{}` is not mapped.",
                    config.head_look.head_joint
                )
            })?;
        let mapped = targets
            .iter()
            .map(|(&joint, &target)| (target, joint))
            .collect::<HashMap<_, _>>();
        let mut sets = BTreeMap::new();
        for (name, joints) in &config.joint_sets {
            if joints.is_empty() {
                return Err(format!("joint_sets.{name}: joint set cannot be empty."));
            }
            let mut set = HashMap::new();
            for joint in joints {
                let target = targets.get(joint.as_str()).ok_or_else(|| {
                    format!("joint_sets.{name}: logical joint `{joint}` is not mapped.")
                })?;
                if set.insert(*target, joint).is_some() {
                    return Err(format!("joint_sets.{name}: duplicate joint `{joint}`."));
                }
            }
            sets.insert(name, set);
        }

        let translation = animated_field!(Transform::translation);
        let rotation = animated_field!(Transform::rotation);
        let scale = animated_field!(Transform::scale);
        let properties = [
            translation.evaluator_id(),
            rotation.evaluator_id(),
            scale.evaluator_id(),
        ];
        let mut coverage = HashMap::<_, [BTreeMap<usize, &VariableCurve>; 3]>::new();
        let mut graph = AnimationGraph::new();
        let mut action_ids = BTreeMap::new();
        let mut actions = Vec::new();
        for (name, action) in &config.animations.actions {
            let role = format!("animations.actions.{name}");
            let clip = named_clip(model, clips, &role, &action.clip)?;
            let declared = sets.get(&action.joint_set).ok_or_else(|| {
                format!("{role}: joint set `{}` does not exist.", action.joint_set)
            })?;
            let id = actions.len();
            for (&target, curves) in clip.curves() {
                let joint = mapped.get(&target).ok_or_else(|| {
                    format!(
                        "{role}: clip `{}` targets an unmapped joint `{target:?}`.",
                        action.clip
                    )
                })?;
                if curves.is_empty() {
                    return Err(format!("{role}: `{joint}` has no tracks."));
                }
                let coverage = coverage.entry(target).or_default();
                for curve in curves {
                    let property = properties
                        .iter()
                        .position(|property| *property == curve.0.evaluator_id());
                    let Some(property) = property else {
                        return Err(format!(
                            "{role}: `{joint}` contains a track other than joint translation, rotation or scale."
                        ));
                    };
                    if coverage[property].insert(id, curve).is_some() {
                        return Err(format!(
                            "{role}: duplicate track for a property of `{joint}`."
                        ));
                    }
                }
            }
            action_ids.insert(name.clone(), id);
            actions.push(SkeletalAction {
                joints: declared.values().map(|joint| (*joint).clone()).collect(),
                looping: action.looping,
                duration: clip.duration(),
                nodes: Vec::new(),
            });
        }
        let mut assigned = HashSet::new();
        for (role, action, looping) in [
            ("forward", &config.animations.forward, true),
            ("right", &config.animations.right, true),
            ("jump_start", &config.animations.jump_start, false),
            ("airborne", &config.animations.airborne, true),
            ("land", &config.animations.land, false),
            ("dash", &config.animations.dash, false),
            ("crouch_idle", &config.animations.crouch_idle, true),
            ("crouch_move", &config.animations.crouch_move, true),
        ] {
            if !assigned.insert(action) {
                return Err(format!(
                    "animations.{role}: action `{action}` already has a locomotion role."
                ));
            }
            let &id = action_ids
                .get(action)
                .ok_or_else(|| format!("animations.{role}: action `{action}` does not exist."))?;
            if actions[id].looping != looping {
                return Err(format!(
                    "animations.{role}: action `{action}` must have looping = {looping}."
                ));
            }
        }

        for (role, name) in [
            ("crouch_idle", &config.animations.crouch_idle),
            ("crouch_move", &config.animations.crouch_move),
        ] {
            let id = action_ids[name];
            // An uncovered property would use the standing fallback under a low ceiling.
            if actions[id].joints.len() != targets.len()
                || targets.values().any(|target| {
                    coverage
                        .get(target)
                        .is_none_or(|tracks| tracks.iter().any(|track| !track.contains_key(&id)))
                })
            {
                return Err(format!(
                    "animations.{role}: crouch clips must animate the full rig."
                ));
            }
        }

        let ground_axes = [
            action_ids[&config.animations.right],
            action_ids[&config.animations.forward],
        ];
        if actions[ground_axes[0]].joints != actions[ground_axes[1]].joints {
            return Err(
                "animations.forward and animations.right must reserve the same joints.".into(),
            );
        }

        let idle_clip = named_clip(model, clips, "animations.idle", &config.animations.idle)?;
        let idle_duration = idle_clip.duration();
        // A Bevy node has one weight. Properties with the same owners and writers can share nodes.
        let mut partitions = BTreeMap::<PartitionKey, PartitionClips>::new();
        let mut head_partition = None;
        if idle_clip.curves().len() != targets.len() {
            return Err("animations.idle: expected tracks for exactly the mapped joints.".into());
        }
        for (&joint, &target) in &targets {
            let defaults = idle_clip
                .curves_for_target(target)
                .ok_or_else(|| format!("animations.idle: no fallback tracks for `{joint}`."))?;
            if defaults.len() != properties.len() {
                return Err(format!(
                    "animations.idle: `{joint}` must have one translation, rotation and scale track."
                ));
            }
            let owners: Vec<_> = actions
                .iter()
                .enumerate()
                .filter_map(|(id, action)| action.joints.contains(joint).then_some(id))
                .collect();
            let coverage = coverage.remove(&target).unwrap_or_default();
            for (property, writers) in properties.iter().zip(coverage) {
                let curve = defaults.iter().find(|curve| curve.0.evaluator_id() == *property).ok_or_else(|| {
                    format!("animations.idle: `{joint}` must have one translation, rotation and scale track.")
                })?;
                let key = PartitionKey {
                    owners: owners.clone(),
                    writers: writers.keys().copied().collect(),
                };
                if target == head && *property == rotation.evaluator_id() {
                    head_partition = Some(key.clone());
                }
                let partition = partitions.entry(key).or_default();
                partition
                    .idle
                    .add_variable_curve_to_target(target, curve.clone());
                for (action, curve) in writers {
                    partition
                        .writers
                        .entry(action)
                        .or_default()
                        .add_variable_curve_to_target(target, curve.clone());
                }
            }
        }

        let head_partition = head_partition.expect("validated idle head rotation");
        let mut head_idle = None;
        let partitions = partitions
            .into_iter()
            .map(|(key, mut partition)| {
                partition.idle.set_duration(idle_duration);
                let idle = graph.add_clip(clips.add(partition.idle), 1.0, graph.root);
                if key == head_partition {
                    head_idle = Some(idle);
                }
                let writers = partition
                    .writers
                    .into_iter()
                    .map(|(action, mut clip)| {
                        let spec = &mut actions[action];
                        clip.set_duration(spec.duration);
                        let node = graph.add_clip(clips.add(clip), 1.0, graph.root);
                        spec.nodes.push(node);
                        PoseWriter {
                            action,
                            node,
                            owns_joint: key.owners.binary_search(&action).is_ok(),
                        }
                    })
                    .collect();
                PosePartition {
                    idle,
                    owners: key.owners,
                    writers,
                }
            })
            .collect();
        Ok(Self {
            handle: graphs.add(graph),
            head,
            head_idle: head_idle.expect("idle head rotation partition exists"),
            action_ids,
            actions,
            partitions,
            ground_axes,
        })
    }

    pub(super) fn select(
        &self,
        locomotion: Option<&str>,
        ground_direction: Vec2,
        additional: &BTreeSet<String>,
    ) -> Result<PoseSelection, String> {
        let mut actions = BTreeSet::new();
        let mut claimed = BTreeMap::new();
        if ground_direction != Vec2::ZERO {
            if locomotion.is_some() {
                return Err(
                    "Ground movement cannot be combined with another locomotion pose.".into(),
                );
            }
            actions.extend(self.ground_axes);
            // The two axes blend as one locomotion pose and reserve the same joints.
            for joint in &self.actions[self.ground_axes[0]].joints {
                claimed.insert(joint, "ground movement");
            }
        }
        for name in locomotion
            .into_iter()
            .chain(additional.iter().map(String::as_str))
        {
            let &id = self
                .action_ids
                .get(name)
                .ok_or_else(|| format!("Unknown skeletal action `{name}`."))?;
            if self.ground_axes.contains(&id) {
                return Err(format!(
                    "Skeletal action `{name}` is reserved for ground movement."
                ));
            }
            if !actions.insert(id) {
                return Err(format!("Skeletal action `{name}` was selected twice."));
            }
            for joint in &self.actions[id].joints {
                if let Some(other) = claimed.insert(joint, name) {
                    return Err(format!(
                        "Skeletal actions `{other}` and `{name}` both occupy `{joint}`."
                    ));
                }
            }
        }
        Ok(PoseSelection {
            actions,
            ground_direction,
        })
    }

    pub(super) fn play_once(
        &self,
        player: &mut AnimationPlayer,
        name: &str,
        duration: Option<f32>,
    ) -> Result<AnimationNodeIndex, String> {
        let &id = self
            .action_ids
            .get(name)
            .ok_or_else(|| format!("Unknown skeletal action `{name}`."))?;
        let action = &self.actions[id];
        let speed = duration.map_or(1.0, |duration| action.duration / duration);
        if !speed.is_finite() || speed <= 0.0 {
            return Err(format!(
                "Cannot fit skeletal action `{name}` to the playback duration."
            ));
        }
        player.stop_all();
        for &node in &action.nodes {
            // Fresh activations play once, also for actions that normally loop or are sampled.
            player.start(node).set_speed(speed);
        }
        self.apply_weights(player, |action| f32::from(action == id));
        Ok(action.nodes[0])
    }

    pub(super) fn is_finished(&self, player: &AnimationPlayer, name: &str) -> bool {
        let action = &self.actions[self.action_ids[name]];
        // All nodes for an action use the same duration, clock and playback direction.
        player
            .animation(action.nodes[0])
            .expect("selected action is playing")
            .is_finished()
    }

    fn sample_ground(&self, player: &mut AnimationPlayer, phase: f32, direction: Vec2) {
        for (id, axis) in self.ground_axes.into_iter().zip(direction.to_array()) {
            let action = &self.actions[id];
            let phase = if axis < 0.0 {
                // Time reversal swaps the stance halves; shift back to align the support leg.
                (0.5 - phase).rem_euclid(1.0)
            } else {
                phase
            };
            for &node in &action.nodes {
                player
                    .animation_mut(node)
                    .expect("ground axes are active together")
                    .set_seek_time(phase * action.duration);
            }
        }
    }

    fn apply_weights(&self, player: &mut AnimationPlayer, weight_of: impl Fn(usize) -> f32) {
        for part in &self.partitions {
            // Owners reserve their share even for properties on which they have no track.
            let owned: f32 = part.owners.iter().map(|&id| weight_of(id)).sum();
            let supporting: f32 = part
                .writers
                .iter()
                .filter(|writer| !writer.owns_joint)
                .map(|writer| weight_of(writer.action))
                .sum();
            let available = (1.0 - owned).max(0.0);
            let support_scale = if supporting > available {
                available / supporting
            } else {
                1.0
            };
            let mut written = 0.0;
            for writer in &part.writers {
                if let Some(active) = player.animation_mut(writer.node) {
                    let mut weight = weight_of(writer.action);
                    if !writer.owns_joint {
                        weight *= support_scale;
                    }
                    active.set_weight(weight);
                    written += weight;
                }
            }
            // Idle partitions stay synchronized even when their output weight is zero.
            player
                .play(part.idle)
                .repeat()
                .set_weight((1.0_f32 - written).max(0.0));
        }
    }
}

fn named_clip<'a>(
    model: &Gltf,
    clips: &'a Assets<AnimationClip>,
    role: &str,
    name: &str,
) -> Result<&'a AnimationClip, String> {
    let handle = model
        .named_animations
        .get(name)
        .ok_or_else(|| format!("{role}: clip `{name}` does not exist."))?;
    let clip = clips
        .get(handle)
        .ok_or_else(|| format!("{role}: clip `{name}` is not loaded."))?;
    if !clip.duration().is_finite() || clip.duration() <= 0.0 || clip.curves().is_empty() {
        return Err(format!(
            "{role}: clip `{name}` must contain tracks and have a finite, positive duration."
        ));
    }
    Ok(clip)
}

fn bind_joints<'a>(
    scene: &WorldAsset,
    mappings: &'a BTreeMap<String, String>,
) -> Result<BTreeMap<&'a str, AnimationTargetId>, String> {
    let mut players = scene
        .world
        .iter_entities()
        .filter(|entity| entity.contains::<AnimationPlayer>());
    let player = players
        .next()
        .filter(|_| players.next().is_none())
        .ok_or("The default scene must contain exactly one animation player.")?;
    let joints = scene
        .world
        .iter_entities()
        .filter_map(|entity| entity.get::<SkinnedMesh>())
        .flat_map(|skin| skin.joints.iter().copied())
        .collect::<HashSet<_>>();
    let mut targets = HashMap::new();
    let mut seen = HashSet::new();
    for entity in scene.world.iter_entities().filter(|entity| {
        entity
            .get::<AnimatedBy>()
            .is_some_and(|owner| owner.0 == player.id())
    }) {
        let Some(&target) = entity.get::<AnimationTargetId>() else {
            continue;
        };
        if !seen.insert(target) {
            return Err("The character scene has a non-unique animation target.".into());
        }
        if joints.contains(&entity.id())
            && entity.contains::<Transform>()
            && entity.contains::<ChildOf>()
            && let Some(name) = entity.get::<Name>()
        {
            targets
                .entry(name.as_str())
                .or_insert_with(Vec::new)
                .push(target);
        }
    }
    let mut mapped = BTreeMap::new();
    let mut used = HashSet::new();
    for (joint, bone) in mappings {
        let Some(&[target]) = targets.get(bone.as_str()).map(Vec::as_slice) else {
            return Err(format!(
                "joints.{joint}: `{bone}` must match one animated joint on the character rig."
            ));
        };
        if !used.insert(target) {
            return Err(format!(
                "joints.{joint}: `{bone}` is already mapped to another logical joint."
            ));
        }
        mapped.insert(joint.as_str(), target);
    }
    if used.len() != joints.len() {
        return Err("joints: every skinned joint must have a logical joint mapping.".into());
    }
    Ok(mapped)
}

#[derive(Default)]
pub(super) struct PoseBlend {
    selected: BTreeSet<usize>,
    weights: Vec<f32>,
    start: Vec<f32>,
    elapsed: f32,
    ground_phase: f32,
    ground_direction: Vec2,
}

impl PoseBlend {
    pub(super) fn update(
        &mut self,
        graph: &PoseGraph,
        player: &mut AnimationPlayer,
        selection: PoseSelection,
        delta: f32,
        seconds: f32,
        snap: bool,
    ) {
        let PoseSelection {
            actions: selected,
            ground_direction,
        } = selection;
        let mut ground_weights = ground_direction.abs();
        if ground_weights != Vec2::ZERO {
            // Both projections contribute to a single pose with a total weight of one.
            ground_weights /= ground_weights.element_sum();
            self.ground_direction = ground_direction;
        }
        if self.weights.is_empty() {
            self.weights.resize(graph.actions.len(), 0.0);
            self.start.resize(graph.actions.len(), 0.0);
        }
        if self.selected != selected {
            self.start.clone_from(&self.weights);
            for &id in selected.difference(&self.selected) {
                let action = &graph.actions[id];
                for &node in &action.nodes {
                    if graph.ground_axes.contains(&id) {
                        player.play(node).pause();
                    } else if action.looping {
                        player.play(node).repeat();
                    } else {
                        player.start(node);
                    }
                }
            }
            self.selected = selected;
            self.elapsed = if snap { seconds } else { 0.0 };
        }
        self.elapsed = (self.elapsed + delta).min(seconds);
        let progress = self.elapsed / seconds;
        for (id, action) in graph.actions.iter().enumerate() {
            let from = self.start[id];
            let selected = self.selected.contains(&id);
            let goal = match id {
                id if id == graph.ground_axes[0] => ground_weights.x,
                id if id == graph.ground_axes[1] => ground_weights.y,
                _ => f32::from(selected),
            };
            self.weights[id] = if progress == 1.0 {
                goal
            } else {
                from + (goal - from) * progress
            };
            if !selected && progress == 1.0 {
                for &node in &action.nodes {
                    player.stop(node);
                }
            }
        }
        let [right, forward] = graph.ground_axes;
        if self.selected.contains(&forward) || self.weights[right] + self.weights[forward] > 0.0 {
            // One shared clock: changing direction changes weights, not cadence.
            self.ground_phase =
                (self.ground_phase + delta / graph.actions[forward].duration).rem_euclid(1.0);
            graph.sample_ground(player, self.ground_phase, self.ground_direction);
        } else {
            self.ground_phase = 0.0;
        }
        graph.apply_weights(player, |id| self.weights[id]);
    }
}
