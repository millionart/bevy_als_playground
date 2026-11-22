use bevy::prelude::*;

#[test]
fn graph_playback_keeps_the_standard_host_and_accepts_either_plugin_order() {
    use bevy::ecs::{schedule::{InternedScheduleLabel, LogLevel, ScheduleLabel}, system::IntoSystem};
    use bevy_animation_graph::{AnimationGraphPlayback, AnimationGraphPlugin, AnimationPlaybackSystems,
        core::{animation_graph_player::AnimationGraphPlayer, systems}};

    #[derive(ScheduleLabel, Clone, Debug, Hash, PartialEq, Eq)]
    struct GamePhysics;
    fn sample(_: Query<&mut AnimationGraphPlayer>) {}
    fn pose() {}

    for custom_first in [None, Some(true), Some(false)] {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), TransformPlugin));
        app.init_schedule(GamePhysics).edit_schedule(GamePhysics, |schedule| {
            let mut settings = schedule.get_build_settings();
            settings.ambiguity_detection = LogLevel::Error;
            schedule.set_build_settings(settings);
        });
        let custom = AnimationGraphPlayback {
            physics: |app, schedule| { app.add_systems(schedule, sample.in_set(AnimationPlaybackSystems::Sample)); },
            pose: |app, schedule| { app.add_systems(schedule, pose); },
        };
        if custom_first == Some(true) { app.add_plugins(custom); }
        app.add_plugins(AnimationGraphPlugin::from_physics_schedule(GamePhysics));
        if custom_first == Some(false) { app.add_plugins(custom); }
        app.finish();
        app.cleanup();

        let mut systems_in = |label: InternedScheduleLabel| {
            app.world_mut().schedule_scope(label, |world, schedule| {
                schedule.initialize(world).unwrap();
                schedule.systems().unwrap().map(|(_, system)| system.system_type()).collect::<Vec<_>>()
            })
        };
        let physics = systems_in(GamePhysics.intern());
        let frame = systems_in(PostUpdate.intern());
        let count = |systems: &[std::any::TypeId], id| systems.iter().filter(|v| **v == id).count();
        let standard = usize::from(custom_first.is_none());
        let custom = usize::from(custom_first.is_some());
        assert_eq!(count(&physics, systems::animation_player.system_type_id()), standard, "{custom_first:?}");
        assert_eq!(count(&physics, systems::extract_root_motion.system_type_id()), standard);
        assert_eq!(count(&frame, systems::apply_animation_to_targets.system_type_id()), standard);
        assert_eq!(count(&physics, sample.system_type_id()), custom, "{custom_first:?}");
        assert_eq!(count(&frame, pose.system_type_id()), custom);
        assert_eq!(count(&frame, sample.system_type_id()), 0);
        assert_eq!(count(&physics, pose.system_type_id()), 0);
        assert_eq!(count(&frame, systems::animation_player_deferred_gizmos.system_type_id()), 1);
    }
}

#[test]
fn split_physics_schedule_order() {
    let mut app = crate::test_support::headless_app(Default::default());
    app.finish();
    app.cleanup();
    app.world_mut()
        .schedule_scope(avian3d::prelude::PhysicsSchedule, |world, schedule| {
            schedule.initialize(world).unwrap();
        });
}

#[test]
fn one_character_pose_per_frame_even_when_physics_skips_or_catches_up() {
    use bevy::time::TimeUpdateStrategy;
    use bevy_animation_graph::core::{
        animated_scene::AnimatedSceneInstance, animation_graph_player::AnimationGraphPlayer,
    };
    use std::time::Duration;

    let (mut app, _, avatar) =
        crate::test_support::loaded_character_with_schedule(Default::default());
    let player = app
        .world()
        .get::<AnimatedSceneInstance>(avatar)
        .unwrap()
        .player_entity();
    let generation = |app: &App| {
        app.world()
            .get::<AnimationGraphPlayer>(player)
            .unwrap()
            .get_context_arena()
            .unwrap()
            .frame_index()
    };
    let step = Duration::from_millis(16);
    app.insert_resource(Time::<Fixed>::from_duration(step));
    for (frame_ms, physics_steps) in [(4, 0), (44, 3), (16, 1)] {
        let before = generation(&app);
        let fixed_time = app.world().resource::<Time<Fixed>>().elapsed();
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            frame_ms,
        )));
        app.update();
        assert_eq!(
            app.world().resource::<Time<Fixed>>().elapsed() - fixed_time,
            step * physics_steps
        );
        assert_eq!(
            generation(&app) - before,
            1,
            "full poses in one {frame_ms} ms display frame"
        );
    }
}

