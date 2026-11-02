//! Kenshi's camera (CameraClass: F041481 builds it, F041486 runs it each frame through F041475
//! zoom, F041467 pan, F041482 turn and F041476 height; F041474 keeps it near the selection;
//! settings.cfg through F032944).
//!
//! Its centre ("camera_center", `Game::focus`) stands on the ground, or 10 over the character it
//! follows; the camera ("camera_node") sits `Game::dist` behind it along the centre's turn
//! (`Game::yaw`) and tilt (`Game::pitch`, down positive), looking at it.
//! - Pan: the keys (camera_left / right / forward / back) and, with "Edge scrolling", the
//!   cursor within 1% of the window's edge move the centre over the ground at "camera speed" x
//!   distance / 600 a second (F041467). Panning stops following.
//! - Turn: the mouse with mouse_rotate held (its movement x "mouse speed horizontal" / "vertical",
//!   F046179; the cursor held in place), camera_rotate_left / right (9) and camera_tilt+ / - (2),
//!   each smoothed over its last 20 frames (weights 0.5^k for the turn, 0.7^k for the tilt,
//!   F029587) and applied as "mouse speed pan" / "mouse speed tilt" degrees x the frame time, by
//!   "invert X" / "invert Y" (none over a frame longer than 0.2 s). The tilt stops once the view
//!   points 0.92 down or 0.2 up (F041482).
//! - Zoom: a wheel notch (OIS's 120 / 100) takes "camera zoom" x min(distance / 600, 0.75) off the
//!   distance, kept within 10 - 2000; camera_zoom_in / out add 5 notches a second (3x with shift),
//!   not while following or placing a building; the camera closes 70 x the frame time of the gap
//!   (F041475).
//! - Follow: a squad member's select key pressed twice within 0.5 s (F044306 -> F045539) or
//!   their portrait double-clicked (F033288, `hud_ui`) has the camera follow them: its centre 10 over them, the screen's edges turning it (3 / 1) instead of
//!   panning (F041486).
//! - Height (F041476): the centre stands on the ground or the building floor shown under it (and
//!   not under the water); it rises so the camera stays min(distance x 0.2, 20) + 10 over the
//!   ground under it, and moves to its height at 10 x the gap a second.
//! - Leash (F041474): the centre is kept within 2250 of the nearest selected character.
//! - It starts 150 back, 30 degrees down, the centre unturned (looking along +z), the near clip
//!   at 5 (F041481).
//!
//! - Free camera ("Free camera mode", toggle_fps_camera; F041485): flown with the pan keys
//!   (camera_zoom_in / out up and down) along its own facing, gathering speed ("camera speed" x
//!   0.1 x a speed the wheel scales by 1 + 0.1 a notch, 0.0001 - 0.1, first 0.01) and slowing by
//!   0.1 of it each 1/100 s; turned by the mouse (x 0.01 x "mouse speed tilt" and the inverts) and
//!   rolled by the rotate keys (x 0.1), likewise gathered and slowed; kept 2 over the ground; the
//!   cursor held. (assumption) It flies from where the camera is and sees from its centre.
//! - Camera grid ("Toggle camera grid", toggle_camera_grid; F044306 action 0x29 -> F042103 mode
//!   2): the screen's thirds as white lines a pixel wide over the world (a MyGUI PolygonalSkin
//!   "CameraGrid" in the Main layer, its points set to the screen's size each time it is shown);
//!   turning the free camera off hides it (F044306 action 0x28 -> F042103 mode 0). It stays
//!   through a load.
//! (not ported) The
//! follow target's body scale on its 10 over (F038840); the centre's physics rays (groups 9 - 12
//! by the floor shown, and 14) stand in as the navmesh's floors (assumption).

use super::bindings;
use super::{BuildingView, Game, MainCam, OpenBuildings};
use bevy::input::mouse::{MouseMotion, MouseScrollUnit, MouseWheel};
use bevy::prelude::*;
use std::collections::VecDeque;
use std::path::Path;

/// F041481: the camera node 150 behind the centre, the centre tilted 30 degrees down.
pub const ZOOM_START: f32 = 150.0;
pub const PITCH_START: f32 = std::f32::consts::FRAC_PI_6;
/// F041481: the centre unturned, the camera looking along +z (yaw here counts from -z).
pub const YAW_START: f32 = std::f32::consts::PI;
/// F041475: the distance kept within 10 - 2000.
pub const ZOOM_MIN: f32 = 10.0;
pub const ZOOM_MAX: f32 = 2000.0;
/// F041481: the camera's near clip distance.
pub const NEAR_CLIP: f32 = 5.0;

