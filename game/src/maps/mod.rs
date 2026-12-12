// Silent Hill Rust Remaster. Copyright (C) 2026 Majbal87.
// The game's rules are translated from silent-hill-decomp, Copyright (C) 2026 shdecompilations.
// SPDX-License-Identifier: GPL-3.0-only

//! Each map's own code, one module per map, chosen by the map's name, and the maps' shared code (the translation's
//! maps/mod.rs helpers the maps call).

pub mod doors;
pub mod elevator;
pub mod shared;
pub mod inspect;
pub mod objects;
pub mod music;
pub mod pickups;
pub mod places;
pub mod script;

pub use places::{MapState, map0_s00, map2_s00};

use engine::Services;

use crate::World;
use crate::chars::{self, Character};
use crate::effects::particles::{Inputs, WindSound};
use crate::effects::snow_maps::{Shelter, SnowMap};
use crate::environment::View;
use crate::maths::{self, Transform, Vector, to_angles_yxz};
use crate::sound::requests;
use places::{NONE, Place};

/// The running place's row, by its name.
fn running(w: &World) -> &'static Place {
    places::place(&w.map.name)
}

/// The running place's row once its file is read: for a place that keeps its own state, the row with no hooks until
/// that state is made. The hooks that work on the place's own values run from this row.
fn read(w: &World) -> &'static Place {
    let place = running(w);
    if place.start_state.is_some() && matches!(w.maps, MapState::None) { &NONE } else { place }
}

/// The running map's own state made fresh, as the game has it when it reads the map's file (`w.map.name`'s): its own
/// values, and no shelter from the snow and rain until the map's rules set one (each map keeps its own).
pub fn start_state(w: &mut World) {
    w.maps = running(w).start_state.map_or(MapState::None, |make| make());
    w.track = script::Track::default();
    w.effects.particles.shelter = Shelter::default();
    w.sound.requests.room_music = music::RoomMusic::default();
}

/// The map's world objects set up as it is entered (the effects' reset's last part, effects.rs:414-416): nothing for
/// a map whose module has none. The models named before are dropped first: each map names its objects' own.
pub fn init_world_objects(w: &mut World, s: &mut Services<'_>) {
    crate::map::forget_models(w);
    if let Some(hook) = read(w).init_world_objects {
        hook(w, s);
    }
}

/// The map's world objects updated, once a frame.
pub fn update_world_objects(w: &mut World, s: &mut Services<'_>) {
    if let Some(hook) = read(w).update_world_objects {
        hook(w, s);
    }
}

/// The map's own step each frame after the camera follows Harry, run only when the map has one.
pub fn after_camera(w: &mut World, s: &mut Services<'_>) {
    if let Some(hook) = read(w).after_camera {
        hook(w, s);
    }
}

/// The map's spawn event, run first as a room's characters spawn (common.rs:486-488): nothing for a map whose module
/// has none.
pub fn spawn_npcs(w: &mut World, s: &mut Services<'_>) {
    if let Some(hook) = read(w).spawn {
        hook(w, s);
    }
}

/// The running map's value driving the light's transition (env.rs:1092-1103): 0 for a map whose code names none.
pub fn light_value(w: &World) -> i32 {
    read(w).light_value.map_or(0, |value| value(w))
}

/// The map's particles updated, once a frame (game_states.rs:151-153).
pub fn particles(w: &mut World, s: &mut Services<'_>) {
    run_particles(w, s, 1);
}

/// The wind's sound (particles.rs:64).
const WIND_SOUND: i32 = 1360;

/// The map's particle system (particles.rs:530-617): on a map whose row has them the snow and rain by the map's own
/// rules (effects/snow_maps.rs), the wind's sound played as the game plays it where it is heard (particles.rs:910-933),
/// then the map's own particle step; on any other map the bare step (particles.rs:620-646). With `mode` 0 or -1 it
/// starts afresh (-1 also takes the running map's weather as its snow setting), else it runs a frame. Map 5_s01 runs
/// none of it in its event 7 at step 8.
pub fn run_particles(w: &mut World, s: &mut Services<'_>, mode: i32) {
    let map_setting = w.data.maps.map(&w.map.name).map_or(0, |m| m.weather);
    let Some(map) = snow_map(w) else {
        bare_particles(w, mode, map_setting);
        return;
    };
    if map == SnowMap::Map5S01 && w.play.event_parameter == 7 && w.states.play_steps[0] == 8 {
        return;
    }
    match snow_and_rain(w, mode, map_setting, map) {
        Some(WindSound::Stop) => requests::stop(w, s, WIND_SOUND),
        Some(WindSound::Start) => requests::request(w, s, WIND_SOUND),
        Some(WindSound::Follow(loudness)) => {
            let at = w.harry.position;
            requests::update_with_falloff(w, s, WIND_SOUND, at, loudness, 0, 0);
        }
        None => {}
    }
    particle_extras(w, s, matches!(mode, 0 | -1));
}