#[test]
fn display_interpolates_the_character_without_advancing_its_physics_position() {
    use avian3d::prelude::Position;
    use bevy::time::TimeUpdateStrategy;
    use bevy_als::{AlsInputCommand, als::motion::AlsInputOverride};
    use std::time::Duration;

    let (mut app, actor, _) =
        crate::test_support::loaded_character_with_schedule(Default::default());
    let tick = Duration::from_millis(16);
    app.insert_resource(Time::<Fixed>::from_duration(tick))
        .insert_resource(TimeUpdateStrategy::ManualDuration(tick));
    app.world_mut()
        .entity_mut(actor)
        .insert(AlsInputOverride(AlsInputCommand {
            move_dir: Vec2::Y,
            ..default()
        }));
    for _ in 0..30 {
        app.update();
    }
    let previous = app.world().get::<Position>(actor).unwrap().0;
    app.update();
    let current = app.world().get::<Position>(actor).unwrap().0;
    assert!(current.distance(previous) > 0.005);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(tick / 2));
    app.update();
    assert_eq!(app.world().get::<Position>(actor).unwrap().0, current);
    let displayed = app.world().get::<Transform>(actor).unwrap().translation;
    assert!(
        displayed.distance(previous.lerp(current, 0.5)) < 0.001,
        "{previous:?} -> {displayed:?} -> {current:?}"
    );
}

#[test]
fn a_new_kinematic_support_moves_the_rider_once_on_its_first_moving_step() {
    first_support_step(false);
}

#[test]
fn a_host_finalized_kinematic_target_moves_the_rider_once_on_its_first_step() {
    first_support_step(true);
}

fn first_support_step(host_target: bool) {
    use avian3d::prelude::*;
    use bevy::time::TimeUpdateStrategy;
    use bevy_als::AlsCollisionLayer;
    use std::time::Duration;

    let (mut app, actor, _) = crate::test_support::loaded_character_with_schedule(Default::default());
    let tick = Duration::from_nanos(16_666_666);
    app.insert_resource(Time::<Fixed>::from_duration(tick))
        .insert_resource(TimeUpdateStrategy::ManualDuration(tick));
    let origin = app.world().get::<Position>(actor).unwrap().0;
    let platform = app.world_mut().spawn((
        RigidBody::Kinematic,
        Collider::cuboid(8.0, 0.5, 8.0),
        Transform::from_xyz(origin.x - 2.0, 3.75, origin.z),
        CollisionLayers::new([AlsCollisionLayer::Default, AlsCollisionLayer::Visibility], LayerMask::ALL),
    )).id();
    #[derive(Component)]
    struct Target(Vec3);
    if host_target {
        app.add_systems(FixedPostUpdate, (|mut q: Query<(&Target, &mut Position, &mut LinearVelocity)>| {
            for (target, mut pos, mut velocity) in &mut q {
                pos.0 = target.0;
                velocity.0 = Vec3::ZERO;
            }
        }).after(PhysicsSystems::StepSimulation).before(PhysicsSystems::Writeback));
    }
    app.world_mut().get_mut::<Position>(actor).unwrap().0.y += 4.0;
    app.world_mut().get_mut::<Transform>(actor).unwrap().translation.y += 4.0;
    app.update();
    let relative_x = |app: &App| app.world().get::<Position>(actor).unwrap().0.x
        - app.world().get::<Position>(platform).unwrap().0.x;
    let anchor = relative_x(&app);
    for (step, speed) in [2.0, 2.0, 2.0, 2.0, 0.0].into_iter().enumerate() {
        let from = app.world().get::<Position>(platform).unwrap().0;
        let target = from + Vec3::X * speed * tick.as_secs_f32();
        if host_target { app.world_mut().entity_mut(platform).insert(Target(target)); }
        app.world_mut().get_mut::<LinearVelocity>(platform).unwrap().0 = Vec3::X * speed;
        app.update();
        assert!(app.world().get::<Position>(platform).unwrap().0.abs_diff_eq(target, 0.001));
        assert_eq!(*app.world().get::<bevy_als::LocomotionState>(actor).unwrap(), bevy_als::LocomotionState::Grounded);
        let actual = relative_x(&app);
        assert!((actual - anchor).abs() < 0.01, "support step {step}: {actual} versus {anchor}");
    }
}

