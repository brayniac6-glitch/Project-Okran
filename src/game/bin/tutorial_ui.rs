//! Kenshi's tutorials (TutorialManager: F049922 the registry, F049781 the panel, F049790 the
//! tutorials window).
//!
//! A tutorial is a title and its pages. One that starts is not shown at once: it waits as a tip
//! (F049784: a Kenshi_TutorialTooltipPanel row, its name on NameButton and an X), the tips
//! stacked up from the bottom of the tips panel (TooltipsPanel's place, the screen's left;
//! F049741), a new one flashing white and sounding "Thing_Complete". Its name shows it in the
//! panel (Kenshi_TutorialPanel.layout's TutorialWindow, F049783 -> F049778): one page at a
//! time, "1 / 5" under it, PREVIOUS (not enabled on the first page), the next button and
//! DISMISS (not on the last page; F049770). The next button reads FINISH on the last page, else
//! SKIP for a page whose step asks the player to do something (its +0x30 flag 0), else
//! CONTINUE. FINISH, DISMISS and the tip's X end it (F049758: its tip gone, done); the window's
//! own close only hides it (F049730), the tutorial keeping its page. While a tutorial is shown
//! its page's step is tested each frame (F049782 -> F049746, `step_done`): one that answers
//! turns the page by itself; the last page's only stops the testing.
//! A tutorial is done once (the seen ones kept, Kenshi in ./__tutorials.data, the rewrite in
//! %APPDATA%\kenshi-rewrite\tutorials.txt) and starts only with the options' "Tutorials" on. The main panel's HLP opens the tutorials window
//! (Kenshi_TutorialsWindow.layout, "TUTORIALS"): every tutorial, ACTIVATE showing the one
//! chosen again.
//!
//! The texts are read from the player's own kenshi_x64.exe (`tutorial_table`); a game whose
//! texts are not where this build's are has no tutorials.
//!
//! What starts each one is TutorialManager's update (F049787): every 2 s, with the tutorials
//! on, each tutorial not done, started or taken off asks its own start test (TutorialItem
//! vtable slot 2, `should_start`), in the registry's order (F049922); those that answer start
//! together, their tips added at once and "Thing_Complete" sounded once. (assumption) A new
//! tip's white flash fades over a second.
//!
//! A page may point at the GUI it speaks of (`pointer`): a yellow box over that widget.
use super::Game;
use super::build_ui::{ListRow, list_rows};
use super::tutorial_table::{POINTERS, TUTORIALS};
use bevy::prelude::*;
use kenshi_gui::{Built, GuiClick, GuiRes, SetCaption, SetVisible};
use std::collections::{HashMap, HashSet, VecDeque};

/// The tutorials window's list rows.
const LIST: u8 = 40;

pub struct Tutorial {
    pub id: &'static str,
    pub title: String,
    pub pages: Vec<String>,
}

#[derive(Resource, Default)]
pub struct Tutorials {
    list: Vec<Tutorial>,
    seen: HashSet<String>,
    queue: VecDeque<usize>,
    /// The tutorial shown, its page, its panel.
    showing: Option<(usize, usize, Built)>,
    /// The tutorials window: its widgets, the chosen tutorial, the list's rows, the page shown.
    window: Option<(Built, Option<usize>, Option<Entity>, usize)>,
    /// F049787's check timer (0x142072c84: 2 s at first, again 2 s after each check).
    check_in: Option<f32>,
    /// Tutorial_WhatDoIDo's peace (its +0x88: 2 a check none of the player's is fighting, out
    /// of it or in a bed or cage, else 0).
    peace: f32,
    /// Tutorial_HiredRecruit's count of the player's characters (its +0x88, 0 until the first
    /// check).
    recruits: u32,
    /// Tutorial_HiredRecruit's recruit (its +0x90 handle: the last of the player's characters
    /// as it started, F050058).
    recruit: Option<usize>,
    /// Each tutorial's TutorialItem: its page (+0x3c, kept while it is hidden and shown again:
    /// F049778 shows it at the page it was on) and whether its steps run (+0xc: F049745 sets it
    /// as it is shown, F049746 clears it as the last step's test answers).
    items: HashMap<usize, (usize, bool)>,
    /// The steps' own fields (past the step's +0x38), by tutorial and page.
    steps: HashMap<(usize, usize), Step>,
    /// Started (TutorialItem +0x38 1): out of the waiting list (F049787 moves them).
    started: HashSet<usize>,
    /// Taken off the waiting list without starting (F049768, the manager's +0x68 list: the
    /// crafting / research bench tutorials once a bench is built).
    dropped: HashSet<usize>,
    /// The tutorials window's list scrolled down this many rows (the mouse wheel over it).
    scroll: usize,
    loaded: bool,
    /// The tips waiting (F049784): the tutorial, its row's widgets, its flash and how bright.
    tips: Vec<(usize, Built, Option<Entity>, f32)>,
}

impl Tutorials {
    /// Whether the tutorials window (HLP) is open.
    pub fn window_open(&self) -> bool {
        self.window.is_some()
    }
}

/// A NUL-ended string at virtual address `va` of a PE image.
fn c_string(exe: &[u8], va: u64) -> Option<String> {
    let pe = u32::from_le_bytes(exe.get(0x3c..0x40)?.try_into().ok()?) as usize;
    let n = u16::from_le_bytes(exe.get(pe + 6..pe + 8)?.try_into().ok()?) as usize;
    let opt = u16::from_le_bytes(exe.get(pe + 20..pe + 22)?.try_into().ok()?) as usize;
    let base = u64::from_le_bytes(exe.get(pe + 48..pe + 56)?.try_into().ok()?);
    let rva = va.checked_sub(base)? as usize;
    for i in 0..n {
        let s = pe + 24 + opt + 40 * i;
        let vaddr = u32::from_le_bytes(exe.get(s + 12..s + 16)?.try_into().ok()?) as usize;
        let raw_size = u32::from_le_bytes(exe.get(s + 16..s + 20)?.try_into().ok()?) as usize;
        let raw = u32::from_le_bytes(exe.get(s + 20..s + 24)?.try_into().ok()?) as usize;
        if (vaddr..vaddr + raw_size).contains(&rva) {
            let at = raw + rva - vaddr;
            let end = exe.get(at..)?.iter().position(|&b| b == 0)? + at;
            let bytes = &exe[at..end];
            // the game's texts are plain text: anything else is not where this build's are
            if bytes.is_empty() || bytes.iter().any(|&b| b < 0x20 && b != b'\n') {
                return None;
            }
            return Some(String::from_utf8_lossy(bytes).into_owned());
        }
    }
    None
}

/// The tutorials' texts from the install's game.
pub fn texts(root: &std::path::Path) -> Vec<Tutorial> {
    let Ok(exe) = std::fs::read(root.join("kenshi_x64.exe")) else { return Vec::new() };
    TUTORIALS
        .iter()
        .filter_map(|(id, _, title, pages)| {
            let title = c_string(&exe, *title)?;
            let pages = pages.iter().map(|p| c_string(&exe, *p)).collect::<Option<Vec<_>>>()?;
            Some(Tutorial { id, title, pages })
        })
        .collect()
}

fn seen_path() -> std::path::PathBuf {
    kenshi_io::cfg::user_dir().join("tutorials.txt")
}

