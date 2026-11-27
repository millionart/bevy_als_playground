use avian3d::prelude::*;
use bevy::{ecs::system::RunSystemOnce, math::DVec3, prelude::*, time::TimeUpdateStrategy};
use bevy_als::{AlsPhysicsSchedule, AlsPlugin};
use bevy_animation_graph::{
    AnimationGraphPlugin,
    core::{
        animated_scene::{AnimatedSceneHandle, AnimatedSceneInstance},
        animation_graph_player::AnimationGraphPlayer,
    },
};
use bevy_gameplay_tag::{GameplayTagsManager, GameplayTagsSettings};
use std::time::Duration;

fn headless_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        bevy::image::ImagePlugin::default(),
        bevy::gltf::GltfPlugin::default(),
        bevy::world_serialization::WorldSerializationPlugin,
        TransformPlugin,
        bevy::animation::AnimationPlugin,
        bevy::input::InputPlugin,
        bevy::gizmos::GizmoPlugin,
    ))
    .init_asset::<bevy::world_serialization::WorldAsset>()
    .init_asset::<Mesh>()
    .init_asset::<StandardMaterial>()
    .init_asset::<bevy::mesh::skinning::SkinnedMeshInverseBindposes>();
    app
}

#[test]
fn host_gameplay_tag_settings_survive_plugin_installation() {
    let mut app = headless_app();
    app.insert_resource(GameplayTagsSettings {
        json_data: r#"[{"tag_name":"Game.Ability.Dash","description":"host tag"}]"#.into(),
        data_path: None,
    });
    app.add_plugins(AlsPlugin);
    let tags = app.world().resource::<GameplayTagsManager>();
    assert!(
        tags.has_tag_name("Game.Ability.Dash"),
        "ALS discarded the host tag table"
    );
}

#[test]
fn preinstalled_graph_plugin_can_coexist_with_als() {
    let mut app = headless_app();
    app.add_plugins(AnimationGraphPlugin::default());
    app.add_plugins(AlsPlugin);
}

#[test]
fn disabled_colliders_are_absent_from_the_real_rig_snapshot() {
    use bevy::world_serialization::{WorldAsset, WorldInstanceReady, WorldInstanceSpawner};
    use bevy_als::{
        als::character::{AlsCharacter, AlsCollisionLayer},
        character_assembly::{AlsCharacterAssembly, AlsCharacterAvatar},
        control_rig_apply::{AlsControlRigInput, publish_control_rig_inputs},
        extensions::{SourceAnimationInputs, SourceAnimationInputsPlugin},
    };
    let mut app = headless_app();
    app.add_plugins((
        PhysicsPlugins::new(PostUpdate),
        SourceAnimationInputsPlugin,
        AnimationGraphPlugin::from_physics_schedule(PostUpdate),
    ));
    app.world_mut().spawn((
        RigidBody::Static,
        Collider::cuboid(10.0, 0.2, 10.0),
        Transform::from_xyz(0.0, -0.1, 0.0),
        CollisionLayers::new(AlsCollisionLayer::Visibility, LayerMask::ALL),
    ));
    let disabled = app
        .world_mut()
        .spawn((
            RigidBody::Static,
            Collider::cuboid(1.0, 0.2, 1.0),
            ColliderDisabled,
            Transform::from_xyz(0.0, 2.0, 0.0),
            CollisionLayers::new(AlsCollisionLayer::Visibility, LayerMask::ALL),
        ))
        .id();
    app.finish();
    app.cleanup();
    app.update();
    app.update();
    let actor = app
        .world_mut()
        .spawn((
            AlsCharacter,
            Transform::default(),
            AlsControlRigInput {
                foot_transforms_valid: true,
                ..default()
            },
        ))
        .id();
    let avatar = app
        .world_mut()
        .spawn((
            AlsCharacterAvatar { character: actor },
            AnimatedSceneHandle::default(),
            ChildOf(actor),
        ))
        .id();
    app.world_mut()
        .entity_mut(actor)
        .insert(AlsCharacterAssembly {
            avatar,
            camera: None,
        });
    let player = app
        .world_mut()
        .spawn((
            Name::new("RigPlayer"),
            Children::default(),
            AnimationGraphPlayer::default(),
            Transform::default(),
            ChildOf(avatar),
        ))
        .id();
    app.world_mut().trigger(WorldInstanceReady {
        entity: avatar,
        instance_id: WorldInstanceSpawner::default().spawn(Handle::<WorldAsset>::default()),
    });
    app.world_mut().flush();
    assert_eq!(
        app.world()
            .get::<AnimatedSceneInstance>(avatar)
            .unwrap()
            .player_entity(),
        player
    );
    for (enabled, expected_y) in [(false, 0.0), (true, 2.1), (false, 0.0)] {
        if enabled {
            app.world_mut()
                .entity_mut(disabled)
                .remove::<ColliderDisabled>();
        } else {
            app.world_mut()
                .entity_mut(disabled)
                .insert(ColliderDisabled);
        }
        app.update();
        app.world_mut()
            .run_system_once(publish_control_rig_inputs)
            .unwrap();
        let inputs = app.world().get::<SourceAnimationInputs>(player).unwrap();
        let hit = inputs
            .rig_query_context()
            .unwrap()
            .trace(
                DVec3::new(0.0, 3.0, 0.0),
                DVec3::new(0.0, -3.0, 0.0),
                "ECC_Visibility",
                true,
            )
            .unwrap()
            .unwrap();
        assert!(
            (hit.0.y - expected_y).abs() < 1e-6,
            "enabled={enabled}: {hit:?}"
        );
    }
}

