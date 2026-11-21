use std::time::{Duration, Instant};

use avian3d::prelude::{PhysicsSchedule, PhysicsStepSystems};
use bevy::{camera::RenderTarget, prelude::*, render::render_resource::TextureFormat};
use bevy_als::{character_assembly::{AlsCharacterAssembly, AlsPlayerCharacter}, LocomotionState};
use bevy_als_playground::manual_playground_integration::ManualPlaygroundStartupReady;
use bevy_animation_graph::core::{animated_scene::AnimatedSceneInstance, animation_graph_player::AnimationGraphPlayer};

#[derive(Resource, Default)]
struct Sample {
    ticks: u64,
    frames: u32,
    start: Option<(Instant, u64, u64)>,
}

#[derive(Resource)]
struct Output(Handle<Image>);

pub(super) fn install(app: &mut App) {
    app.init_resource::<Sample>()
        .insert_resource(Time::<Fixed>::from_duration(Duration::from_nanos(16_666_666)))
        .add_systems(PhysicsSchedule, (|mut sample: ResMut<Sample>| sample.ticks += 1).in_set(PhysicsStepSystems::Last))
        .add_systems(Last, report);
}

pub(super) fn use_offscreen_target(app: &mut App) {
    let target = app.world_mut().resource_mut::<Assets<Image>>().add(
        Image::new_target_texture(1280, 720, TextureFormat::Rgba8UnormSrgb, None),
    );
    app.insert_resource(Output(target))
        .insert_resource(bevy::winit::WinitSettings::continuous())
        .add_systems(PostUpdate, (|output: Res<Output>, mut cameras: Query<&mut RenderTarget, Added<Camera>>| {
            for mut target in &mut cameras {
                if matches!(*target, RenderTarget::Window(_)) {
                    *target = RenderTarget::Image(output.0.clone().into());
                }
            }
        }).before(bevy::camera::CameraUpdateSystems));
}

fn report(
    ready: Res<ManualPlaygroundStartupReady>, mut sample: ResMut<Sample>,
    actors: Query<(&AlsCharacterAssembly, &LocomotionState), With<AlsPlayerCharacter>>,
    scenes: Query<&AnimatedSceneInstance>, players: Query<&AnimationGraphPlayer>,
    mut exit: MessageWriter<AppExit>,
) {
    if !ready.passed { return; }
    let Ok((assembly, state)) = actors.single() else { return };
    let Ok(scene) = scenes.get(assembly.avatar) else { return };
    let Ok(player) = players.get(scene.player_entity()) else { return };
    let Some(arena) = player.get_context_arena() else { return };
    if player.get_default_output_pose().is_none()
        || (sample.start.is_none() && *state != LocomotionState::Grounded) { return; }
    assert!(player.get_error().is_none());
    sample.frames += 1;
    if sample.frames == 30 {
        sample.start = Some((Instant::now(), sample.ticks, arena.frame_index()));
    } else if sample.frames == 150 {
        let (started, ticks, poses) = sample.start.unwrap();
        info!("PLAYGROUND_CLOCK frames=120 physics_steps={} full_poses={} wall_ms={:.3}",
            sample.ticks - ticks, arena.frame_index() - poses, started.elapsed().as_secs_f64() * 1000.);
        exit.write(AppExit::Success);
    }
}