/// The camera's options (settings.cfg; F032944 reads them into 0x142133490, F045909 the mouse
/// speeds), read again when the rewrite's copy of the file changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraSettings {
    /// "camera speed" (500): the pan's speed at 600 back, a second.
    pub speed: f32,
    /// "mouse speed pan" / "mouse speed tilt" (6): degrees a second per unit of turn.
    pub pan: f32,
    pub tilt: f32,
    /// "camera zoom" (125): distance a notch.
    pub zoom: f32,
    /// "invert X" (off) / "invert Y" (on): -1 when on.
    pub invert_x: f32,
    pub invert_y: f32,
    /// "Edge scrolling" (on).
    pub edge: bool,
    /// "mouse speed horizontal" / "vertical" (1.5): the mouse's movement scale (F046179).
    pub mouse_x: f32,
    pub mouse_y: f32,
}

impl CameraSettings {
    pub fn read(root: &Path) -> CameraSettings {
        let cfg = kenshi_io::cfg::load(root, "settings.cfg");
        let on = |k: &str, d: bool| cfg.get(k).map_or(d, |v| v.trim() != "0" && !v.trim().eq_ignore_ascii_case("false"));
        let sign = |on: bool| if on { -1.0 } else { 1.0 };
        CameraSettings {
            speed: cfg.f32("camera speed", 500.0),
            pan: cfg.f32("mouse speed pan", 6.0),
            tilt: cfg.f32("mouse speed tilt", 6.0),
            zoom: cfg.f32("camera zoom", 125.0),
            invert_x: sign(on("invert X", false)),
            invert_y: sign(on("invert Y", true)),
            edge: on("Edge scrolling", true),
            mouse_x: cfg.f32("mouse speed horizontal", 1.5),
            mouse_y: cfg.f32("mouse speed vertical", 1.5),
        }
    }
}

/// The camera's own state beside `Game`'s focus, yaw, pitch and distance.
#[derive(Resource)]
pub struct CameraRig {
    /// The character the camera follows (the camera's target, +0x28; F045539 sets it, F045486 /
    /// F041466 clear it).
    pub follow: Option<usize>,
    /// The turn and tilt smoothing filters' last 20 inputs, newest first (F040279 / F029587).
    yaw_in: VecDeque<f32>,
    pitch_in: VecDeque<f32>,
    /// The centre's height it moves to and its rate (+0xa4, +0xa8; F041476).
    rise_to: f32,
    rise: f32,
    /// The building floor the centre stood on and its height (+0xb0, +0xb8; F041476).
    held_floor: Option<f32>,
    /// The next height is taken at once (F041479's F041476 without smoothing).
    pub snap: bool,
    /// Where the cursor is held while the mouse turns the camera (F041486).
    held_cursor: Option<Vec2>,
    /// The last squad select key pressed (its number, the character and when; F044306).
    tap: Option<(usize, usize, f32)>,
    pub settings: CameraSettings,
    /// The settings file's time when read, and when it was last looked at.
    read_at: Option<std::time::SystemTime>,
    looked: f32,
    /// The free camera (F041485): on, where, its turn, its speed and turning speed (0x1421306b0,
    /// 0x1421306a0), its speed scale (0x141efacf4).
    pub free: bool,
    free_at: Vec3,
    free_rot: Quat,
    free_vel: Vec3,
    free_turn: Vec3,
    free_scale: f32,
}

impl CameraRig {
    pub fn new(root: &Path) -> CameraRig {
        CameraRig {
            follow: None,
            yaw_in: VecDeque::from(vec![0.0; 20]),
            pitch_in: VecDeque::from(vec![0.0; 20]),
            rise_to: 0.0,
            held_floor: None,
            rise: 0.0,
            snap: true,
            held_cursor: None,
            tap: None,
            settings: CameraSettings::read(root),
            read_at: settings_time(),
            looked: 0.0,
            free: false,
            free_at: Vec3::ZERO,
            free_rot: Quat::IDENTITY,
            free_vel: Vec3::ZERO,
            free_turn: Vec3::ZERO,
            free_scale: 0.01,
        }
    }

    /// As at a game's start (a new game or a load).
    pub fn reset(&mut self) {
        self.follow = None;
        self.yaw_in = VecDeque::from(vec![0.0; 20]);
        self.pitch_in = VecDeque::from(vec![0.0; 20]);
        self.rise = 0.0;
        self.snap = true;
        self.held_cursor = None;
        self.tap = None;
        self.free = false;
    }