impl Tutorials {
    /// Start tutorial `id` (once; with the option on).
    fn want(&mut self, id: &str, on: bool) {
        if !on || self.seen.contains(id) {
            return;
        }
        if let Some(k) = self.list.iter().position(|t| t.id == id)
            && !self.queue.contains(&k)
            && self.showing.as_ref().is_none_or(|s| s.0 != k)
        {
            self.started.insert(k);
            self.queue.push_back(k);
            // (testing) KENSHI_TUTORIAL_LOG: each tutorial as it starts
            if std::env::var("KENSHI_TUTORIAL_LOG").is_ok() {
                eprintln!("tutorial: start {id}");
            }
        }
    }

    /// The options' Reset Tutorials: every tutorial shown again.
    /// @fn F032929
    ///
    /// The options' Reset Tutorials: none seen any more (Kenshi deletes ./__tutorials.data),
    /// the tips waiting gone, none queued.
    pub fn reset(&mut self, commands: &mut Commands) {
        self.seen.clear();
        self.save_seen();
        for (_, ui, ..) in self.tips.drain(..) {
            for r in ui.roots {
                commands.entity(r).try_despawn();
            }
        }
        self.queue.clear();
        self.started.clear();
        self.dropped.clear();
    }

    fn save_seen(&self) {
        let mut v: Vec<&String> = self.seen.iter().collect();
        v.sort();
        let _ = std::fs::create_dir_all(kenshi_io::cfg::user_dir());
        let _ = std::fs::write(seen_path(), v.iter().map(|s| format!("{s}\n")).collect::<String>());
    }
}

fn window_size(windows: &Query<&Window>) -> [f32; 2] {
    windows.iter().next().map_or([1600.0, 900.0], |w| kenshi_gui::ui::screen(w))
}

fn show_page(commands: &mut Commands, t: &Tutorial, page: usize, ui: &Built) {
    if let Some(e) = ui.get("TutorialWindow.Caption") {
        commands.queue(SetCaption(e, t.title.clone()));
    }
    if let Some(e) = ui.get("TutorialDescription") {
        commands.queue(SetCaption(e, t.pages.get(page).cloned().unwrap_or_default()));
    }
    if let Some(e) = ui.get("PagingText") {
        commands.queue(SetCaption(e, format!("{} / {}", page + 1, t.pages.len())));
    }
    // F049770: the next button FINISH on the last page, else SKIP for a step of flag 0 (its
    // +0x30), else CONTINUE; DISMISS shown (vtable 0x18) but on the last; PREVIOUS enabled
    // (vtable 0x28, MyGUI's setEnabled) but on the first
    let last = page + 1 >= t.pages.len();
    if let Some(e) = ui.get("NextTutorialButton") {
        let caption = if last {
            "FINISH"
        } else if page_step(t.id, page).0 {
            "SKIP"
        } else {
            "CONTINUE"
        };
        commands.queue(SetCaption(e, caption.to_string()));
    }
    if let Some(e) = ui.get("PrevTutorialButton") {
        if page > 0 {
            commands.entity(e).remove::<kenshi_gui::ui::Disabled>();
        } else {
            commands.entity(e).insert(kenshi_gui::ui::Disabled);
        }
    }
    if let Some(e) = ui.get("DismissButton") {
        commands.queue(SetCaption(e, "DISMISS".to_string()));
        commands.queue(SetVisible(e, !last));
    }
}