/// The snow and rain's frame on the world's weather by map `map`'s rules, with the frame's inputs taken from the world
/// (the nightmare's red rain map 0_s00's); the wind's sound this frame, where the wind is heard.
fn snow_and_rain(w: &mut World, mode: i32, map_setting: i8, map: SnowMap) -> Option<WindSound> {
    let camera_world = &w.view.camera_world;
    let camera = camera_world.translation.map(|v| v << 4);
    let heading = to_angles_yxz(&camera_world.rotation)[1] as i16;
    let (delta_time, harry, room) = (w.clock.delta_time, w.harry.position, w.save.room);
    let (nightmare, wind_heard_here) = (map == SnowMap::Map0S00 && w.harry.match_lit, map.wind_heard(w.save.map));
    let (colours, flashlight_on, tick) = (w.environment.particle_colours(), w.environment.flashlight_on, w.clock.ticks);
    // The weather and the particles are set aside while the collision space borrows the world, and put back after.
    let mut weather = std::mem::take(&mut w.weather);
    let mut particles = std::mem::take(&mut w.effects.particles);
    let sound = chars::with_space(w, |physics, space, random| {
        let mut ground = |x: i32, z: i32| {
            let ground = physics.ground_at(space, x, z);
            (ground.height, ground.kind)
        };
        let mut inputs = Inputs {
            data: space.data,
            random,
            delta_time,
            camera,
            heading,
            harry,
            room,
            map,
            wind_heard_here,
            colours,
            ground: &mut ground,
            nightmare,
            flashlight_on,
            tick,
        };
        particles.update(&mut weather, &mut inputs, mode, map_setting)
    });
    w.weather = weather;
    w.effects.particles = particles;
    sound
}

/// The bare step on a map without particles (particles.rs:620-646): starting, the weather settled at the particles'
/// weather word (with `mode` -1 the map's snow setting `map_setting` taken); else only whether the game is paused.
/// The camera's place is kept as the last one.
fn bare_particles(w: &mut World, mode: i32, map_setting: i8) {
    let particles = &mut w.effects.particles;
    let weather = &mut w.weather;
    match mode {
        0 | -1 => {
            if mode == -1 {
                weather.map_setting = map_setting;
                weather.setting = map_setting;
            }
            particles.change_time = 0;
            weather.settled = true;
            weather.setting_word = (particles.word >> 12) as u16;
            weather.now = particles.word as u16;
            weather.target = particles.word as u16;
        }
        _ => particles.paused = w.clock.delta_time == 0,
    }
    particles.last_camera = w.view.camera_world.translation.map(|v| v << 4);
}

/// The snow and rain's rules on the running place: its own row, or the game's list of places with snow and rain.
fn snow_map(w: &World) -> Option<SnowMap> {
    running(w).snow_and_rain.or_else(|| SnowMap::of(&w.map.name))
}

/// The weather set at once (particles.rs:1975-2033): `setting` 0 none, 1 light snow, 2 full snow, 5 light rain, 6
/// full rain (none of them windy: the windy kinds are 3, 4, 7 and 8); unless 127, the light mode `light_mode`.
pub fn particle_weather(w: &mut World, setting: i8, light_mode: u32) {
    let rain = snow_map(w).is_some_and(|m| m.has_rain());
    w.effects.particles.set_weather(&mut w.weather, setting, light_mode, rain);
}

/// The running map's own particle step (`starting`: the system starts afresh), run after its snow and rain: nothing
/// for a map whose code has none; map0_s00's bugs and flies placed when starting, else moved.
pub fn particle_extras(w: &mut World, s: &mut Services<'_>, starting: bool) {
    if let Some(hook) = read(w).particles {
        hook(w, s, starting);
    }
}

/// The running place's own step after the effect slots, when asked (map6_s02's beam).
pub fn after_effects(w: &mut World) {
    if let Some(hook) = read(w).after_effects {
        hook(w);
    }
}