    /// Follow a character (F045539: the camera's target, from 10 over them).
    pub fn follow(&mut self, id: usize) {
        self.follow = Some(id);
    }

    /// F044306: squad member `id`'s select key `n` pressed at `now`; pressed twice within 0.5 s
    /// the camera follows them.
    pub fn select_key(&mut self, n: usize, id: usize, now: f32) -> bool {
        let twice = self.tap.is_some_and(|(k, who, t)| k == n && who == id && now - t < 0.5);
        self.tap = Some((n, id, now));
        if twice {
            self.follow(id);
        }
        twice
    }

    /// The settings read again once a second if the file changed (the options window saves it).
    fn reread(&mut self, root: &Path, dt: f32) {
        self.looked += dt;
        if self.looked < 1.0 {
            return;
        }
        self.looked = 0.0;
        let t = settings_time();
        if t != self.read_at {
            self.read_at = t;
            self.settings = CameraSettings::read(root);
        }
    }
}

/// The camera grid (F042103: the "CameraGrid" widget, 0x142132b68): shown or hidden by
/// toggle_camera_grid, hidden when the free camera is turned off (F044306 0x28 / 0x29).
pub fn camera_grid(
    act: bindings::Actions,
    rig: Res<CameraRig>,
    windows: Query<&Window>,
    mut commands: Commands,
    mut grid: Local<Option<Entity>>,
    mut shown: Local<Option<Vec2>>,
    mut was_free: Local<bool>,
    alive: Query<(), With<Node>>,
) {
    // F044306 0x28: the free camera turned off hides the grid (F042103 mode 0)
    let mut hide = *was_free && !rig.free;
    *was_free = rig.free;
    // 0x29: mode 2, shown if hidden (or not made yet), else hidden
    let mut show = None;
    if act.just("toggle_camera_grid") {
        if shown.is_some() {
            hide = true;
        } else if let Ok(w) = windows.single() {
            // (F042103 mode 1) the points at the screen's size when shown
            show = Some(Vec2::new(w.width(), w.height()));
        }
    }
    if hide && show.is_none() {
        *shown = None;
    }
    if let Some(size) = show {
        *shown = Some(size);
    }
    // (harness) the program's unload takes every UI node; Kenshi's widget stays, so it is made
    // again while shown
    if grid.is_some_and(|e| alive.get(e).is_err()) {
        *grid = None;
    }
    let want = *shown;
    if let Some(e) = *grid {
        if show.is_some() || want.is_none() {
            commands.entity(e).despawn();
            *grid = None;
        }
    }
    let Some(size) = want else { return };
    if grid.is_some() {
        return;
    }
    // F042103's nine points: (w/3, 0) (w/3, h+10) (2w/3, h+10) (2w/3, -10) (w+10, -10)
    // (w+10, h/3) (-10, h/3) (-10, 2h/3) (w, 2h/3); the joins lie off the screen, leaving the
    // two lines down and the two across. MyGUI's PolygonalSkin draws them 1 wide (its default
    // line width) in the widget's colour, white, over Kenshi_UI.png's white corner.
    let (w, h) = (size.x, size.y);
    let line = |x: f32, y: f32, lw: f32, lh: f32| {
        (
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(x),
                top: Val::Px(y),
                width: Val::Px(lw),
                height: Val::Px(lh),
                ..default()
            },
            BackgroundColor(Color::WHITE),
        )
    };
    let e = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Px(w),
                height: Val::Px(h),
                overflow: Overflow::clip(),
                ..default()
            },
            // the Main layer (kenshi_gui's layer order x 10); setNeedMouseFocus(false)
            GlobalZIndex(7 * 10),
            Pickable::IGNORE,
        ))
        .with_children(|p| {
            p.spawn(line(w / 3.0 - 0.5, 0.0, 1.0, h + 10.0));
            p.spawn(line(w * 2.0 / 3.0 - 0.5, -10.0, 1.0, h + 20.0));
            p.spawn(line(-10.0, h / 3.0 - 0.5, w + 20.0, 1.0));
            p.spawn(line(-10.0, h * 2.0 / 3.0 - 0.5, w + 10.0, 1.0));
        })
        .id();
    *grid = Some(e);
}

fn settings_time() -> Option<std::time::SystemTime> {
    std::fs::metadata(kenshi_io::cfg::user_dir().join("settings.cfg")).and_then(|m| m.modified()).ok()
}

/// F029587: the inputs weighted w^k, newest first, over their weights.
fn smoothed(q: &VecDeque<f32>, w: f32) -> f32 {
    let (mut sum, mut weights, mut k) = (0.0, 0.0, 1.0);
    for x in q {
        sum += k * x;
        weights += k;
        k *= w;
    }
    if weights > 0.0 { sum / weights } else { 0.0 }
}