#[allow(clippy::too_many_arguments)]
pub fn update(
    mut commands: Commands,
    mut tut: ResMut<Tutorials>,
    game: Res<Game>,
    gui: Res<GuiRes>,
    assets: Res<AssetServer>,
    mut clicks: MessageReader<GuiClick>,
    windows: Query<&Window>,
    rows: Query<(&Interaction, &ListRow), Changed<Interaction>>,
    (build, prospect, time, settings): (Option<Res<super::build_ui::BuildMode>>, Res<super::prospect_ui::ProspectWindow>, Res<Time>, Option<Res<super::options_ui::Settings>>),
    mut wheel: MessageReader<bevy::input::mouse::MouseWheel>,
    (mut hooked, mut hooked_open): (Local<bool>, Local<bool>),
    (mut sound, mut nodes, act, header): (Option<ResMut<super::sound::Sound>>, Query<&mut Node>, super::bindings::Actions, kenshi_gui::WindowButtons),
    (editor, new_game, research, pointer): (Option<Res<super::editor::Editor>>, Option<Res<super::menu::Menu>>, Res<super::research_ui::ResearchWindow>, Res<super::cursor::Pointer>),
    (rig, stats): (Option<Res<super::camera::CameraRig>>, Option<Res<super::stats_ui::StatsWindow>>),
) {
    let size = window_size(&windows);
    if !tut.loaded {
        tut.loaded = true;
        tut.list = texts(&game.root);
        tut.seen = std::fs::read_to_string(seen_path()).map(|t| t.lines().map(str::to_string).collect()).unwrap_or_default();
        // (testing) KENSHI_TUTORIAL=<id>: that one now, seen or not
        if let Ok(id) = std::env::var("KENSHI_TUTORIAL") {
            tut.seen.remove(&id);
            tut.want(&id, true);
        }
    }
    // the options' "Tutorials" (F049785 as it changes: off, the panel hidden and the tips
    // waiting gone, not seen; none started while off)
    let on = settings.as_ref().is_none_or(|s| s.on("tutorials"));
    if !on {
        if let Some((_, _, ui)) = tut.showing.take() {
            for r in ui.roots {
                commands.entity(r).try_despawn();
            }
        }
        for (_, ui, ..) in tut.tips.drain(..) {
            for r in ui.roots {
                commands.entity(r).try_despawn();
            }
        }
    }
    let mut clicked: Vec<GuiClick> = clicks.read().cloned().collect();
    // controls.cfg's toggle_help (F1; F031456's id 7): as the main panel's HLP ((assumption) the
    // same window)
    if act.just("toggle_help") {
        clicked.push(GuiClick { widget: Entity::PLACEHOLDER, name: "ShortcutHelpButton".into() });
    }
    // (testing) KENSHI_TUTORIALS_OPEN=<seconds>[,<rows>]: the tutorials window opened then, its
    // list scrolled that many rows
    if let Ok(v) = std::env::var("KENSHI_TUTORIALS_OPEN")
        && !*hooked_open
    {
        let mut it = v.split(',');
        let at: f32 = it.next().and_then(|t| t.parse().ok()).unwrap_or(10.0);
        if time.elapsed_secs() > at {
            *hooked_open = true;
            clicked.push(GuiClick { widget: Entity::PLACEHOLDER, name: "ShortcutHelpButton".into() });
            tut.scroll = it.next().and_then(|r| r.parse().ok()).unwrap_or(0);
        }
    }
    // (testing) KENSHI_TUTORIALS_WINDOW: the tutorials window opened (as HLP), the second chosen
    if std::env::var("KENSHI_TUTORIALS_WINDOW").is_ok() && !*hooked && time.elapsed_secs() > 5.0 {
        *hooked = true;
        clicked.push(GuiClick { widget: Entity::PLACEHOLDER, name: "ShortcutHelpButton".into() });
    }
    // F049787 (TutorialManager's update, from F044307): with the tutorials on, every 2 s
    // (0x142072c84 less the frame's time, 0x142133790; (assumption) the real one, as
    // sound.rs takes it) each tutorial still waiting asks its shouldStart (TutorialItem vtable
    // slot 2), in the registry's order; those that answer start (+0x38 1) and become tips
    let dt = time.delta_secs();
    let facts = Facts {
        game: &game,
        placing: build.as_ref().is_some_and(|b| b.placing()),
        prospecting: prospect.is_open(),
        overview_tab: research.tab(),
        pointer: pointer.mode,
        editor: editor.is_some(),
        new_game: new_game.is_some(),
        following: rig.as_ref().is_some_and(|r| r.follow.is_some()),
        stats_open: stats.as_ref().is_some_and(|s| s.is_open()),
        highlight: act.held("highlight"),
    };
    let left = tut.check_in.get_or_insert(2.0);
    if on {
        *left -= dt;
    }
    if on && *left <= 0.0 {
        tut.check_in = Some(2.0);
        let mut want: Vec<&'static str> = Vec::new();
        for k in 0..tut.list.len() {
            let id = tut.list[k].id;
            if tut.seen.contains(id) || tut.started.contains(&k) || tut.dropped.contains(&k) {
                continue;
            }
            match should_start(&mut tut, k, &facts) {
                Some(true) => want.push(id),
                Some(false) => {}
                None => {
                    tut.dropped.insert(k);
                }
            }
        }
        for id in want {
            tut.want(id, on);
        }
    }
    // the tutorials window: HLP opens and closes it, ACTIVATE shows the one chosen
    let mut activate = None;
    for c in &clicked {
        match c.name.as_str() {
            "ShortcutHelpButton" => {
                if let Some((w, ..)) = tut.window.take() {
                    for r in w.roots {
                        commands.entity(r).try_despawn();
                    }
                } else {
                    let mut defs = gui.0.layout("Kenshi_TutorialsWindow.layout");
                    if let Some(d) = defs.first_mut()
                        && let kenshi_gui::res::Pos::Real(r) = d.pos
                    {
                        d.pos = kenshi_gui::res::Pos::Real([0.5 - r[2] * 0.5, 0.2, r[2], r[3]]);
                    }
                    let ui = kenshi_gui::ui::spawn(&mut commands, &gui.0, &assets, &defs, None, size);
                    for r in &ui.roots {
                        commands.entity(*r).insert(GlobalZIndex(65));
                    }
                    // F049790: the list, the chosen one's pages beside it (<< >>), ACTIVATE
                    if let Some(e) = ui.get("Root.Caption") {
                        commands.queue(SetCaption(e, "TUTORIALS".to_string()));
                    }
                    if let Some(e) = ui.get("ActivateButton") {
                        commands.queue(SetCaption(e, "ACTIVATE".to_string()));
                    }
                    tut.window = Some((ui, Some(0), None, 0));
                    redraw_list(&mut commands, &mut tut, &gui, &assets);
                }
            }
            "ActivateButton" => activate = tut.window.as_ref().and_then(|w| w.1),
            "NextTutorialButton" | "PrevTutorialButton" if tut.window.as_ref().is_some_and(|(w, ..)| w.get(&c.name) == Some(c.widget)) => {
                let d = if c.name == "NextTutorialButton" { 1isize } else { -1 };
                let n = tut.window.as_ref().and_then(|w| w.1).and_then(|k| tut.list.get(k)).map_or(1, |t| t.pages.len());
                if let Some(w) = tut.window.as_mut() {
                    w.3 = (w.3 as isize + d).clamp(0, n as isize - 1) as usize;
                }
                redraw_list(&mut commands, &mut tut, &gui, &assets);
            }
            // the tutorials window's X (the header button with the Event "close", F047288)
            "Button" if tut.window.as_ref().is_some_and(|(w, ..)| header.closes(c, &w.roots)) => {
                if let Some((w, ..)) = tut.window.take() {
                    for r in w.roots {
                        commands.entity(r).try_despawn();
                    }
                }
            }
            _ => {}
        }
    }
    // the wheel scrolls the window's list (a row a notch), as Kenshi_ListBox does
    let notches: f32 = wheel.read().map(|w| w.y.signum()).sum();
    if tut.window.is_some() && notches != 0.0 {
        // no further than leaves the list's last rows filling it (its client height over the
        // rows' 18 px)
        let visible = tut
            .window
            .as_ref()
            .and_then(|(ui, ..)| ui.get("TutorialList").and_then(|l| ui.sizes.get(&l)))
            .map_or(12, |s| (s[1] * 0.96 / (18.0 * kenshi_gui::res::ui_scale())).floor().max(1.0) as usize);
        let most = tut.list.len().saturating_sub(visible);
        let to = (tut.scroll as f32 - notches).clamp(0.0, most as f32) as usize;
        if to != tut.scroll {
            tut.scroll = to;
            redraw_list(&mut commands, &mut tut, &gui, &assets);
        }
    }
    if tut.window.is_some()
        && let Some(k) = rows.iter().find(|(i, r)| **i == Interaction::Pressed && r.0 == LIST).map(|(_, r)| r.1 + tut.scroll)
    {
        if let Some(w) = tut.window.as_mut() {
            w.1 = Some(k);
            w.3 = 0;
        }
        redraw_list(&mut commands, &mut tut, &gui, &assets);
    }
    // ACTIVATE: the chosen one a tip again
    if let Some(k) = activate {
        tut.queue.retain(|q| *q != k);
        tut.queue.push_front(k);
    }
    // the panel's buttons
    if let Some((k, page, ui)) = tut.showing.as_ref().map(|(k, p, u)| (*k, *p, u.clone())) {
        let hit = |n: &str| clicked.iter().any(|c| ui.get(n) == Some(c.widget));
        // the window's own close only hides it (F049742); its tip stays
        let closed = clicked.iter().any(|c| header.closes(c, &ui.roots));
        if closed {
            tut.showing = None;
            for r in ui.roots {
                commands.entity(r).try_despawn();
            }
            return;
        }
        let (next, prev, dismiss) = (hit("NextTutorialButton"), hit("PrevTutorialButton"), hit("DismissButton"));
        let pages = tut.list[k].pages.len();
        let turn = if prev && page > 0 {
            Some(page - 1)
        } else if next && page + 1 < pages {
            Some(page + 1)
        } else {
            None
        };
        if let Some(p) = turn {
            // F049775 / F049776: the step left (vtable slot 2), the next one entered (slot 0)
            turn_to(&mut commands, &mut tut, k, p, &ui, &facts);
        } else if next || dismiss {
            // FINISH or DISMISS: done (F049758)
            finish(&mut commands, &mut tut, k);
        }
    }
    // F049782 (the panel's update) -> F049746 (TutorialItem vtable slot 4): while its steps run,
    // the shown page's step tested (its vtable slot 1); one that answers turns the page (F049770
    // redrawing it), the last page's stops the testing (+0xc 0)
    if let Some((k, page, ui)) = tut.showing.as_ref().map(|(k, p, u)| (*k, *p, u.clone()))
        && tut.items.get(&k).is_some_and(|i| i.1)
        && step_done(&mut tut, k, page, &facts, dt)
    {
        if page + 1 < tut.list[k].pages.len() {
            turn_to(&mut commands, &mut tut, k, page + 1, &ui, &facts);
        } else if let Some(i) = tut.items.get_mut(&k) {
            i.1 = false;
        }
    }
    // the tips' rows: a name shows its tutorial, an X ends it
    let mut show: Option<usize> = None;
    let mut end: Option<usize> = None;
    for c in &clicked {
        for (k, ui, ..) in &tut.tips {
            if ui.get("NameButton") == Some(c.widget) {
                show = Some(*k);
            }
            if ui.get("CloseButton") == Some(c.widget) {
                end = Some(*k);
            }
        }
    }
    if let Some(k) = end {
        finish(&mut commands, &mut tut, k);
    }
    // the ones started become tips (F049784), a new one flashing, "Thing_Complete"
    let mut added = false;
    while let Some(k) = tut.queue.pop_front() {
        if tut.tips.iter().any(|t| t.0 == k) {
            continue;
        }
        let mut defs = gui.0.layout("Kenshi_TutorialTooltipPanel.layout");
        let scale = kenshi_gui::res::ui_scale();
        // F049774: the panel's width, the layout's height at the UI scale
        let (w, h) = ((size[0] * 0.130208).floor(), (25.0 * scale).floor());
        if let Some(d) = defs.first_mut() {
            d.pos = kenshi_gui::res::Pos::Px([0.0, 0.0, 250.0, 25.0]);
            d.align = kenshi_gui::res::Align::parse("Stretch");
        }
        // the row's place, its parts fitted to it by their align
        let holder = commands
            .spawn((Node { position_type: PositionType::Absolute, width: Val::Px(w), height: Val::Px(h), ..default() }, GlobalZIndex(84)))
            .id();
        let mut ui = kenshi_gui::ui::spawn_design(&mut commands, &gui.0, &assets, &defs, Some(holder), [250.0, 25.0], [w, h]);
        ui.roots = vec![holder];
        if let Some(b) = ui.get("NameButton") {
            commands.queue(SetCaption(b, tut.list[k].title.clone()));
        }
        // its flash: a WhiteSkin over it, white
        let flash = ui.roots.first().map(|&r| {
            let f = commands
                .spawn((
                    Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() },
                    BackgroundColor(Color::WHITE),
                    Pickable::IGNORE,
                ))
                .id();
            commands.entity(r).add_child(f);
            f
        });
        tut.tips.push((k, ui, flash, 1.0));
        added = true;
    }
    if added && let Some(s) = sound.as_mut() {
        s.post("Thing_Complete", super::sound::Channel::Ui);
    }
    // laid up from the tips panel's bottom (TooltipsPanel: 0.462963 of the screen), the last at
    // the bottom (F049741)
    let scale = kenshi_gui::res::ui_scale();
    let h = (25.0 * scale).floor();
    let bottom = size[1] * 0.462963;
    let dt = time.delta_secs();
    let n = tut.tips.len();
    for (i, (_, ui, flash, a)) in tut.tips.iter_mut().enumerate() {
        if let Some(&r) = ui.roots.first()
            && let Ok(mut node) = nodes.get_mut(r)
        {
            node.left = Val::Px(0.0);
            node.top = Val::Px(bottom - (n - i) as f32 * h);
        }
        if let Some(f) = *flash {
            *a = (*a - dt).max(0.0);
            commands.entity(f).insert(BackgroundColor(Color::srgba(1.0, 1.0, 1.0, *a)));
            if *a <= 0.0 {
                commands.entity(f).try_despawn();
                *flash = None;
            }
        }
    }
    let Some(k) = show else { return };
    if let Some((_, _, ui)) = tut.showing.take() {
        for r in ui.roots {
            commands.entity(r).try_despawn();
        }
    }
    let mut defs = gui.0.layout("Kenshi_TutorialPanel.layout");
    // the tutorial window by the screen's left, under the information panel's top (assumption)
    for d in &mut defs {
        for c in &mut d.children {
            if c.name == "TutorialWindow"
                && let kenshi_gui::res::Pos::Real(r) = c.pos
            {
                c.pos = kenshi_gui::res::Pos::Real([0.01, 0.12, r[2], r[3]]);
                // a caption, so the window's caption part is named (TutorialWindow.Caption)
                c.props.push(("Caption".into(), String::new()));
            }
        }
    }
    let ui = kenshi_gui::ui::spawn(&mut commands, &gui.0, &assets, &defs, None, size);
    for r in &ui.roots {
        commands.entity(*r).insert((GlobalZIndex(85), Pickable::IGNORE));
    }
    if let Some(e) = ui.get("TooltipsPanel") {
        commands.queue(SetVisible(e, false));
    }
    // F049778: shown at the page it was on, its steps running and that page's step entered
    // (F049745: +0xc 1, the step's vtable slot 0)
    let page = tut.items.get(&k).map_or(0, |i| i.0).min(tut.list[k].pages.len().saturating_sub(1));
    tut.items.insert(k, (page, true));
    enter(&mut tut, k, page, &facts);
    show_page(&mut commands, &tut.list[k], page, &ui);
    tut.showing = Some((k, page, ui));
}