#[test]
fn fixed_walk_jump_and_roll_match_at_30_60_and_120_display_frames() {
    use avian3d::prelude::Position;
    use bevy::time::TimeUpdateStrategy;
    use bevy_als::{
        AlsInputCommand, LocomotionState,
        als::{motion::AlsInputOverride, roll::AlsRollState},
    };
    use std::time::Duration;

    #[derive(Resource)]
    struct Track {
        actor: Entity,
        origin: Vec3,
        steps: Vec<(Vec3, bool, bool)>,
    }
    let mut reference: Option<Vec<(Vec3, bool, bool)>> = None;
    for hz in [60, 30, 120] {
        let (mut app, actor, _) =
            crate::test_support::loaded_character_with_schedule(Default::default());
        let tick = Duration::from_nanos(16_666_666);
        app.insert_resource(Time::<Fixed>::from_duration(tick));
        app.insert_resource(TimeUpdateStrategy::ManualDuration(tick));
        for _ in 0..30 {
            app.update();
        }
        let origin = app.world().get::<Position>(actor).unwrap().0;
        app.insert_resource(Track {
            actor,
            origin,
            steps: Vec::new(),
        })
        .add_systems(
            FixedLast,
            |mut track: ResMut<Track>,
             actors: Query<(&Position, &LocomotionState, &AlsRollState)>| {
                let (position, state, roll) = actors.get(track.actor).unwrap();
                let relative = position.0 - track.origin;
                track
                    .steps
                    .push((relative, *state == LocomotionState::Air, roll.active));
            },
        )
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_nanos(
            8_333_333 * (120 / hz),
        )));
        for frame in 0..(4 * hz) {
            app.world_mut()
                .entity_mut(actor)
                .insert(AlsInputOverride(AlsInputCommand {
                    move_dir: Vec2::Y,
                    jump_pressed: frame == hz / 2,
                    jump_held: (hz / 2..hz).contains(&frame),
                    roll_pressed: frame == 2 * hz,
                    ..default()
                }));
            app.update();
        }
        let steps = app.world_mut().remove_resource::<Track>().unwrap().steps;
        assert_eq!(steps.len(), 240);
        let takeoff = steps
            .iter()
            .position(|(_, air, _)| *air)
            .expect("jump takeoff");
        let landing = steps[takeoff..]
            .iter()
            .position(|(_, air, _)| !air)
            .expect("jump landing")
            + takeoff;
        let apex = steps[takeoff..landing]
            .iter()
            .map(|(p, _, _)| p.y)
            .fold(0.0_f32, f32::max);
        let roll_start = steps
            .iter()
            .position(|(_, _, rolling)| *rolling)
            .expect("roll began");
        let roll_end = steps[roll_start..]
            .iter()
            .position(|(_, _, rolling)| !rolling)
            .expect("roll ended")
            + roll_start;
        let roll_m = (steps[roll_end].0 - steps[roll_start].0).xz().length();
        assert!(apex > 0.2 && roll_m > 0.1 && steps.last().unwrap().0.xz().length() > 1.0);
        eprintln!(
            "PLAYGROUND_MOVEMENT hz={hz} ticks={} takeoff={takeoff} landing={landing} apex_m={apex:.5} roll_ticks={} roll_m={roll_m:.5}",
            steps.len(),
            roll_end - roll_start
        );
        if let Some(expected) = &reference {
            for (tick, ((p, air, roll), (origin, was_air, was_rolling))) in
                steps.iter().zip(expected).enumerate()
            {
                assert_eq!((air, roll), (was_air, was_rolling), "{hz} FPS, tick {tick}");
                assert!(
                    p.distance(*origin) < 0.02,
                    "{hz} FPS, tick {tick}: {p:?} vs {origin:?}"
                );
            }
        } else {
            reference = Some(steps);
        }
    }
}