fn push(q: &mut VecDeque<f32>, x: f32) {
    q.push_front(x);
    q.truncate(20);
}

/// (testing) KENSHI_CAM_FLY="vx,vz[,start[,frames]]": from frame `start` (300) for `frames`
/// frames (all) the drawn camera slides that many units a frame over the map, its centre and
/// the game left where they are (terrain streaming and draw distances measured flying fast).
fn fly_offset() -> Vec3 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static FRAME: AtomicU32 = AtomicU32::new(0);
    let Ok(v) = std::env::var("KENSHI_CAM_FLY") else { return Vec3::ZERO };
    let f: Vec<f32> = v.split(',').filter_map(|s| s.trim().parse().ok()).collect();
    let (vx, vz) = (f.first().copied().unwrap_or(0.0), f.get(1).copied().unwrap_or(0.0));
    let start = f.get(2).copied().unwrap_or(300.0) as u32;
    let frames = f.get(3).copied().map_or(u32::MAX, |n| n as u32);
    let frame = FRAME.fetch_add(1, Ordering::Relaxed);
    let n = frame.saturating_sub(start).min(frames) as f32;
    Vec3::new(vx * n, 0.0, vz * n)
}

/// Where the camera is: `dist` behind the centre along its turn and tilt.
pub fn eye_of(game: &Game) -> Vec3 {
    let (sy, cy) = game.yaw.sin_cos();
    let (sp, cp) = game.pitch.sin_cos();
    game.focus + Vec3::new(sy * cp, sp, cy * cp) * game.dist
}

/// @fn F050585
///
/// A ray straight down from `from` (scene) against the physics groups in `groups` (bits): the
/// height it first meets, if any.
fn ray_down(game: &Game, from: Vec3, groups: u32) -> Option<f32> {
    game.statics.raycast_groups(from, Vec3::NEG_Y, f32::MAX.min(1.0e7), groups).map(|t| from.y - t)
}

/// @fn F050586
///
/// Whether `p` is under something of physics group 13: a ray from 1000 over it straight down
/// against that group.
fn under_group13(game: &Game, p: Vec3) -> bool {
    ray_down(game, p + Vec3::Y * 1000.0, 1 << 13).is_some()
}

/// F041476's building floor groups: 9 (floor 0), and 10 - 12 for the floors up to the one shown.
fn floor_groups(shown: i32) -> u32 {
    let mut m = 0x200;
    if shown > 0 {
        m |= 0x400;
    }
    if shown > 1 {
        m |= 0x800;
    }
    if shown > 2 {
        m |= 0x1000;
    }
    m
}