/// Tutorial `k` turned to `page` (F049775 / F049776 / F049746): the page's step entered, the
/// panel redrawn (F049770).
fn turn_to(commands: &mut Commands, tut: &mut Tutorials, k: usize, page: usize, ui: &Built, f: &Facts) {
    if let Some(i) = tut.items.get_mut(&k) {
        i.0 = page;
    }
    enter(tut, k, page, f);
    show_page(commands, &tut.list[k], page, ui);
    // (testing) KENSHI_TUTORIAL_LOG: each page turned to
    if std::env::var("KENSHI_TUTORIAL_LOG").is_ok() {
        eprintln!("tutorial: {} page {}", tut.list[k].id, page + 1);
    }
    if let Some(s) = tut.showing.as_mut() {
        s.1 = page;
    }
}

/// A page's step test (`page_step`).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Check {
    /// A text step (F04e7b0) or one whose test never answers (F049734; and those that only move
    /// the pointer, F049980, F050163 .. F050172, F050199, F050208).
    None,
    /// F049962: the camera's centre moved over the ground (the camera_center node, +0x58, its
    /// x or z) and the camera itself up or down (the camera_node, +0x70, its y: a zoom or tilt)
    /// since the step began (F049963), then 5 s (0x141685340).
    CameraUsed,
    /// F049919: the selected object (0x1421345d0) a character of the player's (F044443).
    CharSelected,
    /// F049969: the selected character (0x142133a70) moving (its CharMovement, +0x640, +0x24:
    /// F040650's move vector over 0).
    Moving,
    /// F049972 -> F045487: the camera following someone (the player object's +0x278 handle).
    Following,
    /// F050005: the overview window up (0x14212f4f8, F035045) on its map tab (F035046: 0), then
    /// 5 s.
    MapOpened,
    /// F050011: "highlight" held (0x142133462: the shop signs shown), then 5 s.
    Highlight,
    /// F050023: one of the player's on a First aid (0x19) or Repairing robot (0x3c) task (its
    /// +0x648 +0x68 +0x70 +0x44), then 5 s.
    FirstAid,
    /// F050047: the selected object the recruit (the tutorial's +0x90 handle), or none recorded.
    Recruit,
    /// F050050 -> F042067: a stats window open (the GUI's +0x1c8 list, F042100: StatsWindow,
    /// F047305).
    StatsOpen,
    /// F050054: the overview window up on its squads tab (4).
    SquadsTab,
    /// F050064: the selected object a character of the player's (F049919) down or dead
    /// (vtable 0x358).
    KoSelected,
    /// F050158: the selected object a machine (vtable 0x3b0) built (vtable 0x228's first byte).
    MachineSelected,
    /// F050139: the overview window up on its research or crafting tab (2, 3).
    TechTab,
    /// F050143: the overview window up on its crafting tab (3).
    CraftingTab,
    /// F050205: the selected object (a building's part: its building, vtable 0x3c8 / 0x3d0)
    /// built.
    Built,
}