/// What the running map's own effects look like this step, handed over: map0_s00's bugs and flies.
pub fn hand_over(w: &World, scene: &mut engine::scene::Frame) {
    if let Some(hook) = read(w).hand_over {
        hook(w, scene);
    }
}

/// The running map's music hook run for room song `room_song` (1 as the map starts, 0 each frame): whether the map
/// has one (music.rs:374-375).
pub fn room_music(w: &mut World, s: &mut Services<'_>, room_song: u32) -> bool {
    let Some(hook) = running(w).room_music.or_else(|| music::of(&w.map.name)) else { return false };
    hook(w, s, room_song);
    true
}

/// The map's event function `index` run (an event's function number picks the function at that place in the map's
/// own table, map_scripts.rs:158-161).
pub fn event(w: &mut World, s: &mut Services<'_>, index: i32) {
    if let Some(hook) = read(w).event {
        hook(w, s, index);
    }
}

/// The running map's event waits for the file queue inside its tick.
pub fn event_waits_for_loads(w: &World) -> bool {
    read(w).waits_for_loads.is_some_and(|waits| waits(w))
}

/// The tick resumed in the running map's event's wait for the file queue; true once the event's function has ended
/// (at once for a map with no such wait).
pub fn resume_event(w: &mut World, s: &mut Services<'_>) -> bool {
    match read(w).resume {
        Some(hook) => hook(w, s),
        None => true,
    }
}

/// The running map's update for a character of kind `kind` (its row's table of each kind's update): none for a kind
/// the table does not name, or a map with no table.
pub fn character_update(w: &World, kind: i32) -> Option<chars::Update> {
    running(w).characters.iter().find(|(k, _)| *k == kind).map(|&(_, update)| update)
}

/// Which of the running map's anim tables (`w.chars.map_anims`) a character of kind `kind` reads its statuses from
/// (`for_start`: for its start keyframe, else for its playback state): the game's one switch, the table found by its
/// character's name (`chars::npc::anim_table`), never by its place among the map's tables; none where the switch or
/// the map has none.
pub fn character_anims(w: &World, kind: i32, for_start: bool) -> Option<usize> {
    chars::npc::anim_table(w, kind, for_start)
}

// ---- The maps' shared helpers (the translation's maps/mod.rs) ---------------------------------

/// The length of (`dx`, `dz`), from the components in 64ths so their squares can't overflow (maps/mod.rs:150-153).
pub fn distance_q6(dx: i32, dz: i32) -> i32 {
    let (x, z) = (dx >> 6, dz >> 6);
    (maths::sqrt(x.wrapping_mul(x).wrapping_add(z.wrapping_mul(z)) as u32) as i32) << 6
}

/// The size of a map chunk, 40 metres (4096ths).
const CHUNK: i32 = 40 * 4096;

/// Whether Harry's coordinate `harry` (x or z) is in chunk `chunk`: the chunk counted from 1 on the positive side and
/// from -1 on the negative side, 0 counting as negative (maps/mod.rs:128-137).
pub fn harry_in_chunk(harry: i32, chunk: i32) -> bool {
    let n = harry / CHUNK;
    (harry > 0 && n + 1 == chunk) || (harry <= 0 && n - 1 == chunk)
}

/// The story character's place, the list's first (where a map's story character is; a free place made when the list
/// has none, as the game's first place always is one).
pub fn first_character(w: &mut World) -> &mut Character {
    if w.chars.list.is_empty() {
        w.chars.list.push(Character::default());
    }
    &mut w.chars.list[0]
}

/// Stops a story character's scripted movement: not frozen, its walk's step and speed and its reset mark cleared
/// (the translation's common.rs:746-752).
pub fn reset_movement(c: &mut Character) {
    c.npc.anim_reset = 0;
    c.npc.frozen = 0;
    c.npc.path_step = 0;
    c.npc.move_speed = 0;
}

/// Lets a story character's animation move on; with `restart` it starts over at status 3 (keyframe 0, fully
/// blended), without its control state and step go back to 0 (the translation's common.rs:758-770).
pub fn reset_animation(c: &mut Character, restart: bool) {
    c.npc.anim_reset = 1;
    if restart {
        c.anim.status = 3;
        c.anim.keyframe = 0;
        c.anim.time = 0;
        c.anim.alpha = 4096;
    } else {
        c.npc.control_state = 0;
        c.state_step = 0;
    }
    c.anim.unlocked = true;
}