/// F041476: the centre's height. `smooth`: moved there at 10 x the gap a second (the frame's
/// update), else at once (F041479's move).
fn height(game: &mut Game, rig: &mut CameraRig, open: &OpenBuildings, dt: f32, smooth: bool) {
    let c = game.focus;
    let eye = eye_of(game);
    let water = kenshi_render::water_material::WATER_HEIGHT - game.zone.origin.y;
    // the ground under the centre (or a floor shown) and under the camera, not under the water
    // F041476: the centre's ground (else, following, its own height) and the eye's
    let no_hit = -99.0;
    let mut kept = None;
    let mut under = if rig.follow.is_some() {
        rig.held_floor = None;
        c.y
    } else {
        let mut u = game.ground(c.x, c.z);
        let groups = floor_groups(open.floor);
        // the building floors up to the one shown, from 3000 over the centre
        let mut floor = no_hit;
        match ray_down(game, c + Vec3::Y * 3000.0, groups) {
            Some(f) => {
                floor = f;
                rig.held_floor = Some(f);
            }
            // off the floor it stood on: held while the floor is still within 40 of the
            // centre (Kenshi sweeps a sphere of 40 down from 3000 over it for the same building;
            // (stand-in) here four rays 40 round the centre for a floor at the held height)
            None => match rig.held_floor {
                Some(h)
                    if [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z]
                        .iter()
                        .any(|d| ray_down(game, c + *d * 40.0 + Vec3::Y * 3000.0, groups).is_some_and(|f| (f - h).abs() < 0.5)) =>
                {
                    floor = h;
                }
                _ => rig.held_floor = None,
            },
        }
        // no floor: the map features (group 14) under 100 over the centre
        if rig.held_floor.is_none()
            && let Some(f) = ray_down(game, c + Vec3::Y * 100.0, 1 << 14)
        {
            u = u.max(f);
        }
        if u < floor || (rig.held_floor.is_some() && under_group13(game, c)) {
            u = floor;
        }
        // F050585 with no physics scene: the centre keeps its height
        if game.statics.is_empty() {
            kept = Some(c.y);
        }
        u
    };
    let mut below_eye = game.ground(eye.x, eye.z);
    // the map features under 100 over the centre lift the eye's ground too
    if let Some(f) = ray_down(game, c + Vec3::Y * 100.0, 1 << 14) {
        below_eye = below_eye.max(f);
    }
    // a building floor under the eye, below its ground, when the eye is under group 13
    if let Some(f) = ray_down(game, eye + Vec3::Y * 1000.0, floor_groups(open.floor))
        && f < below_eye
        && under_group13(game, eye)
    {
        below_eye = f;
    }
    under = under.max(water);
    below_eye = below_eye.max(water);
    // free, the centre comes down to the camera's ground (no lower than its own); the camera kept
    // min(distance x 0.2, 20) + 10 over the ground under it
    let down = if rig.follow.is_none() { (below_eye - c.y).min(0.0) } else { 0.0 };
    let mut y = c.y + down;
    let clear = below_eye + (game.dist * 0.2).min(20.0) + 10.0;
    if eye.y + down <= clear {
        y = c.y + clear - eye.y;
    }
    y = y.max(under);
    if rig.follow.is_none() && smooth {
        if (y - c.y).abs() > 0.1 {
            if y != rig.rise_to {
                rig.rise = (y - c.y) * 10.0;
                rig.rise_to = y;
            }
            y = c.y + dt * rig.rise;
        }
    } else {
        rig.rise_to = y;
        rig.rise = 0.0;
    }
    if rig.rise != 0.0 {
        let short = if rig.rise <= 0.0 { rig.rise_to < y } else { y < rig.rise_to };
        if !short {
            y = rig.rise_to;
            rig.rise = 0.0;
        }
    }
    game.focus.y = kept.unwrap_or(y);
}

/// @fn F041485
///
/// The free camera's frame (see the module notes); `moves` the pan keys (x left, y up, z ahead),
/// `notches` the wheel, (`mdx`, `mdy`) the mouse, `roll` the rotate keys (right - left).
#[allow(clippy::too_many_arguments)]
fn free_camera(game: &Game, rig: &mut CameraRig, dt: f32, moves: Vec3, notches: f32, mdx: f32, mdy: f32, roll: f32) -> Transform {
    let s = rig.settings;
    let k = dt * 100.0;
    // the wheel scales the speed
    rig.free_scale = (rig.free_scale * (notches * 0.1 + 1.0)).clamp(0.0001, 0.1);
    // its own facing: x left (Ogre's camera looks along +z of the centre: here -z, so left is -x)
    let dir = moves.normalize_or_zero();
    let world = rig.free_rot * Vec3::new(-dir.x, dir.y, -dir.z);
    rig.free_vel += world * k * 0.1 * s.speed * rig.free_scale;
    rig.free_at += rig.free_vel * k;
    rig.free_vel -= rig.free_vel * (0.1 * k).min(1.0);
    // 2 over the ground
    let g = game.ground(rig.free_at.x, rig.free_at.z) + 2.0;
    if rig.free_at.y < g {
        rig.free_at.y = g;
        rig.free_vel.y = rig.free_vel.y.max(0.0);
    }
    // turning: yaw about the world's up (its own while rolled over), pitch and roll its own
    let v = Vec3::new(-mdx * 0.01 * s.tilt * s.invert_x, -mdy * 0.01 * s.tilt * s.invert_y, roll * s.tilt * 0.1);
    rig.free_turn += v * k * 0.1;
    let up = rig.free_rot * Vec3::Y;
    let side = (rig.free_rot * Vec3::NEG_Z).cross(Vec3::Y);
    let own_yaw = up.dot(side).abs() > 0.01 || up.y < 0.0;
    let yaw = Quat::from_rotation_y((rig.free_turn.x * k).to_radians());
    rig.free_rot = if own_yaw { rig.free_rot * yaw } else { yaw * rig.free_rot };
    // (Kenshi's camera looks along its node's +z, Bevy's along -z: its pitch and roll turn the
    // other way here)
    rig.free_rot = rig.free_rot * Quat::from_rotation_x(-(rig.free_turn.y * k).to_radians()) * Quat::from_rotation_z(-(rig.free_turn.z * k).to_radians());
    rig.free_rot = rig.free_rot.normalize();
    rig.free_turn -= rig.free_turn * (0.1 * k).min(1.0);
    Transform::from_translation(rig.free_at).with_rotation(rig.free_rot)
}