/// A page's step: whether its next button reads SKIP (the step's +0x30, the base constructor
/// F05243c's flag 0) and its test (vtable slot 1). Read from each tutorial's creator (F049973 ..
/// F050216: the step objects it makes, their constructors' vtables and flags; the session's
/// sa1_tut_flags.py); a page not listed is a text step (F04e7b0 with 1) or a step of flag 1 whose
/// test never answers, CONTINUE.
fn page_step(id: &str, page: usize) -> (bool, Check) {
    use Check::*;
    match (id, page) {
        ("Tutorial_BasicControls", 0) => (true, CameraUsed),
        ("Tutorial_BasicControls", 1) => (true, CharSelected),
        ("Tutorial_BasicControls", 2) => (true, Moving),
        ("Tutorial_BasicControls", 3) => (true, Following),
        ("Tutorial_GUIOverview", 0) => (false, CharSelected),
        ("Tutorial_WhatDoIDo", 1) => (true, MapOpened),
        ("Tutorial_WhatDoIDo_InTown", 1) => (true, Highlight),
        ("Tutorial_Injured_FirstAid", 0) => (true, FirstAid),
        ("Tutorial_HiredRecruit", 0) => (true, Recruit),
        ("Tutorial_HiredRecruit", 1) => (true, StatsOpen),
        ("Tutorial_HiredRecruit", 3) => (true, SquadsTab),
        ("Tutorial_KOd", 1) => (true, KoSelected),
        // F050222 (a character of the player's lockpicking a cage: its AI's +0x650 +0x20 +0x1c0
        // of type 0x4c on a building of type 8, then those in cages kept, then 5 s) and F050077
        // (one of them in a cage, +0x2f8 2, no longer locked: vtable 0x408 / 0x400, F029312)
        // (not ported): the rewrite's lockpicking of cages is not traced to those fields
        ("Tutorial_EscapePrision", 1 | 2) => (true, None),
        ("Tutorial_ProductionBuilding", 1) => (true, MachineSelected),
        ("Tutorial_HowToCraft", 0) => (true, TechTab),
        ("Tutorial_HowToCraft", 1) => (true, CraftingTab),
        ("Tutorial_BuildMode_Construction", 1) => (true, Built),
        _ => (false, None),
    }
}

/// A step's own fields: F049962's moved bits (+0x38), its timer (+0x3c) and where the camera
/// was (+0x40 the camera's height, +0x44 the centre); the others' flag and timer (F050005
/// +0x3c / +0x38, F050011 +0x3c / +0x38, F050023 +0x44 / +0x40).
#[derive(Clone, Copy, Default)]
struct Step {
    bits: u8,
    timer: f32,
    flag: bool,
    at: [f32; 3],
}

/// A step entered (its vtable slot 0): F049963 notes where the camera is, its bits cleared;
/// F050004 clears its flag and timer. (not ported) F050004's F042106 (the GUI's windows
/// closed) and F050049's F042084 (the stats windows closed) as they begin. The others' fields are
/// their constructors' (0, false), kept.
fn enter(tut: &mut Tutorials, k: usize, page: usize, f: &Facts) {
    match page_step(tut.list[k].id, page).1 {
        Check::CameraUsed => {
            let eye = super::camera::eye_of(f.game);
            tut.steps.insert((k, page), Step { at: [f.game.focus.x, eye.y, f.game.focus.z], ..default() });
        }
        Check::MapOpened => {
            tut.steps.insert((k, page), Step::default());
        }
        _ => {}
    }
}

/// @fn F049746
///
/// The page's step's test (`Check`), each frame its tutorial is shown with its steps running;
/// `dt` the frame's time (0x142133790). The selected object (0x1421345d0, F044483) is the
/// building selected, else the first selected character; the selected character (0x142133a70)
/// the first selected.
fn step_done(tut: &mut Tutorials, k: usize, page: usize, f: &Facts, dt: f32) -> bool {
    let sim = &f.game.sim;
    let mut st = tut.steps.get(&(k, page)).copied().unwrap_or_default();
    let char_selected = || f.game.selected_building.is_none() && f.game.selected.first().is_some_and(|&s| sim.folk.get(s).is_some_and(|p| p.player));
    // a step's 5 s (0x141685340) once its flag is up
    let wait = |st: &mut Step, up: bool| {
        if st.flag {
            st.timer += dt;
            st.timer >= 5.0
        } else {
            st.flag = up;
            false
        }
    };
    let done = match page_step(tut.list[k].id, page).1 {
        Check::None => false,
        Check::CameraUsed => {
            if st.bits.count_ones() == 2 {
                st.timer += dt;
                st.timer >= 5.0
            } else {
                if st.bits & 1 == 0 && (f.game.focus.x != st.at[0] || f.game.focus.z != st.at[2]) {
                    st.bits |= 1;
                }
                if st.bits & 2 == 0 && super::camera::eye_of(f.game).y != st.at[1] {
                    st.bits |= 2;
                }
                false
            }
        }
        Check::CharSelected => char_selected(),
        // (assumption) the movement's +0x24 read as the mover's velocity over 0
        Check::Moving => f.game.selected.first().and_then(|&s| sim.folk.get(s)).is_some_and(|p| {
            let v = p.mover.velocity;
            v[0] * v[0] + v[1] * v[1] + v[2] * v[2] > 0.0
        }),
        Check::Following => f.following,
        // ours: the map tab 2
        Check::MapOpened => wait(&mut st, f.overview_tab == Some(2)),
        Check::Highlight => wait(&mut st, f.highlight),
        // (assumption) the task (+0x648 +0x68 +0x70) taken as the AI's current one, as talk.rs
        Check::FirstAid => {
            let up = !st.flag
                && sim.folk.iter().any(|p| {
                    p.player
                        && p.ai.current.as_ref().is_some_and(|c| c.task == kenshi_game::order_refusal::FIRST_AID || c.task == kenshi_game::order_refusal::REPAIRING_ROBOT)
                });
            wait(&mut st, up)
        }
        Check::Recruit => match tut.recruit {
            None => true,
            Some(r) => f.game.selected_building.is_none() && f.game.selected.first() == Some(&r),
        },
        Check::StatsOpen => f.stats_open,
        // (not ported) the overview's squads tab: the rewrite's overview has the research,
        // crafting and map tabs
        Check::SquadsTab => false,
        Check::KoSelected => char_selected() && f.game.selected.first().and_then(|&s| sim.folk.get(s)).is_some_and(|p| p.down || p.dead),
        // (not ported) a town's machines: the rewrite's selected town buildings are not asked
        // for a machine
        Check::MachineSelected => f.game.selected_building.as_ref().is_some_and(|s| match s.place {
            super::building_ui::Place::Player(b) => sim.buildings.get(b).is_some_and(|q| q.done) && {
                let c = sim.building_class(b);
                c.is_production() || matches!(c, kenshi_game::base::BuildingClass::Crafting | kenshi_game::base::BuildingClass::Furnace)
            },
            _ => false,
        }),
        // ours: research 0, crafting 1
        Check::TechTab => matches!(f.overview_tab, Some(0 | 1)),
        Check::CraftingTab => f.overview_tab == Some(1),
        // (assumption) a town's buildings and their parts stand built
        Check::Built => f.game.selected_building.as_ref().is_some_and(|s| match s.place {
            super::building_ui::Place::Player(b) => sim.buildings.get(b).is_some_and(|q| q.done),
            _ => true,
        }),
    };
    tut.steps.insert((k, page), st);
    done
}