/// Clears story flag `flag` in the save.
pub(crate) fn clear_story_flag(w: &mut World, flag: i32) {
    w.save.clear_story_flag(flag);
}

/// Waypoint `i` of Harry's path (`character` false) or the other character's set at Harry's height: at (`x`, `z`) if
/// `absolute`, else that far from Harry; and the path's heading (the event command's, events::set_waypoint).
pub fn set_waypoint(w: &mut World, absolute: bool, character: bool, i: usize, heading: i16, x: i32, z: i32) {
    let [hx, hy, hz] = w.harry.position;
    let point = if absolute { [x, hy, z] } else { [hx.wrapping_add(x), hy, hz.wrapping_add(z)] };
    let path = if character { &mut w.events.character_path } else { &mut w.events.harry_path };
    if path.points.len() <= i {
        path.points.resize(i + 1, [0; 3]);
    }
    path.points[i] = point;
    path.heading = heading;
}

/// Whether the box (world places) shows on the screen (gfx/view.rs:455-487): its eight corners seen from the camera,
/// those in front (their depth over 4 in 1..=16382) spanning a screen box that reaches within the screen and 2 pixels
/// round it.
#[allow(clippy::too_many_arguments)]
pub fn box_on_screen(view: &View, min_x: i32, max_x: i32, min_y: i32, max_y: i32, min_z: i32, max_z: i32) -> bool {
    box_within(view, view.screen.width as i32, min_x, max_x, min_y, max_y, min_z, max_z)
}

/// `box_on_screen` for what the game decides to draw alone (never a rule): the box against the picture's own columns
/// (`World::drawn_columns`: wider than the game's screen with Widescreen on), so a thing in the picture's sides is
/// drawn as one in its middle is. With Widescreen off, `box_on_screen` exactly.
#[allow(clippy::too_many_arguments)]
pub fn box_in_picture(w: &World, min_x: i32, max_x: i32, min_y: i32, max_y: i32, min_z: i32, max_z: i32) -> bool {
    box_within(&w.view, w.drawn_columns().max(w.view.screen.width as i32), min_x, max_x, min_y, max_y, min_z, max_z)
}