#[test]
fn preupdate_physics_consumes_preupdate_input_on_that_step() {
    use bevy_als::als::{
        character::AlsCharacterBundle, control_scheme::AlsControlSchemeConfig,
        gait::AlsDesiredGait, input::AlsInputCommand, motion::initial_als_control_scheme_config,
        params::AlsMovementParams, state::Gait,
    };
    #[derive(Resource, Default)]
    struct WalkPressed(bool);

    let mut app = headless_app();
    app.insert_resource(AlsPhysicsSchedule::new(PreUpdate))
        .add_plugins(AlsPlugin)
        .init_resource::<WalkPressed>()
        .add_systems(
            PreUpdate,
            (|input: Res<WalkPressed>, mut command: Single<&mut AlsInputCommand>| {
                command.walk_pressed = input.0;
            })
            .before(bevy_als::AlsFrameInputSet),
        );
    let settings = AlsMovementParams::default();
    let params = app
        .world_mut()
        .resource_mut::<Assets<AlsMovementParams>>()
        .add(settings.clone());
    let bundle = AlsCharacterBundle::new(
        params,
        &mut app
            .world_mut()
            .resource_mut::<Assets<AlsControlSchemeConfig>>(),
        initial_als_control_scheme_config(&settings),
    );
    let actor = app.world_mut().spawn(bundle).id();
    app.finish();
    app.cleanup();
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        16,
    )));
    app.update();
    app.world_mut().resource_mut::<WalkPressed>().0 = true;
    app.update();
    let actual = app.world().get::<AlsDesiredGait>(actor).unwrap().0;
    app.world_mut().resource_mut::<WalkPressed>().0 = false;
    app.update();
    let next = app.world().get::<AlsDesiredGait>(actor).unwrap().0;
    assert_eq!(
        next,
        Gait::Walking,
        "the buffered press was not consumed on the following step"
    );
    assert_eq!(
        actual,
        Gait::Walking,
        "the physics step ran before this frame's press was buffered"
    );
}

#[test]
fn existing_gameplay_manager_includes_als_tags() {
    let mut app = headless_app();
    app.insert_resource(GameplayTagsSettings {
        json_data: r#"[{"tag_name":"Game.Ability.Dash","description":"host tag"},
            {"tag_name":"Als.OverlayMode.HostOnly","description":"shared tag branch"}]"#
            .into(),
        data_path: None,
    })
    .init_resource::<GameplayTagsManager>();
    let root = app.world().resource::<GameplayTagsManager>().root;
    let child_named = |world: &World, parent, name| {
        world
            .get::<Children>(parent)
            .unwrap()
            .iter()
            .find(|&child| world.get::<Name>(child).unwrap().as_str() == name)
    };
    let branch = child_named(app.world(), root, "Als").unwrap();
    let overlays = child_named(app.world(), branch, "Als.OverlayMode").unwrap();
    app.add_plugins(AlsPlugin);
    let tags = app.world().resource::<GameplayTagsManager>();
    assert_eq!(tags.root, root);
    assert!(tags.has_tag_name("Game.Ability.Dash"));
    assert!(child_named(app.world(), overlays, "Als.OverlayMode.HostOnly").is_some());
    assert!(child_named(app.world(), overlays, "Als.OverlayMode.Rifle").is_some());
    assert!(
        tags.has_tag_name("Als.OverlayMode.Rifle"),
        "ALS tags are not added to a host-owned tag manager"
    );
}