/// The box a tutorial page points with (TutorialGUI +0xd0 the case, +0xe0 the box, +0xe8 its
/// flash's way, +0xec its alpha).
#[derive(Default)]
pub struct Pointer {
    case: u8,
    node: Option<Entity>,
    way: f32,
    alpha: f32,
}

/// @fn F049763
/// @fn F049782
///
/// The page shown's pointer (`POINTERS`): a WhiteSkin box in #e8e920 (0.909, 0.913, 0.125) on
/// the Top layer, not taking the mouse, over the widget the case names (F049757:
/// `hud_ui::Hud::pointer_target`, `ResearchWindow::pointer_target`). A new case puts it there
/// at alpha 0; each frame its alpha goes by its way x 0.4 a second within 0.1 .. 0.4, turning
/// at each end (its way 1 at first), and it shows only while its widget does. No case (another
/// page, or none shown) hides it, its way 1 and alpha 0 again (F049728). (stand-in) Kenshi
/// places the box when the page starts (the GUI overview's second page again each frame); here
/// each frame, so it follows a widget that moves. (assumption) The frame's time is the
/// global at 0x142133790.
pub fn pointer(
    mut commands: Commands,
    tut: Res<Tutorials>,
    hud: Res<super::hud_ui::Hud>,
    research: Res<super::research_ui::ResearchWindow>,
    time: Res<Time>,
    widgets: Query<(&ComputedNode, &bevy::ui::UiGlobalTransform, &InheritedVisibility)>,
    mut ptr: Local<Pointer>,
) {
    let case = tut
        .showing
        .as_ref()
        .and_then(|(k, page, _)| POINTERS.iter().find(|(id, _)| *id == tut.list[*k].id).and_then(|(_, c)| c.get(*page).copied()))
        .unwrap_or(0);
    if case != ptr.case {
        ptr.case = case;
        if case == 0 {
            ptr.way = 1.0;
            ptr.alpha = 0.0;
        } else {
            ptr.alpha = 0.0;
        }
    }
    if ptr.way == 0.0 {
        ptr.way = 1.0;
    }
    // (a game unloaded took the box with it)
    if ptr.node.is_some_and(|n| widgets.get(n).is_err() && commands.get_entity(n).is_err()) {
        ptr.node = None;
    }
    // (WhiteSkin is Kenshi_UI.png's white corner: a plain fill)
    let node = *ptr.node.get_or_insert_with(|| {
        commands.spawn((Node { position_type: PositionType::Absolute, ..default() }, BackgroundColor(Color::NONE), GlobalZIndex(TOP), Visibility::Hidden, Pickable::IGNORE, bevy::ui::FocusPolicy::Pass)).id()
    });
    if case == 0 {
        commands.entity(node).try_insert(Visibility::Hidden);
        return;
    }
    // the widget and its rect (physical pixels)
    let target = hud.pointer_target(case).or_else(|| research.pointer_target(case).map(|e| super::hud_ui::PointerTarget { main: e, rects: vec![e], shape: super::hud_ui::PointerShape::One }));
    let rect_of = |e: Entity| {
        widgets.get(e).ok().map(|(c, t, _)| {
            let min = t.translation - c.size * 0.5;
            (Rect::from_corners(min, min + c.size), c.inverse_scale_factor)
        })
    };
    let placed = target.as_ref().and_then(|t| {
        let rects: Vec<(Rect, f32)> = t.rects.iter().filter_map(|&e| rect_of(e)).collect();
        let (first, inv) = *rects.first()?;
        let r = match t.shape {
            super::hud_ui::PointerShape::One => first,
            super::hud_ui::PointerShape::ToBottom => Rect::new(first.min.x, first.min.y, first.max.x, 1080.0),
            super::hud_ui::PointerShape::Span => Rect::new(first.min.x, first.min.y, first.max.x, rects.last().map_or(first.max.y, |l| l.0.max.y)),
            super::hud_ui::PointerShape::Union => rects.iter().fold(first, |a, (b, _)| a.union(*b)),
        };
        let shown = widgets.get(t.main).is_ok_and(|(_, _, v)| v.get());
        Some((r, inv, shown))
    });
    let Some((r, inv, shown)) = placed else {
        commands.entity(node).try_insert(Visibility::Hidden);
        return;
    };
    // its flash
    let dt = time.delta_secs();
    ptr.alpha = (ptr.alpha + ptr.way * dt * 0.4).clamp(0.1, 0.4);
    if ptr.way > 0.0 {
        if ptr.alpha >= 0.4 {
            ptr.way = -1.0;
        }
    } else if ptr.alpha <= 0.1 {
        ptr.way = 1.0;
    }
    let alpha = ptr.alpha;
    commands.entity(node).try_insert((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(r.min.x * inv),
            top: Val::Px(r.min.y * inv),
            width: Val::Px(r.width().max(0.0) * inv),
            height: Val::Px((r.max.y - r.min.y).max(0.0) * inv),
            ..default()
        },
        if shown { Visibility::Visible } else { Visibility::Hidden },
        BackgroundColor(Color::srgba(0.909, 0.913, 0.125, alpha)),
    ));
}

/// Kenshi's Top layer (over the tooltips' ToolTip, core_layer.xml).
const TOP: i32 = 310;

/// @fn F049758
///
/// Tutorial `k` done: hidden if shown, its tip gone, kept as seen.
fn finish(commands: &mut Commands, tut: &mut Tutorials, k: usize) {
    if tut.showing.as_ref().is_some_and(|s| s.0 == k)
        && let Some((_, _, ui)) = tut.showing.take()
    {
        for r in ui.roots {
            commands.entity(r).try_despawn();
        }
    }
    if let Some(at) = tut.tips.iter().position(|t| t.0 == k) {
        let (_, ui, ..) = tut.tips.remove(at);
        for r in ui.roots {
            commands.entity(r).try_despawn();
        }
    }
    let id = tut.list[k].id.to_string();
    tut.seen.insert(id);
    tut.save_seen();
}

