//! The character stats window (Kenshi_StatsWindow.layout, "toggle_stats": C, controls.cfg): the selected
//! character's attributes, its skills in four columns, and derived statistics, each skill with
//! its level and a bar of the way to the next. The layout's panels are datapanels the game fills
//! (F047305); the stats' names, descriptions and groups are the game's table (F047300,
//! `stat_tips`), the columns the groups go to F047304's, and a row hovered fills the description
//! panels (F047303, F047302). (stand-in) The rows' level bars and the derived statistics' list
//! (the figures the rewrite has; F047300's derived groups Primary weapon, Secondary weapon,
//! Turrets and General are not all ported).
use super::Game;
use bevy::prelude::*;
use kenshi_char::StatsEnumerated::{self, *};
use bevy::ui::RelativeCursorPosition;
use kenshi_gui::{Built, GuiClick, GuiRes, SetCaption};

use super::{stat_tips, tooltip_ui};

#[derive(Resource, Default)]
pub struct StatsWindow {
    open: Option<Open>,
}

impl StatsWindow {
    /// Whether the stats window is open.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }
}

struct Open {
    person: usize,
    ui: Built,
    /// The rows made: (stat, the level text, the bar's fill).
    rows: Vec<(StatsEnumerated, Entity, Entity)>,
    /// The derived figures' value texts, in DERIVED's order.
    derived: Vec<Entity>,
    last: f32,
    /// The description panels (Description1Panel, Description2Panel) and the stat they show.
    panels: [Option<Entity>; 2],
    shown: Option<StatsEnumerated>,
}

/// A stat's name as the window shows it (F047300's table).
pub fn stat_name(id: i32) -> Option<&'static str> {
    super::stat_tips::STATS.iter().find(|s| s.stat as i32 == id).map(|s| s.name)
}

/// A stat row, the stat it shows (F047304's rows' user string "stat_id").
#[derive(Component)]
pub struct StatRow(StatsEnumerated);

/// The derived statistics the window shows: the game's groups and labels (F047300) the rewrite
/// has the figures for.
const DERIVED: [(&str, &[&str]); 2] = [
    ("PRIMARY WEAPON", &["Primary Weapon Damage", "Primary Weapon Speed"]),
    ("GENERAL", &["Max Carry Weight", "Damage Resistance", "KO Threshold", "Max Run Speed", "Current Run Speed"]),
];

/// Kenshi_TextboxStandardText's colour: the text on the light panels.
const DARK: Color = Color::srgb(0.078, 0.031, 0.024);
/// Kenshi_TextboxPaintedText's colour (the attributes' rows, Kenshi_PaintedWordWrapEmpty).
const PAINTED: Color = Color::srgb(0.4, 0.380392, 0.356863);
/// The group headings' colour (#492620).
const HEADING: Color = Color::srgb(0x49 as f32 / 255.0, 0x26 as f32 / 255.0, 0x20 as f32 / 255.0);

fn window_size(windows: &Query<&Window>) -> [f32; 2] {
    windows.iter().next().map_or([1600.0, 900.0], |w| kenshi_gui::ui::screen(w))
}

/// The window's fonts (F047304's line skins): the skills' (Kenshi_WordWrapEmpty:
/// Kenshi_StandardFont_Medium), the attributes' (Kenshi_PaintedWordWrapEmpty:
/// Kenshi_PaintedTextFont_Medium) and the group headings' (Kenshi_WordWrapEmpty_StandardText_Large:
/// Kenshi_StandardFont_Large).
#[derive(Clone)]
struct Fonts {
    text: (Handle<Font>, f32),
    painted: (Handle<Font>, f32),
    heading: (Handle<Font>, f32),
}

fn text(commands: &mut Commands, s: &str, font: &(Handle<Font>, f32), colour: Color) -> Entity {
    commands
        .spawn((
            Text::new(s),
            TextFont { font: bevy::text::FontSource::Handle(font.0.clone()), font_size: bevy::text::FontSize::Px(font.1), ..default() },
            TextColor(colour),
        ))
        .id()
}