#[test]
fn ordinary_host_graph_remains_on_the_physics_step() {
    use bevy_animation_graph::{
        builtin_nodes::global_input::GlobalInput,
        core::{
            animation_graph::AnimationGraph,
            animation_node::AnimationNode,
            edge_data::{DataSpec, DataSpecWithOptionalDefault},
            pose::Pose,
        },
    };
    #[derive(Resource, Default)]
    struct Frames(Vec<u64>);
    let mut app = headless_app();
    app.add_plugins((AnimationGraphPlugin::default(), AlsPlugin))
        .insert_resource(Time::<Fixed>::from_duration(Duration::from_millis(16)))
        .init_resource::<Frames>();
    let mut graph = AnimationGraph::new();
    let mut input = GlobalInput::default();
    input.values.push(
        "input".into(),
        DataSpecWithOptionalDefault {
            spec: DataSpec::Pose,
            default: None,
        },
    );
    let node = AnimationNode::new("input", input);
    graph.add_node(node.clone());
    graph.add_output_data("pose".into(), DataSpec::Pose);
    graph.add_output_data_edge(node.id, "input", "pose");
    let graph = app
        .world_mut()
        .resource_mut::<Assets<AnimationGraph>>()
        .add(graph);
    let mut player = AnimationGraphPlayer::new(default()).with_graph(graph);
    player.set_global_input_data("input", Pose::default());
    app.world_mut().spawn((
        Name::new("host_graph"),
        Children::default(),
        Transform::default(),
        player,
    ));
    app.add_systems(
        PhysicsSchedule,
        (|mut frames: ResMut<Frames>, player: Single<&AnimationGraphPlayer>| {
            frames.0.push(
                player
                    .get_context_arena()
                    .map_or(0, |arena| arena.frame_index()),
            );
        })
        .in_set(PhysicsStepSystems::Last),
    );
    app.finish();
    app.cleanup();
    for ms in [0, 4] {
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            ms,
        )));
        app.update();
    }
    app.world_mut().resource_mut::<Frames>().0.clear();
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        44,
    )));
    app.update();
    let frames = &app.world().resource::<Frames>().0;
    assert!(
        frames.len() == 3 && frames.windows(2).all(|p| p[0] < p[1]),
        "unmarked host graph did not sample on each physics step: {frames:?}"
    );
}

#[test]
fn movement_uses_the_camera_selected_by_the_character() {
    use bevy_als::{
        als::{character::AlsCharacter, view::AlsPlayerViewYaw},
        als_camera::{AlsCameraViewSource, AlsCharacterCamera},
        camera_component::AlsSourceCameraComponent,
        character_assembly::{AlsCharacterAssembly, AlsPlayerCharacter},
    };
    let mut app = headless_app();
    app.add_plugins(AlsPlugin);
    let character = app
        .world_mut()
        .spawn((AlsCharacter, AlsPlayerCharacter, Transform::default()))
        .id();
    let source_a = app
        .world_mut()
        .spawn((
            AlsSourceCameraComponent::default(),
            AlsCharacterCamera { character },
        ))
        .id();
    let source_b = app
        .world_mut()
        .spawn((
            AlsSourceCameraComponent::default(),
            AlsCharacterCamera { character },
        ))
        .id();
    let auxiliary = app
        .world_mut()
        .spawn((
            Camera3d::default(),
            AlsCameraViewSource(source_a),
            AlsCharacterCamera { character },
            Transform::from_rotation(Quat::from_rotation_y(0.3)),
        ))
        .id();
    let main = app
        .world_mut()
        .spawn((
            Camera3d::default(),
            AlsCameraViewSource(source_b),
            AlsCharacterCamera { character },
            Transform::from_rotation(Quat::from_rotation_y(1.2)),
        ))
        .id();
    app.world_mut()
        .entity_mut(character)
        .insert(AlsCharacterAssembly {
            avatar: Entity::PLACEHOLDER,
            camera: Some(main),
        });
    app.finish();
    app.cleanup();
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        16,
    )));
    app.update();
    app.update();
    let yaw = app.world().get::<AlsPlayerViewYaw>(character).unwrap().0;
    assert!(
        (yaw - 1.2).abs() < 1e-5,
        "camera selected for movement differs from the character assembly: {yaw}"
    );
    app.world_mut()
        .get_mut::<AlsCharacterAssembly>(character)
        .unwrap()
        .camera = Some(auxiliary);
    app.update();
    let yaw = app.world().get::<AlsPlayerViewYaw>(character).unwrap().0;
    assert!(
        (yaw - 0.3).abs() < 1e-5,
        "camera switch was not applied: {yaw}"
    );
    app.world_mut()
        .get_mut::<Camera>(auxiliary)
        .unwrap()
        .is_active = false;
    app.update();
    let yaw = app.world().get::<AlsPlayerViewYaw>(character).unwrap().0;
    assert!(
        (yaw - 1.2).abs() < 1e-5,
        "active fallback camera was not used: {yaw}"
    );
}

#[test]
fn source_frame_timing_keeps_preinstalled_host_substeps() {
    let mut app = headless_app();
    app.insert_resource(AlsPhysicsSchedule::SourceFrameTiming)
        .add_plugins(AlsPlugin::physics_plugins_in(PostUpdate))
        .insert_resource(SubstepCount(6))
        .add_plugins(AlsPlugin);
    assert_eq!(
        app.world().resource::<SubstepCount>().0,
        6,
        "ALS replaced the preinstalled host physics substep configuration"
    );
}

