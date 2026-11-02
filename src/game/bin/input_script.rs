//! (testing) Scripted mouse input, for proving input handling in screenshots and logged traces.
//!
//! KENSHI_NO_MOUSE: the real mouse is left out altogether (its buttons, wheel, movement and
//! place), so someone using the mouse while a test runs changes nothing; the cursor is then only
//! where KENSHI_INPUT puts it (or nowhere).
//!
//! KENSHI_INPUT="move:640/600@100,down:left@101,up:left@102,wheel:3@120,click:left@130": mouse
//! input at those frames (counted from the program's start), as if from the mouse: `move:x,y` the
//! cursor to window point (x, y) (physical pixels, as a screenshot's), `down:` / `up:` / `click:` (down, then up on the
//! next frame) or `double:` (down, up, down, up, all this frame) a button (left, right,
//! middle), `wheel:n` that many notches (up positive). Each
//! step is logged ("input: ...").
//!
//! The scripted cursor is the window's own for the frame (bevy_ui's focus and the game read it
//! there) and the real one is put back at the frame's end, so the OS cursor is never moved.

use bevy::input::ButtonState;
use bevy::input::mouse::{MouseButtonInput, MouseMotion, MouseScrollUnit, MouseWheel};
use bevy::prelude::*;
use bevy::window::{CursorMoved, PrimaryWindow};

#[derive(Resource, Default)]
pub struct ScriptedMouse {
    frame: u32,
    /// The scripted cursor (physical pixels).
    at: Option<Vec2>,
    /// The window's own (real) cursor, put back at the frame's end.
    real: Option<Option<bevy::math::DVec2>>,
    /// Buttons to let go of on the next frame (a click).
    release: Vec<MouseButton>,
}

fn no_mouse() -> bool {
    std::env::var("KENSHI_NO_MOUSE").is_ok()
}

fn button(name: &str) -> Option<MouseButton> {
    match name {
        "left" => Some(MouseButton::Left),
        "right" => Some(MouseButton::Right),
        "middle" => Some(MouseButton::Middle),
        _ => None,
    }
}

/// First, after the messages' update: the real mouse's messages dropped (KENSHI_NO_MOUSE) and
/// this frame's scripted ones written; the window's cursor the scripted one.
#[allow(clippy::too_many_arguments)]
pub fn inject(
    mut s: ResMut<ScriptedMouse>,
    mut windows: Query<(Entity, &mut Window), With<PrimaryWindow>>,
    mut buttons: ResMut<Messages<MouseButtonInput>>,
    mut wheel: ResMut<Messages<MouseWheel>>,
    mut moved: ResMut<Messages<CursorMoved>>,
    mut motion: ResMut<Messages<MouseMotion>>,
) {
    s.frame += 1;
    let script = std::env::var("KENSHI_INPUT").ok();
    if !no_mouse() && script.is_none() {
        return;
    }
    let Ok((win_e, mut win)) = windows.single_mut() else { return };
    if no_mouse() {
        buttons.clear();
        wheel.clear();
        moved.clear();
        motion.clear();
    }
    for b in std::mem::take(&mut s.release) {
        eprintln!("input: frame {} up {b:?}", s.frame);
        buttons.write(MouseButtonInput { button: b, state: ButtonState::Released, window: win_e });
    }
    for step in script.as_deref().unwrap_or("").split(',') {
        let Some((what, at)) = step.rsplit_once('@') else { continue };
        if at.trim().parse::<u32>().ok() != Some(s.frame) {
            continue;
        }
        let (verb, arg) = what.split_once(':').unwrap_or((what, ""));
        match verb {
            "move" => {
                let Some((x, y)) = arg.split_once('/') else { continue };
                if let (Ok(x), Ok(y)) = (x.parse::<f32>(), y.parse::<f32>()) {
                    let to = Vec2::new(x, y);
                    let scale = win.scale_factor();
                    let delta = s.at.map(|a| (to - a) / scale);
                    s.at = Some(to);
                    eprintln!("input: frame {} move {x},{y} (window {} x {}, scale {})", s.frame, win.width(), win.height(), win.scale_factor());
                    moved.write(CursorMoved { window: win_e, position: to / scale, delta });
                    if let Some(d) = delta {
                        motion.write(MouseMotion { delta: d });
                    }
                }
            }
            "down" | "up" | "click" => {
                let Some(b) = button(arg) else { continue };
                let state = if verb == "up" { ButtonState::Released } else { ButtonState::Pressed };
                eprintln!("input: frame {} {verb} {b:?}", s.frame);
                buttons.write(MouseButtonInput { button: b, state, window: win_e });
                if verb == "click" {
                    s.release.push(b);
                }
            }
            // a double click within the frame: down, up, down, up
            "double" => {
                let Some(b) = button(arg) else { continue };
                eprintln!("input: frame {} double {b:?} (both clicks this frame)", s.frame);
                for state in [ButtonState::Pressed, ButtonState::Released, ButtonState::Pressed, ButtonState::Released] {
                    buttons.write(MouseButtonInput { button: b, state, window: win_e });
                }
            }
            "wheel" => {
                if let Ok(n) = arg.parse::<f32>() {
                    eprintln!("input: frame {} wheel {n}", s.frame);
                    wheel.write(MouseWheel { unit: MouseScrollUnit::Line, x: 0.0, y: n, window: win_e, phase: bevy::input::touch::TouchPhase::Moved });
                }
            }
            _ => {}
        }
    }
    // the window's cursor: the scripted one for this frame, the real one kept to put back
    if no_mouse() || s.at.is_some() {
        s.real = Some(win.physical_cursor_position().map(|p| p.as_dvec2()));
        let at = if no_mouse() { s.at } else { s.at.or(win.physical_cursor_position()) };
        win.set_physical_cursor_position(at.map(|a| a.as_dvec2()));
    }
}

/// PostUpdate (before Last sends the window's changes to the OS): the real cursor put back, so the OS
/// cursor is not moved to the scripted one.
pub fn restore(mut s: ResMut<ScriptedMouse>, mut windows: Query<&mut Window, With<PrimaryWindow>>) {
    if let Some(real) = s.real.take()
        && let Ok(mut win) = windows.single_mut()
    {
        win.set_physical_cursor_position(real);
    }
}

pub struct InputScriptPlugin;

impl Plugin for InputScriptPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ScriptedMouse>()
            .add_systems(First, inject.after(bevy::ecs::message::MessageUpdateSystems))
            .add_systems(PostUpdate, restore);
    }
}