/// The box test of `box_on_screen` against a screen `columns` wide.
#[allow(clippy::too_many_arguments)]
fn box_within(view: &View, columns: i32, min_x: i32, max_x: i32, min_y: i32, max_y: i32, min_z: i32, max_z: i32) -> bool {
    let rotation = view.world_to_view.rotation;
    let first = maths::rotate(&rotation, [min_x >> 4, min_y >> 4, min_z >> 4]);
    let back = view.world_to_screen_move();
    let at = Transform { rotation, translation: std::array::from_fn(|i| first[i].wrapping_add(back[i])) };
    let (mut left, mut right, mut top, mut bottom) = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
    let size = |bit: i32, min: i32, max: i32| if bit != 0 { (max.wrapping_sub(min) >> 4) as i16 as i32 } else { 0 };
    for i in 0..8 {
        let corner: Vector = [size(i & 1, min_x, max_x), size(i & 2, min_y, max_y), size(i & 4, min_z, max_z)];
        let seen = view.see_view(at.apply(corner));
        let depth = (maths::depth(seen.view[2]) >> 2).wrapping_sub(1) as u32;
        if depth < 0x3FFE {
            right = right.max(seen.x);
            left = left.min(seen.x);
            bottom = bottom.max(seen.y);
            top = top.min(seen.y);
        }
    }
    let half_width = columns / 2 + 2;
    let half_height = (view.screen.height / 2) as i32 + 2;
    !(right < -half_width || half_width < left || bottom < -half_height || half_height < top)
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use engine::draw2d::{Canvas, Textures};
    use engine::loads::Loads;
    use engine::scene::Shape;

    use super::*;
    use crate::GameData;
    use crate::effects::particles::SNOW;
    use crate::maths::Transform;
    use crate::records::maps::{Map, MapKind};
    use crate::records::pictures3d::{SNOW_BANDS, SNOW_FAR, SNOW_NEAR};
    use crate::sound::notes::Command;

    /// One frame's time step at 60 a second.
    const FRAME: i32 = 68;

    fn with_services<R>(dir: &Path, f: impl FnOnce(&mut Services<'_>) -> R) -> R {
        let mut pace = engine::pace::Pace::new();
        let mut loads = Loads::new(dir);
        let mut canvas = Canvas::new(crate::FIRST_SCREEN);
        let mut textures = Textures::new();
        let mut settings = engine::settings::Settings::open(Path::new("/nonexistent/settings.txt"));
        let mut saves = engine::save_files::Saves::none();
        let mut scene = engine::scene::Frame::default();
        let mut s = Services {
            pace: &mut pace,
            loads: &mut loads,
            canvas: &mut canvas,
            textures: &mut textures,
            scene: &mut scene,
            mixer: None,
            settings: &mut settings,
            saves: &mut saves,
        };
        f(&mut s)
    }

    fn no_records() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("sh-maps-none-{}", std::process::id()))
    }

    /// The game's sine; map0_s00 of weather 2 and map "room" of weather 5; the wind's sound in the effects' table.
    fn world() -> World {
        let mut d = GameData {
            sine: (0..4096).map(|i| ((i as f64 / 4096.0 * std::f64::consts::TAU).sin() * 4096.0).round() as i16).collect(),
            ..GameData::default()
        };
        d.maps.kinds = vec![MapKind::default()];
        d.maps.maps = vec![
            Map { name: "map0_s00".into(), light_kind: 1, weather: 2, ..Map::default() },
            Map { name: "room".into(), light_kind: 1, weather: 5, ..Map::default() },
        ];
        d.sound_effects = vec![Default::default(); (WIND_SOUND - 1280 + 1) as usize];
        let wind = &mut d.sound_effects[(WIND_SOUND - 1280) as usize];
        (wind.bank, wind.program, wind.note) = (1, 2, 60);
        let mut w = World::new(Arc::new(d));
        w.map.name = map0_s00::NAME.into();
        w.view.set_camera(Transform { rotation: [[4096, 0, 0], [0, 4096, 0], [0, 0, 4096]], translation: [0; 3] });
        w.clock.delta_time = FRAME;
        w
    }

    /// The weather setting 2 with light mode 1 (enter.rs:407's for map0_s00): full snow (calm), its word 20480 | 5 << 6
    /// | 5 << 9 (the spawn code 5 for the snow's pass), no shading in light mode 1.
    #[test]
    fn particle_weather_sets_full_snow() {
        let mut w = world();
        particle_weather(&mut w, 2, 1);
        let (p, weather) = (&w.effects.particles, &w.weather);
        assert_eq!((p.word, p.asked, p.light_mode), (20480 | 320 | 2560, 2, 1));
        assert_eq!((weather.snowing, weather.raining, weather.rain_level, weather.snow_kind), (true, false, 1, 1));
        // Light mode 127 keeps the light mode.
        particle_weather(&mut w, 0, 127);
        assert_eq!((w.effects.particles.word, w.effects.particles.light_mode), (0, 1));
        assert!(!w.weather.snowing);
    }

    /// Map entry's start (enter.rs:328): the map's weather 2 its snow setting, the weather settled at the word's.
    #[test]
    fn the_start_takes_the_maps_weather() {
        with_services(&no_records(), |s| {
            let mut w = world();
            particle_weather(&mut w, 2, 1);
            run_particles(&mut w, s, -1);
            let (p, weather) = (&w.effects.particles, &w.weather);
            assert_eq!((weather.map_setting, weather.setting, weather.settled), (2, 2, true));
            assert_eq!((weather.setting_word, weather.now, weather.target), (23360 >> 12, 23360, 23360));
            assert_eq!((p.change_time, p.shelter.kind, p.plain_snow, p.rain_gravity), (0, 1, true, 30));
            // The snow already falling: its count out, each of them snow.
            assert!(p.counts[0] > 0 && p.parts.iter().all(|q| q.kind == SNOW));
            // A room's start (enter.rs:306-308) keeps the map setting the weather's.
            w.weather.map_setting = 1;
            run_particles(&mut w, s, 0);
            assert_eq!(w.weather.map_setting, 1);
        });
    }

    /// In-game's frames (game_states.rs:151-153): the snow falls and each flake in sight is handed over as a sprite,
    /// its picture one of the snow's by its depth band.
    #[test]
    fn the_frames_move_and_hand_over_the_snow() {
        with_services(&no_records(), |s| {
            let mut w = world();
            let names: Vec<&str> = [SNOW_NEAR, SNOW_FAR].into_iter().chain(SNOW_BANDS).collect();
            particle_weather(&mut w, 2, 1);
            run_particles(&mut w, s, -1);
            let mut drawn = 0;
            for _ in 0..30 {
                let before: Vec<_> = w.effects.particles.parts.iter().map(|p| p.at).collect();
                w.clock.ticks += 1;
                particles(&mut w, s);
                let moved = w.effects.particles.parts.iter().zip(&before).filter(|(p, b)| p.at != **b).count();
                assert!(moved > 0, "the snow fell");
                s.scene.clear();
                crate::effects::hand_over_before_characters(&w, s);
                for item in &s.scene.items {
                    assert!(matches!(item.shape, Shape::Sprite { .. }), "a flake is a sprite");
                    assert!(names.contains(&item.picture.as_str().trim_start_matches("pictures3d/")));
                    drawn += 1;
                }
            }
            assert!(drawn > 0, "the snow handed over");
        });
    }

    /// The wind's sound (particles.rs:910-933): silent, stopped; rising, requested once, then followed at Harry's
    /// place at a quarter of its loudness before the frame's easing.
    #[test]
    fn the_winds_sound_started_followed_and_stopped() {
        with_services(&no_records(), |s| {
            let mut w = world();
            w.sound.requests.recording = true;
            run_particles(&mut w, s, 1);
            assert!(!w.effects.particles.wind_playing && w.sound.requests.made.is_empty());
            w.effects.particles.counts[1] = 100;
            run_particles(&mut w, s, 1);
            assert_eq!((w.effects.particles.wind_heard, w.effects.particles.wind_playing), (15, true));
            assert_eq!(w.sound.requests.made, [WIND_SOUND]);
            // A voice playing the wind: followed at loudness 15 >> 2, no new request.
            w.sound.requests.effects_volume = 100;
            w.sound.requests.option_effects = 127;
            w.sound.voices.voices = vec![Default::default(); 2];
            w.sound.requests.voice_sounds = vec![0, WIND_SOUND as u16];
            w.sound.requests.voice_pitches = vec![0, 4096];
            w.sound.voices.keep_log();
            run_particles(&mut w, s, 1);
            assert_eq!(w.effects.particles.wind_heard, 30);
            assert_eq!(w.sound.requests.made, [WIND_SOUND]);
            assert!(w.sound.voices.take_log().iter().any(|c| matches!(c, Command::Volume { voice: 1, .. })));
            // Heard back at 0: stopped, not playing.
            w.effects.particles.counts[1] = 0;
            w.effects.particles.wind_heard = 0;
            run_particles(&mut w, s, 1);
            assert!(!w.effects.particles.wind_playing);
            assert_eq!(w.sound.requests.made, [WIND_SOUND]);
        });
    }

    /// The bare step on another map (particles.rs:620-646): the weather settled at the word's with the map's setting,
    /// the pause noted, the particles untouched and nothing drawn.
    #[test]
    fn the_bare_step_on_another_map_draws_nothing() {
        with_services(&no_records(), |s| {
            let mut w = world();
            w.map.name = "room".into();
            particle_weather(&mut w, 5, 2);
            let parts = w.effects.particles.parts.clone();
            run_particles(&mut w, s, -1);
            let weather = &w.weather;
            let word = w.effects.particles.word;
            assert_eq!((weather.map_setting, weather.setting, weather.settled), (5, 5, true));
            assert_eq!((weather.setting_word, weather.now, weather.target), ((word >> 12) as u16, word as u16, word as u16));
            w.clock.delta_time = 0;
            run_particles(&mut w, s, 1);
            assert!(w.effects.particles.paused);
            assert_eq!(w.effects.particles.parts, parts);
            crate::effects::hand_over_before_characters(&w, s);
            assert!(s.scene.items.is_empty());
        });
    }

    /// With no map state (a map whose module keeps none, or before its file is read), the map's particle step does
    /// nothing.
    #[test]
    fn particle_extras_does_nothing() {
        with_services(&no_records(), |s| {
            let mut w = world();
            for name in ["", "map0_s00", "room"] {
                w.map.name = name.into();
                let before = w.effects.particles.clone();
                particle_extras(&mut w, s, true);
                particle_extras(&mut w, s, false);
                assert_eq!(w.effects.particles, before);
                crate::effects::hand_over_before_characters(&w, s);
                assert!(s.scene.items.is_empty());
            }
        });
    }

    /// With no map state, no map names a light value.
    #[test]
    fn no_map_names_a_light_value() {
        let mut w = World::default();
        for name in ["", "map0_s00", "map0_s01", "map1_s00"] {
            w.map.name = name.into();
            assert_eq!(light_value(&w), 0);
        }
    }
}