#[test]
fn actual_source_walking_stair_contact_consumes_each_segment_once() {
    use avian3d::prelude::{LinearVelocity, Position, SpatialQueryFilter};
    use bevy_als::als::character::{AlsCmcAdapterRuntime, AlsMovementParamsHandle};
    use bevy_als::als::gait::AlsMaxAllowedGait;
    use bevy_als::{AlsMovementParams, Gait, LocomotionState, RotationMode};

    const MIN_FLOOR_DISTANCE: f32 = 0.019;
    const MAX_FLOOR_DISTANCE: f32 = 0.024;
    use bevy::ecs::system::RunSystemOnce;
    for (mesh_name, source, mesh_origin, center, input, gait, speed) in [
        (
            "SM_Als_Stairs_01",
            &include_bytes!("../../assets/ALSExtras/Environment/Meshes/SM_Als_Stairs_01.glb")[..],
            Vec3::new(-3.3333, 0.18, -30.0),
            Vec3::new(0.0016979529, 1.2816019, -30.404602),
            Vec2::Y,
            Gait::Walking,
            1.75,
        ),
        (
            "SM_Als_Stairs_03",
            &include_bytes!("../../assets/ALSExtras/Environment/Meshes/SM_Als_Stairs_03.glb")[..],
            Vec3::new(-30.0, 0.36, -30.0),
            Vec3::new(-26.67559, 13.69611, -42.672752),
            Vec2::NEG_Y,
            Gait::Walking,
            1.75,
        ),
        (
            "SM_Als_Stairs_03",
            &include_bytes!("../../assets/ALSExtras/Environment/Meshes/SM_Als_Stairs_03.glb")[..],
            Vec3::new(-30.0, 0.36, -30.0),
            Vec3::new(-26.67559, 13.69611, -42.672752),
            Vec2::NEG_Y,
            Gait::Sprinting,
            6.5,
        ),
    ] {
        let model = bevy_gltf::gltf::binary::Glb::from_slice(source).unwrap();
        let data: serde_json::Value = serde_json::from_slice(&model.json).unwrap();
        let bytes = model.bin.unwrap();
        let primitive = &data["meshes"][0]["primitives"][0];
        let accessor_bytes = |index: usize, width: usize| {
            let accessor = &data["accessors"][index];
            let view = &data["bufferViews"][accessor["bufferView"].as_u64().unwrap() as usize];
            let offset = view["byteOffset"].as_u64().unwrap_or(0) as usize
                + accessor["byteOffset"].as_u64().unwrap_or(0) as usize;
            assert_eq!(
                view["byteStride"].as_u64().unwrap_or(width as u64) as usize,
                width
            );
            &bytes[offset..offset + accessor["count"].as_u64().unwrap() as usize * width]
        };
        let vertices: Vec<Vec3> = accessor_bytes(
            primitive["attributes"]["POSITION"].as_u64().unwrap() as usize,
            12,
        )
        .chunks_exact(12)
        .map(|point| {
            Vec3::from_array(std::array::from_fn(|i| {
                f32::from_le_bytes(point[i * 4..i * 4 + 4].try_into().unwrap())
            }))
        })
        .collect();
        let triangles: Vec<[u32; 3]> =
            accessor_bytes(primitive["indices"].as_u64().unwrap() as usize, 2)
                .chunks_exact(6)
                .map(|triangle| {
                    std::array::from_fn(|i| {
                        u16::from_le_bytes(triangle[i * 2..i * 2 + 2].try_into().unwrap()) as u32
                    })
                })
                .collect();
        let (mut app, character, _) = crate::test_support::loaded_character_with_schedule(
            bevy_als::AlsPhysicsSchedule::SourceFrameTiming,
        );
        crate::playground_collision::PlaygroundCollisionPlugin.build(&mut app);
        let mut mesh = Mesh::new(
            bevy::render::render_resource::PrimitiveTopology::TriangleList,
            default(),
        );
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_POSITION,
            vertices
                .iter()
                .map(|vertex| vertex.to_array())
                .collect::<Vec<_>>(),
        );
        mesh.insert_indices(bevy::render::mesh::Indices::U32(
            triangles.into_iter().flatten().collect(),
        ));
        let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(mesh);
        let source_transform = Transform::from_translation(mesh_origin);
        let stairs = app
            .world_mut()
            .spawn((
                crate::playground::PlaygroundCollisionSource::new(mesh_name),
                source_transform,
                GlobalTransform::from(source_transform),
            ))
            .id();
        app.world_mut().spawn((
            ChildOf(stairs),
            Mesh3d(mesh),
            Transform::IDENTITY,
            GlobalTransform::from(source_transform),
        ));
        app.world_mut().entity_mut(character).insert((
            Position(center),
            Transform::from_translation(center),
            LinearVelocity::ZERO,
        ));
        for _ in 0..8 {
            app.update();
        }
        assert!(
            app.world()
                .entity(stairs)
                .contains::<crate::playground_collision::PlaygroundMeshColliderBuilt>()
        );
        let handle = app
            .world()
            .get::<AlsMovementParamsHandle>(character)
            .unwrap()
            .0
            .clone();
        let cmc = app
            .world()
            .resource::<Assets<AlsMovementParams>>()
            .get(&handle)
            .unwrap()
            .cmc
            .clone();
        let center = if gait == Gait::Sprinting {
            let source_cmc = cmc.clone();
            app.world_mut()
                .run_system_once(
                    move |spatial: bevy_als::extensions::SceneQuery,
                          candidates: Query<
                        bevy_als::als::motion::CharacterCollisionCandidates,
                    >| {
                        let (floor, _, _) = bevy_als::als::motion::find_ground_floor(
                            &spatial,
                            center,
                            0.9,
                            0.3,
                            &source_cmc,
                            LocomotionState::Grounded,
                            &SpatialQueryFilter::from_excluded_entities([character]),
                            character,
                            &candidates,
                        )
                        .unwrap();
                        center.with_y(floor + (MIN_FLOOR_DISTANCE + MAX_FLOOR_DISTANCE) * 0.5)
                    },
                )
                .unwrap()
        } else {
            center
        };
        app.world_mut()
            .get_mut::<bevy_als::als::gait::AlsDesiredGait>(character)
            .unwrap()
            .0 = gait;
        app.world_mut()
            .get_mut::<bevy_als::als::gait::AlsMaxAllowedGait>(character)
            .unwrap()
            .0 = gait;
        if gait == Gait::Sprinting {
            *app.world_mut().get_mut::<RotationMode>(character).unwrap() =
                RotationMode::VelocityDirection;
            app.world_mut().entity_mut(character).insert(
                bevy_als::als::aim::AlsLastFreeRotationMode(RotationMode::VelocityDirection),
            );
        }
        app.world_mut().entity_mut(character).insert((
            Position(center),
            Transform::from_translation(center),
            LinearVelocity(Vec3::NEG_Z * input.y * speed),
            crate::input::AlsInputCommand {
                move_dir: input,
                ..default()
            },
        ));
        if gait == Gait::Sprinting {
            for _ in 0..3 {
                app.update();
            }
            assert_eq!(
                app.world().get::<AlsMaxAllowedGait>(character).unwrap().0,
                Gait::Sprinting
            );
            app.world_mut().entity_mut(character).insert((
                Position(center),
                Transform::from_translation(center),
                LinearVelocity(Vec3::NEG_Z * input.y * speed),
            ));
        }
        app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_secs_f32(0.07051209),
        ));
        for frame in 0..8 {
            let before = app.world().get::<Position>(character).unwrap().0;
            let cmc = cmc.clone();
            app.world_mut().run_system_once(move |spatial: bevy_als::extensions::SceneQuery,
                candidates: Query<bevy_als::als::motion::CharacterCollisionCandidates>| {
                let filter = SpatialQueryFilter::from_excluded_entities([character]);
                let mut source_center = before;
                for step in 0..=2 {
                    if step > 0 { source_center += Vec3::NEG_Z * input.y * (speed * 0.07051209 * 0.5); }
                    let (floor, _, entity) = bevy_als::als::motion::find_ground_floor(&spatial, source_center, 0.9, 0.3,
                        &cmc, LocomotionState::Grounded, &filter, character, &candidates)
                        .expect("Source current and following walking steps must keep a valid stair floor");
                    assert_eq!(entity, stairs);
                    let distance = source_center.y - floor;
                    if step > 0 && !(MIN_FLOOR_DISTANCE..=MAX_FLOOR_DISTANCE).contains(&distance) {
                        source_center.y = floor + (MIN_FLOOR_DISTANCE + MAX_FLOOR_DISTANCE) * 0.5;
                    }
                }
            }).unwrap();
            app.update();
            let after = app.world().get::<Position>(character).unwrap().0;
            let velocity = app.world().get::<LinearVelocity>(character).unwrap().0;
            let runtime = app.world().get::<AlsCmcAdapterRuntime>(character).unwrap();
            let result = app
                .world()
                .get::<bevy_als::als::motion::AlsCmcFrameResult>(character)
                .unwrap();
            assert!(runtime.simulation_substeps > 1);
            assert!(
                (after - before).with_y(0.0).length() <= speed * 0.07051209 + 0.003,
                "Source each walking segment advances once: gait={gait:?} frame={frame} before={before:?} after={after:?} velocity={velocity:?} source_tail={:?}",
                result.grounded_collision_velocity
            );
            assert_eq!(
                app.world().get::<LocomotionState>(character),
                Some(&LocomotionState::Grounded),
                "Source valid stair floors must stay grounded: gait={gait:?} frame={frame} before={before:?} after={after:?} velocity={velocity:?}"
            );
            assert!(
                (velocity.with_y(0.0).length() - speed).abs() < 0.03,
                "Source walkable stair contact must preserve horizontal speed: gait={gait:?} frame={frame} before={before:?} after={after:?} velocity={velocity:?} source_tail={:?}",
                result.grounded_collision_velocity
            );
        }
    }
}