/// A skill row: its name, level and progress bar. Returns (row, level text, bar fill).
fn row(commands: &mut Commands, name: &str, font: &(Handle<Font>, f32), colour: Color) -> (Entity, Entity, Entity) {
    let label = text(commands, name, font, colour);
    let level = text(commands, "0", font, colour);
    let fill = commands
        .spawn((Node { width: Val::Percent(0.0), height: Val::Percent(100.0), ..default() }, BackgroundColor(Color::srgb(0.62, 0.5, 0.26))))
        .id();
    let bar = commands
        .spawn((
            Node { width: Val::Percent(100.0), height: Val::Px(3.0), ..default() },
            BackgroundColor(Color::srgba(0.1, 0.09, 0.07, 0.8)),
        ))
        .add_child(fill)
        .id();
    let line = commands
        .spawn(Node { width: Val::Percent(100.0), justify_content: JustifyContent::SpaceBetween, ..default() })
        .add_children(&[label, level])
        .id();
    let r = commands
        .spawn(Node { flex_direction: FlexDirection::Column, width: Val::Percent(100.0), margin: UiRect::bottom(Val::Px(1.0)), ..default() })
        .add_children(&[line, bar])
        .id();
    (r, level, fill)
}

/// A layout panel made a column its rows stack down (its place and size kept).
struct Column(Entity);

impl Command for Column {
    type Out = ();
    fn apply(self, world: &mut World) {
        if let Some(mut n) = world.get_mut::<Node>(self.0) {
            n.flex_direction = FlexDirection::Column;
            n.overflow = Overflow::clip();
        }
    }
}

fn column(commands: &mut Commands, panel: Entity) {
    commands.queue(Column(panel));
}