/// What the tutorials' start tests read beyond the simulation.
struct Facts<'a> {
    game: &'a Game,
    /// The build mode placing a building (its +0x28, F036192: the ghost).
    placing: bool,
    /// The prospecting window up (0x14212ea60's widget visible).
    prospecting: bool,
    /// The overview window open and its tab (ours: 0 research, 1 crafting, ...; Kenshi's tab
    /// control: 2 research, 3 crafting).
    overview_tab: Option<u8>,
    /// The pointer the interface shows (0x1421337e8, CursorType).
    pointer: u8,
    /// The character editor up ((assumption) 0x142133970: set while it is, as
    /// AnimationClassHuman::painPosture F037181 and the camera test F039194 skip then; null in
    /// play).
    editor: bool,
    /// The new game panel up (F042026: 0x142135338's widget visible).
    new_game: bool,
    /// The camera following someone (the player object's +0x278 handle set, F045487).
    following: bool,
    /// A stats window open (the GUI's +0x1c8 list, F042067).
    stats_open: bool,
    /// controls.cfg's "highlight" held (0x142133462).
    highlight: bool,
}

/// The Cannibals' faction (0x14173cb50, "518-gamedata.base").
const CANNIBALS: &str = "518-gamedata.base";

/// Each tutorial's shouldStart (TutorialItem vtable slot 2: F049974, F050001, F050007 ..
/// F050217), asked by F049787 every 2 s while it waits: Some(true) to start it; None for one
/// that takes itself off the waiting list unstarted (F049768). The player's characters are the
/// player object's +0x2b0 list (F045474): (assumption) the rewrite's people of the player, the
/// dead and the animals among them. Buildings are BuildingFinder F051439 over the player's
/// faction (the player object's +0x2a0), by its function mask (bit 1 << BuildingFunction,
/// F022788's bt; 0xffffff all): 1 BF_ANY, 8 BF_RESEARCH, 0x400 BF_CRAFTING. A building's
/// construction state (vtable 0x228, F023155: +0x160) is built (its first byte) and the work
/// done (+0x164).
fn should_start(tut: &mut Tutorials, k: usize, f: &Facts) -> Option<bool> {
    let sim = &f.game.sim;
    let mine: Vec<&kenshi_game::sim::Person> = sim.folk.iter().filter(|p| p.player).collect();
    // F045533's vtable 0x30 (F039191): down, dead, carried or a ragdoll
    let out_of_it = |p: &kenshi_game::sim::Person| p.down || p.dead || p.carried_by.is_some();
    // vtable 0x358 (F039190): down (+0x5b9) or dead (+0x5bc)
    let unconscious = |p: &kenshi_game::sim::Person| p.down || p.dead;
    // Character +0x2f8: 1 in a bed, 2 in a cage
    let in_cage = |p: &kenshi_game::sim::Person| p.prison.as_ref().is_some_and(|q| !q.out);
    let place = |p: &kenshi_game::sim::Person| if in_cage(p) { 2 } else if p.bed.is_some() { 1 } else { 0 };
    // F040406 with 0 and 1 over 0.01 (0x141682ad8)
    let hurt = |p: &kenshi_game::sim::Person| {
        let n = sim.arena.f[p.id].medical.aid_need(false);
        n.flesh > 0.01 || n.robotic > 0.01
    };
    // the character's inventory (vtable 0x160) and its backpack's (F039211)
    fn carried(p: &kenshi_game::sim::Person) -> Vec<&kenshi_char::inventory::Item> {
        let inv = &p.inventory;
        inv.sections.iter().chain(inv.bag().into_iter().flat_map(|b| b.sections.iter())).flat_map(|s| s.items.iter()).map(|q| &q.item).collect()
    }
    // a player's building is a machine (vtable 0x3b0: a ProductionBuilding or one made like
    // it, a crafting bench, a furnace), by its class, built or not
    let machine = |b: usize| {
        let c = sim.building_class(b);
        c.is_production() || matches!(c, kenshi_game::base::BuildingClass::Crafting | kenshi_game::base::BuildingClass::Furnace)
    };
    let function = |b: usize| sim.data.get(&sim.buildings[b].record).and_then(|r| kenshi_game::production::function_of(&sim.data, r)).map_or(0, |(_, k)| k);
    // built buildings of the player's of function `func` (the finder's mask 1 << func)
    let built_of = |func: i32| (0..sim.buildings.len()).any(|b| sim.buildings[b].confirmed && sim.buildings[b].done && function(b) == func);
    let prereq_done = |id: &str| tut.seen.contains(id);
    let selected = f.game.selected.first().copied();
    Some(match tut.list[k].id {
        // F049974 / F050001: neither the character editor nor the new game panel up
        "Tutorial_BasicControls" | "Tutorial_GUIOverview" => !f.editor && !f.new_game,
        // F050007: as above, and once none of the player's has been fighting (F033833 with 1),
        // out of it (vtable 0x30) or in a bed or cage (+0x2f8) for over 20 s of checks (+0x88
        // up 2 a check, 0 again at any such)
        "Tutorial_WhatDoIDo" => {
            if f.editor || f.new_game {
                return Some(false);
            }
            if mine.iter().any(|p| sim.arena.f[p.id].active || out_of_it(p) || place(p) != 0) {
                tut.peace = 0.0;
                return Some(false);
            }
            tut.peace += 2.0;
            tut.peace > 20.0
        }
        // F050013: Tutorial_WhatDoIDo done (its first prerequisite, F049731: +0x38 2), and one
        // of the player's in a town (vtable 0x78: (assumption) the town it is at, Character
        // +0x88) of type 1 or 2 (+0xd8: an outpost or a town)
        "Tutorial_WhatDoIDo_InTown" => {
            prereq_done("Tutorial_WhatDoIDo")
                && mine.iter().any(|p| p.town.and_then(|t| sim.towns.get(t)).is_some_and(|t| t.kind == 1 || t.kind == 2))
        }
        // F050019: one of the player's needing first aid (F040406, flesh or robotic, over 0.01)
        "Tutorial_Injured_Intro" => mine.iter().any(|p| hurt(p)),
        // F050037: Tutorial_Injured_Intro done, and the same
        "Tutorial_Injured_FirstAid" => prereq_done("Tutorial_Injured_Intro") && mine.iter().any(|p| hurt(p)),
        // F050043: one of the player's fighting (F033833 with 1)
        "Tutorial_UnderAttack" => mine.iter().any(|p| sim.arena.f[p.id].active),
        // F050058: the player's count first taken (+0x88), then more than it (an animal bought
        // counts)
        "Tutorial_HiredRecruit" => {
            let n = mine.len() as u32;
            if tut.recruits == 0 {
                tut.recruits = n;
                false
            } else if tut.recruits < n {
                // the newest (the list's last) kept as the recruit (+0x90)
                tut.recruit = mine.last().map(|p| p.id);
                true
            } else {
                false
            }
        }
        // F050061: a stolen item (F043527: F044581 with 1) on one of the player's or in their
        // backpack
        "Tutorial_StolenGoods" => mine.iter().any(|p| carried(p).into_iter().any(|i| super::item_tip::is_stolen(sim, i, Some(p.id)))),
        // F050066: one of the player's down or dead (vtable 0x358)
        "Tutorial_KOd" => mine.iter().any(|p| unconscious(p)),
        // F050072: one of the player's down or dead and another not
        "Tutorial_KOdWithNonUnconsciousPC" => mine.iter().any(|p| unconscious(p)) && mine.iter().any(|p| !unconscious(p)),
        // F050079 / F050083: one of the player's in a cage (+0x2f8 2) whose owners (+0x300,
        // vtable 0x58 +0x240: (assumption) the faction holding them, `Prison::faction`) are
        // not / are the Cannibals
        "Tutorial_EscapePrision" => mine.iter().any(|p| in_cage(p) && p.prison.as_ref().is_some_and(|q| q.faction != CANNIBALS)),
        "Tutorial_EscapeCannibalCage" => mine.iter().any(|p| in_cage(p) && p.prison.as_ref().is_some_and(|q| q.faction == CANNIBALS)),
        // F050087: one of the player's sneaking (F039177: not while fighting)
        "Tutorial_Sneaking" => mine.iter().any(|p| p.sneaking && !sim.arena.f[p.id].active),
        // F050090: the interface's pointer the steal one (21)
        "Tutorial_HowToSteal" => f.pointer == super::cursor::STEAL,
        // F050096: the selected object a character (0x1421345d8 1) not the player's (F049919:
        // F044443, its platoon's +0x250) with a bounty (F046513 with no faction: its town's,
        // F046482) over 0 (0x141681b38)
        "Tutorial_HowToBounties" => f.game.selected_building.is_none()
            && selected.and_then(|s| sim.folk.get(s)).is_some_and(|p| {
                !p.player && p.town.and_then(|t| sim.towns.get(t)).and_then(|t| t.faction.as_deref()).is_some_and(|fac| sim.bounty_with(p.id, fac) > 0)
            }),
        // F050099: one of the player's hunger (+0x4b8) under 2 (0x141682ad0)
        "Tutorial_YouAreHungry" => mine.iter().any(|p| sim.arena.f[p.id].medical.hunger.level < 2.0),
        // F050120: one of the player's of a slave state (F039148) but NOT_SLAVE
        "Tutorial_BeignSlave" => mine.iter().any(|p| sim.slave_state(p.id) != 0),
        // F050126: an item with a uniform's faction (Item vtable 0x2f8: Armour's +0x1e8) on
        // one of the player's or in their backpack
        "Tutorial_Disguises" => mine.iter().any(|p| carried(p).into_iter().any(|i| i.uniform.is_some())),
        // F050105: one of the player's lying (F044938: carried or a ragdoll) and able to get up
        // (AI::canGetUp, F038571: not out cold, not held): playing dead
        "Tutorial_PlayingDead" => mine.iter().any(|p| p.playing_dead),
        // F050115: a machine (vtable 0x3b0) among the player's buildings
        "Tutorial_PermaJobs" => (0..sim.buildings.len()).any(|b| sim.buildings[b].confirmed && machine(b)),
        // F050133: a machine of the player's whose output is full (vtable 0x578, F029267:
        // `PlayerBuilding::full`)
        "Tutorial_MachineFull" => (0..sim.buildings.len()).any(|b| sim.buildings[b].confirmed && machine(b) && sim.buildings[b].full),
        // F050187: the selected object (F044483 of 0x1421345d0) a building, or a part of one
        // (+0x1a0: its building, vtable 0x3d0), for sale (vtable 0x2c0, F029379)
        "Tutorial_BuildingForSale" => {
            use super::building_ui::Place;
            let placement = f.game.selected_building.as_ref().and_then(|s| match s.place {
                Place::Town(p) => Some(p),
                Place::Furniture(k) => sim.furn.get(k).map(|q| q.placement),
                Place::Door(d) => sim.door_states.get(d).map(|q| q.door.placement),
                Place::Player(_) | Place::Container(_) => None,
            });
            placement.is_some_and(|p| sim.building_for_sale(p))
        }
        // F050176: a built machine of the player's of no function (the finder's mask 1, BF_ANY:
        // a farm, a well)
        "Tutorial_ProductionBuilding" => {
            (0..sim.buildings.len()).any(|b| sim.buildings[b].confirmed && sim.buildings[b].done && function(b) == 0 && machine(b))
        }
        // F050135 / F050202: the build mode placing a building (0x14212de48 +0x28)
        "Tutorial_BuildingGateWalls" | "Tutorial_BuildMode" => f.placing,
        // F050150: a crafting bench of the player's built (mask 0x400)
        "Tutorial_HowToCraft" => built_of(10),
        // F050156 / F050182: a crafting (0x400) / research (8) bench built takes it off the
        // waiting list (F049768); else the overview window (0x14212f4f8, F035045) showing its
        // crafting (tab 3, ours 1) / research (tab 2, ours 0) tab (F035046)
        "Tutorial_HowToCraft_NoCraftingBench" => {
            if built_of(10) {
                return None;
            }
            f.overview_tab == Some(1)
        }
        "Tutorial_Research_Benches" => {
            if built_of(3) {
                return None;
            }
            f.overview_tab == Some(0)
        }
        // F050194: a research bench of the player's built (mask 8)
        "Tutorial_Research_Built" => built_of(3),
        // F050197: a blueprint (F043542 with ITEM_BLUEPRINT, 11) on one of the player's or in
        // their backpack
        "Tutorial_Research_Blueprint" => mine.iter().any(|p| sim.has_item_function(p.id, 11)),
        // F050212: a building of the player's no work done on (+0x164 0)
        "Tutorial_BuildMode_Construction" => sim.buildings.iter().any(|b| b.confirmed && !b.done && b.progress == 0.0),
        // F050214: the prospecting window up
        "Tutorial_Prospecting" => f.prospecting,
        // F050217: the selected character (0x142133a70) lacking a limb (F040403 with slots 0,
        // 2, 1, 3: the slot's state 1)
        "Tutorial_MissingLimb" => selected.is_some_and(|s| [0, 2, 1, 3].iter().any(|&slot| sim.limb_lost(s, slot))),
        _ => false,
    })
}

