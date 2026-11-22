use std::time::{Duration, Instant};

use avian3d::prelude::{Physics, PhysicsSchedule, PhysicsStepSystems, SubstepCount};
use bevy::{camera::RenderTarget, prelude::*, render::render_resource::TextureFormat};
use bevy_als::{
    LocomotionState,
    character_assembly::{AlsCharacterAssembly, AlsPlayerCharacter},
};
use bevy_als_playground::manual_playground_integration::ManualPlaygroundStartupReady;
use bevy_animation_graph::core::{
    animated_scene::AnimatedSceneInstance, animation_graph_player::AnimationGraphPlayer,
};

#[derive(Resource, Default)]
struct Sample {
    ticks: u64,
    frames: u32,
    start: Option<(Instant, u64, u64, Duration, Duration)>,
    previous_frame: Option<Instant>,
    intervals: Vec<Duration>,
}

#[derive(Resource)]
struct Output(Handle<Image>);

pub(super) fn install(app: &mut App) {
    app.init_resource::<Sample>()
        .init_resource::<bevy_als::extensions::post_physics_animation::GraphEvaluationTime>()
        .insert_resource(Time::<Fixed>::from_duration(Duration::from_nanos(
            16_666_666,
        )))
        .add_systems(
            PhysicsSchedule,
            (|mut sample: ResMut<Sample>| sample.ticks += 1).in_set(PhysicsStepSystems::Last),
        )
        .add_systems(Last, report);
}

pub(super) fn use_offscreen_target(app: &mut App) {
    let target = app
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            1280,
            720,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    app.insert_resource(Output(target))
        .insert_resource(bevy::winit::WinitSettings::continuous())
        .add_systems(
            PostUpdate,
            (|output: Res<Output>, mut cameras: Query<&mut RenderTarget, Added<Camera>>| {
                for mut target in &mut cameras {
                    if matches!(*target, RenderTarget::Window(_)) {
                        *target = RenderTarget::Image(output.0.clone().into());
                    }
                }
            })
            .before(bevy::camera::CameraUpdateSystems),
        );
}

fn report(
    ready: Res<ManualPlaygroundStartupReady>,
    mut sample: ResMut<Sample>,
    physics: Res<Time<Physics>>,
    graph_time: Res<bevy_als::extensions::post_physics_animation::GraphEvaluationTime>,
    substeps: Res<SubstepCount>,
    actors: Query<(&AlsCharacterAssembly, &LocomotionState), With<AlsPlayerCharacter>>,
    scenes: Query<&AnimatedSceneInstance>,
    players: Query<&AnimationGraphPlayer>,
    mut exit: MessageWriter<AppExit>,
) {
    if !ready.passed {
        return;
    }
    let Ok((assembly, state)) = actors.single() else {
        return;
    };
    let Ok(scene) = scenes.get(assembly.avatar) else {
        return;
    };
    let Ok(player) = players.get(scene.player_entity()) else {
        return;
    };
    let Some(arena) = player.get_context_arena() else {
        return;
    };
    if player.get_default_output_pose().is_none()
        || (sample.start.is_none() && *state != LocomotionState::Grounded)
    {
        return;
    }
    assert!(player.get_error().is_none());
    sample.frames += 1;
    let now = Instant::now();
    if sample.frames == 30 {
        sample.start = Some((now, sample.ticks, arena.frame_index(), physics.elapsed(), graph_time.elapsed()));
        sample.previous_frame = Some(now);
    } else if let Some(previous) = sample
        .previous_frame
        .replace(now)
        .filter(|_| sample.start.is_some())
    {
        sample.intervals.push(now - previous);
    }
    if sample.frames == 150 {
        let (started, ticks, poses, simulated, graph_started) = sample.start.unwrap();
        assert_eq!(sample.intervals.len(), 120);
        sample.intervals.sort_unstable();
        let p95 = sample.intervals[113].as_secs_f64() * 1000.0;
        let graph_ms = (graph_time.elapsed() - graph_started).as_secs_f64() * 1_000.;
        assert!(graph_ms > 0.);
        info!(
            "PLAYGROUND_CLOCK frames=120 physics_steps={} full_poses={} wall_ms={:.3} p95_ms={p95:.3} simulated_s={:.6} substeps={} graph_ms={graph_ms:.3}",
            sample.ticks - ticks,
            arena.frame_index() - poses,
            (now - started).as_secs_f64() * 1000.,
            (physics.elapsed() - simulated).as_secs_f64(),
            substeps.0
        );
        exit.write(AppExit::Success);
    }
}