#[allow(clippy::too_many_arguments)]
pub fn toggle(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    act: super::bindings::Actions,
    mut win: ResMut<StatsWindow>,
    game: Res<Game>,
    gui: Res<GuiRes>,
    assets: Res<AssetServer>,
    windows: Query<&Window>,
    mut clicks: MessageReader<GuiClick>,
    nodes: Query<&Node>,
    header: kenshi_gui::WindowButtons,
) {
    // its X (the header button with the Event "close", F047288); the pin is (not ported)
    let close_clicked = win.open.as_ref().is_some_and(|o| clicks.read().any(|c| header.closes(c, &o.ui.roots)));
    let pressed = act.just("toggle_stats");
    if let Some(o) = &win.open
        && (pressed || close_clicked || keys.just_pressed(KeyCode::Escape))
    {
        for r in &o.ui.roots {
            commands.entity(*r).despawn();
        }
        win.open = None;
        return;
    }
    if !pressed {
        return;
    }
    let Some(&person) = game.selected.first() else { return };
    let size = window_size(&windows);
    let mut defs = gui.0.layout("Kenshi_StatsWindow.layout");
    if let Some(d) = defs.first_mut()
        && let kenshi_gui::res::Pos::Real(r) = d.pos
    {
        d.pos = kenshi_gui::res::Pos::Real([(1.0 - r[2]) * 0.5, 0.12, r[2], r[3]]);
        let name = game.sim.folk[person].name.clone();
        d.props.retain(|(k, _)| k != "Caption");
        d.props.push(("Caption".into(), if name.is_empty() { "CHARACTER STATS".into() } else { format!("{} - STATS", name.to_uppercase()) }));
    }
    let ui = kenshi_gui::ui::spawn(&mut commands, &gui.0, &assets, &defs, None, size);
    for r in &ui.roots {
        commands.entity(*r).insert(GlobalZIndex(60));
    }
    for name in ["lbAttributes", "lbSkills", "lbDescription", "lbDerivedStats"] {
        if let Some(e) = ui.get(name) {
            let caption = match name {
                "lbAttributes" => "ATTRIBUTES",
                "lbSkills" => "SKILLS",
                "lbDescription" => "DESCRIPTION",
                _ => "DERIVED STATISTICS",
            };
            commands.queue(SetCaption(e, caption.to_string()));
        }
    }
    let font = |name: &str| gui.0.fonts.get(name).map_or((Handle::default(), 14.0), |f| (assets.load(f.file.clone()), f.screen_px()));
    let fonts = Fonts {
        text: font("Kenshi_StandardFont_Medium"),
        painted: font("Kenshi_PaintedTextFont_Medium"),
        heading: font("Kenshi_StandardFont_Large"),
    };
    let mut rows = Vec::new();
    // F047304: the attributes, then each group under its heading (" -Name- " in #492620) in the
    // skills panel its type goes to; each row's hover (its "stat_id") fills the description
    if let Some(panel) = ui.get("AttributesPanel") {
        let _ = nodes.get(panel);
        column(&mut commands, panel);
        for s in stat_tips::ATTRIBUTES {
            let name = stat_tips::info(s).map_or("", |i| i.name);
            let (r, level, fill) = row(&mut commands, name, &fonts.painted, PAINTED);
            commands.entity(r).insert((StatRow(s), RelativeCursorPosition::default()));
            commands.entity(panel).add_child(r);
            rows.push((s, level, fill));
        }
    }
    for (kind, heading, stats) in stat_tips::GROUPS {
        let Some(k) = stat_tips::column(kind) else { continue };
        let Some(panel) = ui.get(&format!("Skills{k}Panel")) else { continue };
        column(&mut commands, panel);
        let h = text(&mut commands, &format!(" -{heading}- "), &fonts.heading, HEADING);
        commands.entity(h).insert(Node { margin: UiRect::vertical(Val::Px(0.0)), ..default() });
        commands.entity(panel).add_child(h);
        for &s in stats.iter() {
            let name = stat_tips::info(s).map_or("", |i| i.name);
            let (r, level, fill) = row(&mut commands, name, &fonts.text, DARK);
            commands.entity(r).insert((StatRow(s), RelativeCursorPosition::default()));
            commands.entity(panel).add_child(r);
            rows.push((s, level, fill));
        }
    }
    let panels = ["Description1Panel", "Description2Panel"].map(|n| ui.get(n));
    for p in panels.iter().flatten() {
        column(&mut commands, *p);
    }
    // the derived statistics: a heading per group, a line per figure (label, value)
    let mut derived = Vec::new();
    if let Some(panel) = ui.get("StatisticsPanel") {
        column(&mut commands, panel);
        for (heading, labels) in DERIVED {
            let h = text(&mut commands, heading, &fonts.heading, HEADING);
            commands.entity(h).insert(Node { margin: UiRect::vertical(Val::Px(2.0)), ..default() });
            commands.entity(panel).add_child(h);
            for label in labels.iter() {
                let l = text(&mut commands, label, &fonts.text, DARK);
                let v = text(&mut commands, "", &fonts.text, DARK);
                let line = commands
                    .spawn(Node { width: Val::Percent(100.0), justify_content: JustifyContent::SpaceBetween, ..default() })
                    .add_children(&[l, v])
                    .id();
                commands.entity(panel).add_child(line);
                derived.push(v);
            }
        }
    }
    win.open = Some(Open { person, ui, rows, derived, last: -1.0, panels, shown: None });
}

/// The levels, a few times a second (they train as the character acts).
pub fn update(mut win: ResMut<StatsWindow>, game: Res<Game>, time: Res<Time>, mut texts: Query<&mut Text>, mut nodes: Query<&mut Node>) {
    let Some(o) = win.open.as_mut() else { return };
    let now = time.elapsed_secs();
    if now - o.last < 0.25 {
        return;
    }
    o.last = now;
    let f = &game.sim.arena.f[o.person];
    let p = &game.sim.folk[o.person];
    for &(s, level, fill) in &o.rows {
        let v = f.level(s);
        if let Ok(mut t) = texts.get_mut(level) {
            let shown = format!("{}", v.floor() as i32);
            if t.0 != shown {
                t.0 = shown;
            }
        }
        if let Ok(mut n) = nodes.get_mut(fill) {
            n.width = Val::Percent(v.fract() * 100.0);
        }
    }
    // the derived figures
    let ec = kenshi_char::encumbrance::EncumbranceConstants::default();
    let strength = kenshi_char::encumbrance::strength_level(f.level(StatStrength), 1.0);
    let capacity = ec.carry_weight_mult * strength + ec.encumbrance_base;
    let hc = &game.sim.arena.sh.hc;
    let t = (f.level(StatToughness) * 0.01).clamp(0.0, 1.0);
    let resistance = kenshi_char::medical::lerp(t, hc.damage_resistance_min, hc.damage_resistance_max);
    let ko = kenshi_char::medical::Medical::ko_point(&f.stats, &game.sim.arena.sh.mc);
    let values = [
        format!("x{:.2}", f.wielded.cut_factor.max(f.wielded.blunt_factor)),
        format!("x{:.2}", f.attack_speed),
        format!("{:.0} kg", capacity),
        format!("{:.0}%", resistance * 100.0),
        format!("{:.0}", ko),
        format!("{:.0} mph", f.run * 0.2237),
        format!("{:.0} mph", p.speed * 0.1 * 2.237),
    ];
    for (e, v) in o.derived.iter().zip(values) {
        if let Ok(mut t) = texts.get_mut(*e)
            && t.0 != v
        {
            t.0 = v;
        }
    }
}