/// The camera, each frame (F041486 and F041474).
#[allow(clippy::too_many_arguments)]
pub fn camera(
    act: bindings::Actions,
    mut wheel: MessageReader<MouseWheel>,
    mut motion: MessageReader<MouseMotion>,
    time: Res<Time>,
    mut game: ResMut<Game>,
    mut rig: ResMut<CameraRig>,
    mut cams: Query<&mut Transform, MainCam>,
    mut centre: ResMut<kenshi_render::zone::FoliageCentre>,
    mut windows: Query<&mut Window>,
    (overview, editor, build, trade, tutorials): (
        Res<super::research_ui::ResearchWindow>,
        Option<Res<super::editor::Editor>>,
        Option<Res<super::build_ui::BuildMode>>,
        Res<super::slave_ui::SlaveTrade>,
        Option<Res<super::tutorial_ui::Tutorials>>,
    ),
    (_views, open): (Query<&BuildingView>, Res<OpenBuildings>),
    (on_gui, menus, new_game, talk): (kenshi_gui::ui::OnGui, Res<super::options_ui::Menus>, Option<Res<super::menu::Menu>>, Res<super::dialogue_ui::DialogueWindow>),
) {
    let dt = time.delta_secs();
    let root = game.root.clone();
    rig.reread(&root, dt);
    let s = rig.settings;
    let Ok(mut win) = windows.single_mut() else { return };
    let cursor = win.cursor_position();
    // the overview window (map, factions), the character trade windows and the tutorials
    // window have the wheel while open; the character editor's rows have it over its right
    // panel
    let over_editor = editor.is_some() && cursor.is_some_and(|c| c.x > win.width() * 0.7);
    let mut notches: f32 = wheel
        .read()
        .map(|w| match w.unit {
            // OIS's 120 a notch, over 100 (F046179)
            MouseScrollUnit::Line => w.y * 1.2,
            MouseScrollUnit::Pixel => w.y / 100.0,
        })
        .sum();
    // F041486 does nothing with the input while the Esc menu (F042028: F048550's window shown)
    // or the new game panel over the game (F042026, (assumption) F048552's window) is up: no
    // keys, no wheel, no mouse, no screen edges
    let blocked = menus.esc_open() || new_game.is_some();
    // F046179: the wheel is the GUI's while a widget has the mouse (but a bare root's, the
    // conversation's backdrop); ((testing) KENSHI_NO_MOUSE leaves the real mouse out:
    // input_script)
    if overview.open.is_some() || over_editor || trade.is_open() || tutorials.is_some_and(|t| t.window_open()) || on_gui.wheel() || blocked {
        notches = 0.0;
    }
    let cursor = cursor.filter(|_| !blocked);
    // the mouse's movement (F046179: OIS's relative movement x "mouse speed horizontal" /
    // "vertical")
    let (mut mdx, mut mdy) = (0.0, 0.0);
    for m in motion.read() {
        mdx += m.delta.x * s.mouse_x;
        mdy += m.delta.y * s.mouse_y;
    }
    if blocked {
        (mdx, mdy) = (0.0, 0.0);
    }
    let typing = act.is_typing() || blocked;
    let placing = build.is_some_and(|b| b.is_open());
    // the free camera ("Free camera mode", F041485): from where the camera is
    if !typing && act.just("toggle_fps_camera") {
        rig.free = !rig.free;
        if rig.free {
            let eye = eye_of(&game);
            rig.free_at = eye;
            rig.free_rot = Transform::from_translation(eye).looking_at(game.focus, Vec3::Y).rotation;
            rig.free_vel = Vec3::ZERO;
            rig.free_turn = Vec3::ZERO;
            rig.free_scale = 0.01;
            rig.held_cursor = cursor;
        }
    }
    if rig.free {
        let mut moves = Vec3::ZERO;
        if !typing {
            for (a, d) in [("camera_left", Vec3::X), ("camera_right", -Vec3::X), ("camera_forward", Vec3::Z), ("camera_back", -Vec3::Z), ("camera_zoom_in", Vec3::Y), ("camera_zoom_out", -Vec3::Y)] {
                if act.held(a) {
                    moves += d;
                }
            }
        }
        let roll = if typing { 0.0 } else { act.held("camera_rotate_right") as i32 as f32 - act.held("camera_rotate_left") as i32 as f32 };
        let t = free_camera(&game, &mut rig, dt, moves, notches, mdx, mdy, roll);
        if let Some(c) = rig.held_cursor {
            win.set_cursor_position(Some(c));
        }
        game.mouse_turning = false;
        if let Ok(mut tr) = cams.single_mut() {
            *tr = t;
        }
        centre.0 = Some(t.translation);
        return;
    }
    // the keys' pan: x to the left, z ahead (F041486); not while the conversation window
    // shows (F042029)
    let mut pan = Vec2::ZERO;
    if !typing && !talk.is_open() {
        for (a, d) in [("camera_left", Vec2::X), ("camera_right", -Vec2::X), ("camera_forward", Vec2::Y), ("camera_back", -Vec2::Y)] {
            if act.held(a) {
                pan += d;
            }
        }
    }
    // zoom (F041475): the zoom keys add 5 notches a second (3x with shift), not while following
    // or placing a building; the target distance taken from the current one, the camera closing
    // 70 x the frame time of the gap
    if rig.follow.is_none() && !placing && !typing {
        let keys = act.held("camera_zoom_in") as i32 - act.held("camera_zoom_out") as i32;
        let shift = act.keys().pressed(KeyCode::ShiftLeft) || act.keys().pressed(KeyCode::ShiftRight);
        notches += dt * keys as f32 * if shift { 3.0 } else { 1.0 } * 5.0;
    }
    // (the editor's stage: its own limits, editor::update, F039433; (stand-in) the step the
    // game camera's, not F039433's wheel x 0.6)
    let least = if game.stage.is_some() { 0.0 } else { ZOOM_MIN };
    let to = (game.dist - s.zoom * notches * (game.dist / 600.0).min(0.75)).clamp(least, ZOOM_MAX);
    game.dist += (to - game.dist) * (70.0 * dt).min(1.0);
    if notches != 0.0 && std::env::var("KENSHI_CAMERA_DEBUG").is_ok() {
        eprintln!("camera: {notches} notches, distance {} -> {to}", game.dist);
    }
    // turning: the mouse with mouse_rotate held, the rotate (9) and tilt (2) keys
    // F041486: not with the mouse over the GUI (0x1421337b8) unless the conversation window
    // shows (F042029: the window the input holds at +0x20; (assumption) the conversation's,
    // set by the dialogue's F040824 / F040859 / F040860; its full-screen backdrop has the mouse)
    let turning = !typing && act.held("mouse_rotate") && (!on_gui.over() || talk.is_open());
    let (mut yaw_in, mut pitch_in) = (0.0, 0.0);
    if turning {
        yaw_in -= mdx;
        pitch_in -= mdy;
    }
    if !typing {
        if act.held("camera_rotate_left") {
            yaw_in -= 9.0;
        }
        if act.held("camera_rotate_right") {
            yaw_in += 9.0;
        }
        // (assumption) placing a building, the tilt keys tilt it instead
        if !placing {
            if act.held("camera_tilt+") {
                pitch_in -= 2.0;
            }
            if act.held("camera_tilt-") {
                pitch_in += 2.0;
            }
        }
    }
    // the screen's edges ("Edge scrolling"): pan, or following, turn; neither while the
    // overview (Kenshi's management screen, F035172 / F035115: the update's second argument) is
    // open
    // the character editor's stage (F039441 places the editor's camera nodes itself, about the
    // stage, each update): (assumption) neither the edges nor the keys pan it there, its
    // centre the editor's (else the pan and the editor fight, the view jumping each frame)
    let staged = game.stage.is_some();
    if staged {
        pan = Vec2::ZERO;
    }
    if overview.open.is_none() {
        if s.edge
            && !staged
            && let Some(c) = cursor
        {
            let (u, v) = (c.x / win.width(), c.y / win.height());
            if rig.follow.is_none() {
                pan.x += (u < 0.01) as i32 as f32 - (u > 0.99) as i32 as f32;
                pan.y += (v < 0.01) as i32 as f32 - (v > 0.99) as i32 as f32;
            } else {
                yaw_in += 3.0 * ((u > 0.99) as i32 - (u < 0.01) as i32) as f32;
                pitch_in += (v > 0.99) as i32 as f32 - (v < 0.01) as i32 as f32;
            }
        }
        // F041467: the pan's direction the centre's turn and tilt give, flattened, at "camera
        // speed" x distance / 600; it stops following (F045486)
        if pan != Vec2::ZERO {
            rig.follow = None;
            let (sy, cy) = game.yaw.sin_cos();
            let cp = game.pitch.cos();
            let left = Vec3::new(-cy, 0.0, sy);
            let ahead = Vec3::new(-sy * cp, 0.0, -cy * cp);
            let dir = (left * pan.x + ahead * pan.y).normalize_or_zero();
            let step = dir * dt * s.speed * game.dist / 600.0;
            game.focus += step;
        }
    }
    // following: the centre 10 over the character (F041486)
    if let Some(id) = rig.follow {
        match game.sim.folk.get(id) {
            Some(p) if !p.dead => game.focus = Vec3::from(p.mover.position_units()) - game.zone.origin + Vec3::Y * 10.0,
            _ => rig.follow = None,
        }
    }
    // F041482: the turn and tilt smoothed over their last 20 frames, none over a long frame;
    // the tilt only while the view points less than 0.92 down (or, tilting up, 0.2 up)
    push(&mut rig.yaw_in, yaw_in);
    push(&mut rig.pitch_in, pitch_in);
    let (mut turn, mut tilt) = (smoothed(&rig.yaw_in, 0.5), smoothed(&rig.pitch_in, 0.7));
    if dt > 0.2 {
        turn = 0.0;
        tilt = 0.0;
    }
    if turn != 0.0 {
        game.yaw += (s.pan * turn * dt * s.invert_x).to_radians();
    }
    // (testing) KENSHI_CAM_SPIN=<radians a second>: the camera orbits its centre slowly, for
    // video captures (with KENSHI_FIXED_DT the step is that fixed time, so frames stay even)
    if let Some(spin) = std::env::var("KENSHI_CAM_SPIN").ok().and_then(|v| v.parse::<f32>().ok()) {
        let step = std::env::var("KENSHI_FIXED_DT").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(dt);
        game.yaw += spin * step;
    }
    if tilt != 0.0 {
        let d = s.tilt * tilt * dt * s.invert_y;
        let view_y = -game.pitch.sin();
        if if d < 0.0 { view_y < 0.2 } else { view_y > -0.92 } {
            // F041482 pitches the node by it (Node::pitch), with no other limit
            game.pitch += d.to_radians();
        }
    }
    // the rotation marker shows while turning; the cursor is held where the turn began
    // (testing) KENSHI_MOUSE_TURN: the mouse-rotate key held (the marker shown)
    game.mouse_turning = turning || std::env::var("KENSHI_MOUSE_TURN").is_ok();
    if turning {
        match rig.held_cursor {
            Some(c) => win.set_cursor_position(Some(c)),
            None => rig.held_cursor = cursor,
        }
    } else {
        rig.held_cursor = None;
    }
    // the character editor's stage, under the ground: the editor sets the centre (its pivot,
    // editor::update, F039435), the ground not in the way
    if game.stage.is_some() {
    } else {
        // F041476: the centre's height
        let smooth = !std::mem::take(&mut rig.snap);
        height(&mut game, &mut rig, &open, dt, smooth);
        // F041474: within 2250 of the nearest selected character
        if rig.follow.is_none() {
            let origin = game.zone.origin;
            let c = game.focus;
            let near = game
                .selected
                .iter()
                .map(|&i| Vec3::from(game.sim.folk[i].mover.position_units()) - origin)
                .min_by(|a, b| a.distance_squared(c).total_cmp(&b.distance_squared(c)));
            if let Some(p) = near
                && p.distance_squared(c) > 2250.0 * 2250.0
            {
                game.focus = p + (c - p).normalize() * 2250.0;
            }
        }
    }
    let eye = eye_of(&game);
    let fly = fly_offset();
    if let Ok(mut tr) = cams.single_mut() {
        *tr = Transform::from_translation(eye + fly).looking_at(game.focus + fly, Vec3::Y);
    }
    if std::env::var("KENSHI_CAMERA_DEBUG").is_ok() && (time.elapsed_secs() * 2.0).fract() < dt * 2.0 {
        eprintln!(
            "camera: eye {eye:.0} centre {:.0} distance {:.0} pitch {:.2} yaw {:.2} follow {:?}",
            game.focus, game.dist, game.pitch, game.yaw, rig.follow
        );
    }
    centre.0 = Some(game.focus);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoothing_weights_the_newest_most() {
        let mut q = VecDeque::from(vec![0.0; 20]);
        push(&mut q, 9.0);
        // 9 x 1 / (1 + 0.5 + 0.25 + ...)
        let s = smoothed(&q, 0.5);
        assert!((s - 9.0 / ((1.0 - 0.5f32.powi(20)) / 0.5)).abs() < 1e-4, "{s}");
        assert_eq!(q.len(), 20);
        for _ in 0..40 {
            push(&mut q, 9.0);
        }
        assert!((smoothed(&q, 0.7) - 9.0).abs() < 1e-4);
    }
}