#[test]
fn source_frame_timing_keeps_preinstalled_host_solver_settings() {
    use avian3d::dynamics::solver::SolverConfig;

    let mut app = headless_app();
    app.insert_resource(AlsPhysicsSchedule::SourceFrameTiming)
        .add_plugins(AlsPlugin::physics_plugins_in(PostUpdate));
    app.world_mut()
        .resource_mut::<SolverConfig>()
        .max_overlap_solve_speed = 3.5;
    app.add_plugins(AlsPlugin)
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            16,
        )));
    app.finish();
    app.cleanup();
    app.update();
    app.update();
    assert_eq!(
        app.world()
            .resource::<SolverConfig>()
            .max_overlap_solve_speed,
        3.5
    );
}

#[test]
fn preinstalled_tnua_avian_backend_can_coexist_with_als() {
    let mut app = headless_app();
    app.add_plugins(bevy_tnua_avian3d::TnuaAvian3dPlugin::new(PhysicsSchedule));
    app.add_plugins(AlsPlugin);
}

#[test]
fn manually_advanced_paused_step_applies_jump() {
    use bevy_als::als::{
        character::AlsCharacterBundle, control_scheme::AlsControlSchemeConfig,
        input::AlsInputCommand, motion::initial_als_control_scheme_config,
        params::AlsMovementParams, state::LocomotionState,
    };
    #[derive(Resource)]
    struct HostMotorEnabled(bool);

    for (paused, motors_enabled) in [(false, true), (true, true), (true, false)] {
        let mut app = headless_app();
        app.add_plugins(bevy_tnua_avian3d::TnuaAvian3dPlugin::new(PhysicsSchedule))
            .insert_resource(HostMotorEnabled(true))
            .configure_sets(
                PhysicsSchedule,
                bevy_tnua::TnuaSystems.run_if(|enabled: Res<HostMotorEnabled>| enabled.0),
            )
            .add_plugins(AlsPlugin)
            .insert_resource(Time::<Fixed>::from_duration(Duration::from_millis(16)))
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                16,
            )));
        let settings = AlsMovementParams::default();
        let params = app
            .world_mut()
            .resource_mut::<Assets<AlsMovementParams>>()
            .add(settings.clone());
        let mut bundle = AlsCharacterBundle::new(
            params,
            &mut app
                .world_mut()
                .resource_mut::<Assets<AlsControlSchemeConfig>>(),
            initial_als_control_scheme_config(&settings),
        );
        bundle.transform = Transform::from_xyz(0.0, 0.924, 0.0);
        let actor = app.world_mut().spawn(bundle).id();
        app.world_mut().spawn((
            RigidBody::Static,
            Collider::cuboid(20.0, 0.2, 20.0),
            Transform::from_xyz(0.0, -0.1, 0.0),
        ));
        app.finish();
        app.cleanup();
        for _ in 0..30 {
            app.update();
        }
        assert_eq!(
            *app.world().get::<LocomotionState>(actor).unwrap(),
            LocomotionState::Grounded
        );
        if paused {
            let mut clock = app.world_mut().resource_mut::<Time<Physics>>();
            clock.pause();
            clock.advance_by(Duration::from_millis(16));
        }
        app.world_mut().resource_mut::<HostMotorEnabled>().0 = motors_enabled;
        {
            let mut input = app.world_mut().get_mut::<AlsInputCommand>(actor).unwrap();
            input.jump_pressed = true;
            input.jump_held = true;
        }
        app.update();
        let velocity = app.world().get::<LinearVelocity>(actor).unwrap().y;
        if motors_enabled {
            assert!(velocity > 3.0, "paused={paused}, jump velocity={velocity}");
        } else {
            assert!(
                velocity <= 0.0,
                "ALS bypassed the host's controller condition"
            );
        }
    }
}

#[test]
fn preexisting_graph_players_allow_als_installation() {
    let mut app = headless_app();
    app.add_plugins(AnimationGraphPlugin::default());
    let existing = app.world_mut().spawn(AnimationGraphPlayer::default()).id();
    app.add_plugins(AlsPlugin);
    let later = app.world_mut().spawn(AnimationGraphPlayer::default()).id();
    app.world_mut().flush();
    for entity in [existing, later] {
        assert!(
            app.world()
                .get::<bevy_als::extensions::SourceAnimationInputs>(entity)
                .is_some()
        );
        assert!(
            app.world()
                .get::<bevy_als::AlsAnimationLod>(entity)
                .is_some()
        );
        assert!(
            app.world()
                .get::<bevy_als::AlsAnimationRate>(entity)
                .is_some()
        );
    }
}