/// @fn F047303
///
/// A stat row hovered fills the description panels (a stat already shown is left): the first
/// with what the stat affects and how it trains (F047302), the second with "Next Level:" (its
/// bar, the way to the next level as a percentage), the muscle note, "Description:" and the
/// stat's description. ((testing) KENSHI_STATS_HOVER=<stat id>: that stat as if hovered.)
#[allow(clippy::too_many_arguments)]
pub fn hover(
    mut commands: Commands,
    mut win: ResMut<StatsWindow>,
    game: Res<Game>,
    gui: Res<GuiRes>,
    assets: Res<AssetServer>,
    rows: Query<(&StatRow, &RelativeCursorPosition)>,
    children: Query<&Children>,
) {
    let Some(o) = win.open.as_mut() else { return };
    let forced = std::env::var("KENSHI_STATS_HOVER")
        .ok()
        .and_then(|v| v.parse::<i32>().ok())
        .and_then(|n| stat_tips::STATS.iter().find(|s| s.stat as i32 == n))
        .map(|s| s.stat);
    let Some(stat) = rows.iter().find(|(_, c)| c.cursor_over()).map(|(r, _)| r.0).or(forced) else { return };
    if o.shown == Some(stat) {
        return;
    }
    o.shown = Some(stat);
    let font = stat_tips::font(&gui, &assets, "Kenshi_StandardFont_Medium");
    for p in o.panels.iter().flatten() {
        if let Ok(c) = children.get(*p) {
            for e in c.iter() {
                commands.entity(e).despawn();
            }
        }
    }
    let sim = &game.sim;
    if let Some(p) = o.panels[0] {
        tooltip_ui::lines_in(&mut commands, p, &stat_tips::affected(sim, o.person, stat).join("\n"), &font, DARK);
    }
    if let Some(p) = o.panels[1] {
        // "Next Level:" (#afa68b), its bar line (F042418) and "{n}%"
        let next = stat_tips::next_level(sim, o.person, stat);
        tooltip_ui::lines_in(&mut commands, p, &format!("Next Level:\t{}%\tk", (next * 100.0) as i32), &font, DARK);
        let fill = commands
            .spawn((Node { width: Val::Percent(next * 100.0), height: Val::Percent(100.0), ..default() }, BackgroundColor(Color::srgb(0.62, 0.5, 0.26))))
            .id();
        let bar = commands
            .spawn((
                Node { width: Val::Percent(100.0), height: Val::Px(4.0), margin: UiRect::vertical(Val::Px(2.0)), ..default() },
                BackgroundColor(Color::srgba(0.1, 0.09, 0.07, 0.8)),
            ))
            .add_child(fill)
            .id();
        commands.entity(p).add_child(bar);
        tooltip_ui::lines_in(&mut commands, p, &stat_tips::description(stat).join("\n"), &font, DARK);
    }
}

/// (testing) KENSHI_STATS_AT=<frame>: C pressed at that frame.
pub fn script(mut frames: Local<u32>, mut keys: ResMut<ButtonInput<KeyCode>>) {
    *frames += 1;
    if std::env::var("KENSHI_STATS_AT").ok().and_then(|f| f.parse::<u32>().ok()) == Some(*frames) {
        keys.press(KeyCode::KeyC);
    }
}