/// The tutorials window's list: every tutorial's title, the chosen one marked; its page beside
/// the list with "n / m".
fn redraw_list(commands: &mut Commands, tut: &mut Tutorials, gui: &GuiRes, assets: &AssetServer) {
    let scroll = tut.scroll;
    let Some((ui, chosen, rows, page)) = tut.window.as_mut() else { return };
    if let Some(t) = chosen.and_then(|k| tut.list.get(k)) {
        if let Some(e) = ui.get("TutorialDescription") {
            commands.queue(SetCaption(e, format!("{}\n\n{}", t.title, t.pages.get(*page).cloned().unwrap_or_default())));
        }
        if let Some(e) = ui.get("PagingText") {
            commands.queue(SetCaption(e, format!("{} / {}", *page + 1, t.pages.len())));
        }
    }
    for (w, c) in [("NextTutorialButton", ">>"), ("PrevTutorialButton", "<<")] {
        if let Some(e) = ui.get(w) {
            commands.queue(SetCaption(e, c.to_string()));
        }
    }
    if let Some(r) = rows.take() {
        commands.entity(r).try_despawn();
    }
    let Some(list) = ui.get("TutorialList") else { return };
    let font = gui.0.fonts.get("Kenshi_StandardFont_Medium").map_or((Handle::default(), 14.0), |f| (assets.load(f.file.clone()), f.screen_px()));
    let names: Vec<(String, bool)> = tut.list.iter().skip(scroll).map(|t| (t.title.clone(), true)).collect();
    // (Kenshi_ListBox's client area; the rows from the scroll on)
    *rows = Some(list_rows(commands, list, LIST, &names, chosen.and_then(|c| c.checked_sub(scroll)), &font, (4.0, 2.0, 92.0, 96.0)));
}
