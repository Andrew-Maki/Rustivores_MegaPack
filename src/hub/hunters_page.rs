//! The hub's hunters page: several named hunters, chosen in the hub.
//!
//! Andrew, 2026-12-14: "Each hunter has their own trophies, unlocks and
//! remembered hub choices, and is chosen in the hub." The storage is
//! [`crate::hunters`]; this is the page over it, kept apart from the rest of
//! the hub so the hub's other pages can change without touching it.
//!
//! * The list: every hunter with their trophy count, the active one marked
//!   ("hunting now"). Enter or a click on a name **switches** to them: the
//!   one hunting is saved, the other read, the [`Profile`] resource replaced,
//!   the trophy room rebuilt, and their remembered choices put back on the
//!   hunt page ([`Remembered::restore`]). The choices on screen go with the
//!   hunter leaving, so each keeps their own.
//! * **New hunter** (N): type a name, Enter. The new hunter is made active.
//! * **Rename** (E): the same field, over the name. The file keeps its name.
//! * **Delete** (Del): asks first. Deleting the one hunting switches to
//!   another; deleting the last leaves a fresh "Hunter".
//!
//! While this page is up it has the keyboard — read before the hub's own
//! keys, then cleared — so a name can have a W or a T in it.

use bevy::ecs::hierarchy::ChildSpawnerCommands;
use bevy::ecs::system::SystemParam;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::window::PrimaryWindow;

use super::{
    AMBER, Chip, Choices, DIM, Hub, HubAction, HubScene, HuntChoice, LIGHT, Page, Remembered,
    RoomView, chip, text,
};
use crate::hud::glyph_safe;
use crate::hunters::{self, HunterParams, Hunters, Index, Store};
use crate::profile::{Profile, ProfilePath};
use crate::world::heightfield::Biome;

/// Everything the hunters page can be asked to do, by a key or a click.
#[derive(Clone, Debug, PartialEq)]
pub enum HunterAction {
    /// Move the keyboard's place in the list.
    Step(i64),
    /// Enter on the line the keyboard is on: switch to that hunter, or start
    /// naming a new one.
    Use,
    Switch(usize),
    StartNew,
    StartRename(usize),
    AskDelete(usize),
    /// A character typed into the name.
    Type(char),
    Erase,
    /// Keep the name typed, or confirm the delete.
    Commit,
    Cancel,
}

/// What the page is doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Mode {
    #[default]
    Browse,
    /// Typing a name: for a new hunter (`None`) or over one in the list.
    Naming { target: Option<usize>, text: String },
    /// Asking before a hunter is deleted.
    Confirm(usize),
}

/// The page's own state, apart from [`Hub`].
#[derive(Resource, Debug, Default)]
pub struct HuntersPage {
    /// The line the keyboard is on: a hunter, or one past the last for
    /// "new hunter".
    pub row: usize,
    pub mode: Mode,
    /// What the last thing done came to, shown on the card.
    pub status: String,
}

pub(super) fn build(app: &mut App) {
    app.init_resource::<HuntersPage>();
    if crate::devtools::has_flag("--profiles-shot") {
        app.insert_resource(ProfilesShot::script())
            .add_systems(Update, run_the_shot.before(super::read_the_clicks));
    }
}

/// The keyboard, while this page is up: before the hub's own reading, which
/// then finds nothing, because this clears it.
pub(super) fn read_the_keys(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut typed: MessageReader<KeyboardInput>,
    hub: Res<Hub>,
    page: Res<HuntersPage>,
    mut actions: MessageWriter<HubAction>,
) {
    if !hub.open || hub.page != Page::Hunters {
        typed.clear();
        return;
    }
    let hunter = HubAction::Hunter;
    let mut out = Vec::new();
    match &page.mode {
        Mode::Naming { .. } => {
            // Text, not keys: what the layout makes of them, with repeats.
            for event in typed.read() {
                if event.state != ButtonState::Pressed {
                    continue;
                }
                match event.key_code {
                    KeyCode::Enter | KeyCode::NumpadEnter => out.push(hunter(HunterAction::Commit)),
                    KeyCode::Escape => out.push(hunter(HunterAction::Cancel)),
                    KeyCode::Backspace => out.push(hunter(HunterAction::Erase)),
                    _ => {
                        if let Some(text) = &event.text {
                            out.extend(
                                text.chars()
                                    .filter(|it| hunters::name_char_ok(*it))
                                    .map(|it| hunter(HunterAction::Type(it))),
                            );
                        }
                    }
                }
            }
        }
        Mode::Confirm(_) => {
            typed.clear();
            for key in keys.get_just_pressed() {
                out.push(match key {
                    KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::KeyY => {
                        hunter(HunterAction::Commit)
                    }
                    KeyCode::Escape | KeyCode::KeyN | KeyCode::Backspace => {
                        hunter(HunterAction::Cancel)
                    }
                    _ => continue,
                });
            }
        }
        Mode::Browse => {
            typed.clear();
            for key in keys.get_just_pressed() {
                out.push(match key {
                    KeyCode::ArrowUp | KeyCode::KeyW => hunter(HunterAction::Step(-1)),
                    KeyCode::ArrowDown | KeyCode::KeyS => hunter(HunterAction::Step(1)),
                    KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space => {
                        hunter(HunterAction::Use)
                    }
                    KeyCode::KeyN | KeyCode::Insert => hunter(HunterAction::StartNew),
                    KeyCode::KeyE | KeyCode::F2 => hunter(HunterAction::StartRename(page.row)),
                    KeyCode::Delete | KeyCode::KeyX => hunter(HunterAction::AskDelete(page.row)),
                    KeyCode::Tab => HubAction::NextPage,
                    KeyCode::Escape => HubAction::Back,
                    KeyCode::KeyT => HubAction::Page(Page::Trophies),
                    _ => continue,
                });
            }
        }
    }
    for action in out {
        actions.write(action);
    }
    // As the hub does: nothing behind sees a key, bar F12.
    let screenshot = keys.just_pressed(KeyCode::F12);
    keys.reset_all();
    if screenshot {
        keys.press(KeyCode::F12);
    }
}

/// The hunters and the active one's profile, as switching needs them.
#[derive(SystemParam)]
pub(super) struct Roster<'w> {
    hunters: ResMut<'w, Hunters>,
    profile: ResMut<'w, Profile>,
    /// Kept naming the active hunter's file, so a trophy or the hub's
    /// choices are saved to whoever is hunting.
    path: ResMut<'w, ProfilePath>,
    params: Res<'w, HunterParams>,
}

/// Do what was asked. After the hub's `act`, which has already changed page
/// for any page action.
pub(super) fn act(
    mut actions: MessageReader<HubAction>,
    mut hub: ResMut<Hub>,
    mut page: ResMut<HuntersPage>,
    mut view: ResMut<RoomView>,
    mut roster: Roster,
) {
    if roster.params.is_changed() {
        roster.hunters.params = roster.params.clone();
    }
    for action in actions.read() {
        let action = match action {
            HubAction::Hunter(it) => it.clone(),
            HubAction::Page(_) | HubAction::NextPage | HubAction::Back | HubAction::Open => {
                // Leaving, or arriving: nothing half-typed survives, and the
                // keyboard starts on whoever is hunting.
                if page.mode != Mode::Browse {
                    page.mode = Mode::Browse;
                }
                if hub.page == Page::Hunters {
                    page.row = roster.hunters.active;
                }
                continue;
            }
            _ => continue,
        };
        perform(action, &mut hub, &mut page, &mut view, &mut roster);
    }
}

fn perform(
    action: HunterAction,
    hub: &mut Hub,
    page: &mut HuntersPage,
    view: &mut RoomView,
    roster: &mut Roster,
) {
    let count = roster.hunters.list.len();
    let max = roster.hunters.params.max_name_chars;
    match action {
        HunterAction::Step(step) => {
            page.row = (page.row as i64 + step).clamp(0, count as i64) as usize;
        }
        HunterAction::Use if page.row < count => {
            let at = page.row;
            switch_to(at, hub, page, view, roster);
        }
        HunterAction::Use | HunterAction::StartNew => {
            if roster.hunters.can_add() {
                page.row = count;
                page.mode = Mode::Naming {
                    target: None,
                    text: String::new(),
                };
            } else {
                page.status = "A --profile run keeps a single hunter.".into();
            }
        }
        HunterAction::Switch(at) => {
            page.row = at.min(count);
            page.mode = Mode::Browse;
            switch_to(at, hub, page, view, roster);
        }
        HunterAction::StartRename(at) => {
            if let Some(hunter) = roster.hunters.list.get(at) {
                let name = if at == roster.hunters.active {
                    roster.profile.name.clone()
                } else {
                    hunter.name.clone()
                };
                page.row = at;
                page.mode = Mode::Naming {
                    target: Some(at),
                    text: name.chars().take(max).collect(),
                };
            }
        }
        HunterAction::AskDelete(at) => {
            if !roster.hunters.can_add() {
                page.status = "A --profile run keeps a single hunter.".into();
            } else if at < count {
                page.row = at;
                page.mode = Mode::Confirm(at);
            }
        }
        HunterAction::Type(c) => {
            if let Mode::Naming { text, .. } = &mut page.mode
                && text.chars().count() < max
                && hunters::name_char_ok(c)
            {
                text.push(c);
            }
        }
        HunterAction::Erase => {
            if let Mode::Naming { text, .. } = &mut page.mode {
                text.pop();
            }
        }
        HunterAction::Cancel => page.mode = Mode::Browse,
        HunterAction::Commit => match std::mem::take(&mut page.mode) {
            Mode::Browse => {}
            Mode::Naming { target: None, text } => {
                // The choices on screen go with the hunter leaving.
                roster.profile.last_hunt = Some(Remembered::of(&hub.choices));
                let profile = &mut *roster.profile;
                match roster.hunters.create(&text, profile) {
                    Ok(at) => {
                        page.row = at;
                        follow_the_switch(hub, view, roster);
                        page.status = format!("{} is a new hunter, and hunting now.", text.trim());
                    }
                    Err(err) => {
                        page.status = capitalise(&err);
                        // Let them try again.
                        if roster.hunters.can_add() {
                            page.mode = Mode::Naming { target: None, text };
                        }
                    }
                }
            }
            Mode::Naming {
                target: Some(at),
                text,
            } => {
                let profile = &mut *roster.profile;
                match roster.hunters.rename(at, &text, profile) {
                    Ok(()) => {
                        page.status = format!(
                            "Renamed {}.",
                            roster
                                .hunters
                                .list
                                .get(at)
                                .map(|it| it.name.as_str())
                                .unwrap_or("")
                        );
                    }
                    Err(err) => page.status = capitalise(&err),
                }
            }
            Mode::Confirm(at) => {
                let name = roster
                    .hunters
                    .list
                    .get(at)
                    .map(|it| it.name.clone())
                    .unwrap_or_default();
                let generation = roster.hunters.generation;
                let profile = &mut *roster.profile;
                match roster.hunters.delete(at, profile) {
                    Ok(()) => {
                        page.status = format!("{name} is deleted.");
                        if roster.hunters.generation != generation {
                            follow_the_switch(hub, view, roster);
                            page.status = format!(
                                "{name} is deleted; {} is hunting now.",
                                roster.profile.name
                            );
                        }
                        page.row = roster.hunters.active;
                    }
                    Err(err) => page.status = capitalise(&err),
                }
            }
        },
    }
}

/// Make another hunter the one hunting.
fn switch_to(
    at: usize,
    hub: &mut Hub,
    page: &mut HuntersPage,
    view: &mut RoomView,
    roster: &mut Roster,
) {
    if at == roster.hunters.active {
        page.status = format!("{} is hunting already.", roster.profile.name);
        return;
    }
    // The choices on screen go with the hunter leaving.
    roster.profile.last_hunt = Some(Remembered::of(&hub.choices));
    let profile = &mut *roster.profile;
    match roster.hunters.switch(at, profile) {
        Ok(()) => {
            follow_the_switch(hub, view, roster);
            page.status = format!("{} is hunting now.", roster.profile.name);
        }
        Err(err) => page.status = capitalise(&err),
    }
}

/// Everything that follows the profile when it changes hands: where it is
/// saved, the hub's choices (the new hunter's own, or the defaults for one
/// with none), and which mount the room looks at. The room itself rebuilds
/// on [`Hunters::generation`].
fn follow_the_switch(hub: &mut Hub, view: &mut RoomView, roster: &mut Roster) {
    roster.path.0 = roster.hunters.active_path();
    match roster.profile.last_hunt.clone() {
        Some(last) => last.restore(&mut hub.choices),
        None => {
            hub.choices = Choices {
                seed: hub.choices.seed,
                ..Choices::default()
            }
        }
    }
    hub.trophy = roster.profile.trophies.len().saturating_sub(1);
    view.snap = true;
}

fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => format!("{}{}.", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

/// The chip in the top bar: who is hunting. A click opens this page.
pub(super) fn top_bar_chip(bar: &mut ChildSpawnerCommands, hub: &Hub, name: &str, font: f32) {
    chip(
        bar,
        &format!("HUNTER: {}", name.to_uppercase()),
        HubAction::Page(Page::Hunters),
        hub.page == Page::Hunters,
        font * 0.9,
    );
}

/// What the keys do, for the footer.
pub(super) fn footer(page: &HuntersPage) -> &'static str {
    match page.mode {
        Mode::Browse => {
            "Up/Down choose   Enter hunt as them   N new hunter   E rename   Del delete   \
             Tab next page   Esc back   or click"
        }
        Mode::Naming { .. } => "Type a name   Backspace erase   Enter keep it   Esc cancel",
        Mode::Confirm(_) => "Enter or Y delete   Esc or N keep",
    }
}

const DANGER: Color = Color::srgb(0.72, 0.20, 0.16);

/// A chip for something that cannot be taken back.
fn danger_chip(parent: &mut ChildSpawnerCommands, label: &str, action: HubAction, size: f32) {
    parent
        .spawn((
            Node {
                padding: UiRect::axes(Val::Px(size * 0.7), Val::Px(size * 0.35)),
                border_radius: BorderRadius::all(Val::Px(5.0)),
                ..default()
            },
            BackgroundColor(DANGER),
            Chip { base: DANGER },
            action,
        ))
        .with_children(|chip| text(chip, label, size, LIGHT));
}

/// The name being typed, with its cursor.
fn name_field(parent: &mut ChildSpawnerCommands, typed: &str, font: f32) {
    parent
        .spawn((
            Node {
                min_width: Val::Px(font * 12.0),
                padding: UiRect::axes(Val::Px(font * 0.5), Val::Px(font * 0.3)),
                border: UiRect::all(Val::Px(2.0)),
                border_radius: BorderRadius::all(Val::Px(5.0)),
                ..default()
            },
            BorderColor::all(AMBER),
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.45)),
        ))
        .with_children(|it| text(it, &format!("{typed}_"), font, LIGHT));
}

/// One line of the list, with the hub's focus mark down its left edge.
fn line(
    parent: &mut ChildSpawnerCommands,
    focused: bool,
    font: f32,
    body: impl FnOnce(&mut ChildSpawnerCommands),
) {
    parent
        .spawn((
            Node {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                padding: UiRect::axes(Val::Px(12.0), Val::Px(6.0)),
                border: UiRect::left(Val::Px(4.0)),
                column_gap: Val::Px(font * 0.6),
                min_height: Val::Px(font * 2.4),
                ..default()
            },
            BorderColor::all(if focused { AMBER } else { Color::NONE }),
            BackgroundColor(if focused {
                Color::srgba(1.0, 1.0, 1.0, 0.05)
            } else {
                Color::NONE
            }),
        ))
        .with_children(body);
}

fn trophies_label(count: usize) -> String {
    match count {
        1 => "1 trophy".to_string(),
        n => format!("{n} trophies"),
    }
}

/// The page.
pub(super) fn page(
    root: &mut ChildSpawnerCommands,
    page: &HuntersPage,
    hunters: &Hunters,
    profile: &Profile,
    font: f32,
) {
    let count = hunters.list.len();
    root.spawn(Node {
        flex_direction: FlexDirection::Row,
        column_gap: Val::Px(36.0),
        ..default()
    })
    .with_children(|columns| {
        columns
            .spawn(Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                min_width: Val::Px(font * 34.0),
                ..default()
            })
            .with_children(|list| {
                text(
                    list,
                    "Each hunter keeps their own trophies, the unlocks they open, and their \
                     choices.",
                    font * 0.85,
                    DIM,
                );
                list.spawn(Node {
                    height: Val::Px(6.0),
                    ..default()
                });
                for (i, hunter) in hunters.list.iter().enumerate() {
                    let active = i == hunters.active;
                    // The active hunter's own record is the profile itself.
                    let (name, trophies) = if active {
                        (profile.name.as_str(), profile.trophies.len())
                    } else {
                        (hunter.name.as_str(), hunter.trophies)
                    };
                    line(list, page.row == i, font, |it| {
                        let renaming = matches!(
                            &page.mode,
                            Mode::Naming { target: Some(t), .. } if *t == i
                        );
                        it.spawn(Node {
                            width: Val::Px(font * 13.0),
                            flex_shrink: 0.0,
                            ..default()
                        })
                        .with_children(|cell| match &page.mode {
                            Mode::Naming { text, .. } if renaming => name_field(cell, text, font),
                            _ => chip(
                                cell,
                                name,
                                HubAction::Hunter(HunterAction::Switch(i)),
                                active,
                                font,
                            ),
                        });
                        it.spawn(Node {
                            width: Val::Px(font * 7.0),
                            flex_shrink: 0.0,
                            ..default()
                        })
                        .with_children(|cell| {
                            text(
                                cell,
                                &trophies_label(trophies),
                                font * 0.9,
                                if trophies > 0 { LIGHT } else { DIM },
                            )
                        });
                        match &page.mode {
                            // Asked on a line of its own, below.
                            Mode::Confirm(t) if *t == i => {}
                            _ if renaming => {
                                chip(
                                    it,
                                    "OK (Enter)",
                                    HubAction::Hunter(HunterAction::Commit),
                                    false,
                                    font * 0.8,
                                );
                                chip(
                                    it,
                                    "cancel (Esc)",
                                    HubAction::Hunter(HunterAction::Cancel),
                                    false,
                                    font * 0.8,
                                );
                            }
                            _ => {
                                it.spawn(Node {
                                    width: Val::Px(font * 7.0),
                                    flex_shrink: 0.0,
                                    ..default()
                                })
                                .with_children(|cell| {
                                    if active {
                                        text(cell, "hunting now", font * 0.8, AMBER);
                                    }
                                });
                                chip(
                                    it,
                                    "rename",
                                    HubAction::Hunter(HunterAction::StartRename(i)),
                                    false,
                                    font * 0.8,
                                );
                                if hunters.can_add() {
                                    chip(
                                        it,
                                        "delete",
                                        HubAction::Hunter(HunterAction::AskDelete(i)),
                                        false,
                                        font * 0.8,
                                    );
                                }
                            }
                        }
                    });
                    if page.mode == Mode::Confirm(i) {
                        line(list, true, font, |it| {
                            it.spawn(Node {
                                width: Val::Px(font * 2.0),
                                ..default()
                            });
                            text(
                                it,
                                // "For good": the file goes too, since
                                // 2026-12-17. Short enough that the
                                // buttons stay on the line.
                                &format!(
                                    "Delete {name} and their {} for good?",
                                    trophies_label(trophies)
                                ),
                                font * 0.9,
                                LIGHT,
                            );
                            danger_chip(
                                it,
                                "DELETE  (Enter)",
                                HubAction::Hunter(HunterAction::Commit),
                                font * 0.85,
                            );
                            chip(
                                it,
                                "keep  (Esc)",
                                HubAction::Hunter(HunterAction::Cancel),
                                false,
                                font * 0.85,
                            );
                        });
                    }
                }
                list.spawn(Node {
                    height: Val::Px(8.0),
                    ..default()
                });
                line(list, page.row >= count, font, |it| match &page.mode {
                    Mode::Naming { target: None, text } => {
                        text_label(it, "New hunter", font);
                        name_field(it, text, font);
                        chip(
                            it,
                            "OK (Enter)",
                            HubAction::Hunter(HunterAction::Commit),
                            false,
                            font * 0.8,
                        );
                        chip(
                            it,
                            "cancel (Esc)",
                            HubAction::Hunter(HunterAction::Cancel),
                            false,
                            font * 0.8,
                        );
                    }
                    _ if hunters.can_add() => chip(
                        it,
                        "+  NEW HUNTER  (N)",
                        HubAction::Hunter(HunterAction::StartNew),
                        false,
                        font,
                    ),
                    _ => text(it, "a --profile run keeps a single hunter", font * 0.8, DIM),
                });
            });
        columns
            .spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(14.0),
                    padding: UiRect::all(Val::Px(22.0)),
                    width: Val::Px(font * 22.0),
                    border_radius: BorderRadius::all(Val::Px(8.0)),
                    ..default()
                },
                BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.05)),
            ))
            .with_children(|card| {
                text(card, "HUNTING NOW", font * 0.75, DIM);
                text(card, &profile.name.to_uppercase(), font * 1.4, AMBER);
                text(
                    card,
                    &format!(
                        "{} taken.\nEvery capture on a trophy hunt is one, and the count opens \
                         new weapons and perks from the next hunt.",
                        capitalise_plain(&trophies_label(profile.trophies.len()))
                    ),
                    font * 0.85,
                    LIGHT,
                );
                text(card, &last_hunt(profile), font * 0.85, LIGHT);
                text(card, &where_kept(hunters), font * 0.75, DIM);
                if !page.status.is_empty() {
                    text(card, &page.status, font * 0.85, AMBER);
                }
            });
    });
}

fn text_label(parent: &mut ChildSpawnerCommands, label: &str, font: f32) {
    text(parent, label, font, LIGHT);
}

fn capitalise_plain(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

/// The hunter's remembered choices, in words.
fn last_hunt(profile: &Profile) -> String {
    let Some(last) = &profile.last_hunt else {
        return "No hunt chosen yet: the hunt page starts from the defaults.".to_string();
    };
    let detail = match last.hunt {
        HuntChoice::Survive => format!(", with the {}", last.rifle.name()),
        HuntChoice::Named => match &last.quarry {
            Some(quarry) => format!(", for the {quarry}"),
            None => ", for a species named on landing".to_string(),
        },
        HuntChoice::AnyAnimal => String::new(),
        HuntChoice::Cull => format!(
            " of the {}, with the {}",
            last.quarry.as_deref().unwrap_or("species named on landing"),
            if last.darts {
                "tranquiliser"
            } else {
                last.rifle.name()
            }
        ),
        HuntChoice::Recovery => format!(
            " of the {}",
            last.quarry.as_deref().unwrap_or("species named on landing")
        ),
    };
    format!(
        "Last chosen: {} on a {} island{detail}.",
        last.hunt.name(),
        last.biome.name().to_lowercase()
    )
}

/// Where the hunters are kept, for the card.
fn where_kept(hunters: &Hunters) -> String {
    match &hunters.store {
        Store::Nowhere => "An unattended run: nothing here is saved.".to_string(),
        Store::File(file) => format!("A --profile run: one hunter, kept in {}.", file.display()),
        Store::Directory(_) => match (hunters.active_hunter(), hunters.dir()) {
            (Some(hunter), Some(dir)) => {
                format!("Saved as {}.ron in {}.", hunter.slug, dir.display())
            }
            _ => String::new(),
        },
    }
}

/// `--profiles-shot`: three sample hunters in a store of the shot's own.
/// Photograph the page, switch to each and photograph their trophy room,
/// create a hunter by typing a name and delete it, checking at every step
/// that the right hunter, trophies, room and choices are in force — and exit
/// non-zero if any were not.
#[derive(Resource)]
struct ProfilesShot {
    steps: Vec<Step>,
    at: usize,
    next_at: f32,
    failures: Vec<String>,
}

enum Step {
    Wait(f32),
    Photograph(&'static str),
    Do(HubAction),
    /// Typed on the keyboard, as key events, so the real text path is used.
    Type(&'static str),
    Expect(Expect),
    Exit,
}

enum Expect {
    /// How many hunters there are, and who is hunting with how many.
    Active {
        hunters: usize,
        name: &'static str,
        trophies: usize,
    },
    /// The trophy room is built, for this hunter's trophies.
    Room(usize),
    /// The hunt page shows these choices.
    Choices {
        biome: Biome,
        hunt: HuntChoice,
        quarry: Option<&'static str>,
    },
    /// The hunt page shows the defaults: a hunter who has chosen nothing.
    DefaultChoices,
    /// The index on disk lists these, the last one active.
    OnDisk(&'static [&'static str], &'static str),
    /// A deleted hunter's file is gone from the disk, and nothing is set
    /// aside in its place.
    Removed(&'static str),
}

impl ProfilesShot {
    fn script() -> Self {
        use HunterAction as H;
        let to = |page| Step::Do(HubAction::Page(page));
        let hunter = |action| Step::Do(HubAction::Hunter(action));
        let active = |hunters, name, trophies| {
            Step::Expect(Expect::Active {
                hunters,
                name,
                trophies,
            })
        };
        let muldoons = || {
            Step::Expect(Expect::Choices {
                biome: Biome::Glacier,
                hunt: HuntChoice::Named,
                quarry: Some("Yeti"),
            })
        };
        Self {
            steps: vec![
                to(Page::Hunters),
                Step::Wait(4.0),
                active(3, "Muldoon", 9),
                muldoons(),
                Step::Expect(Expect::Room(9)),
                Step::Photograph("profiles"),
                // Each hunter's own room and choices.
                hunter(H::Switch(1)),
                Step::Wait(1.0),
                active(3, "Ellie", 2),
                Step::Expect(Expect::Choices {
                    biome: Biome::Tropical,
                    hunt: HuntChoice::Survive,
                    quarry: None,
                }),
                to(Page::Trophies),
                Step::Wait(3.0),
                Step::Expect(Expect::Room(2)),
                Step::Photograph("profiles-ellie-room"),
                to(Page::Hunters),
                hunter(H::Switch(2)),
                Step::Wait(1.0),
                active(3, "Newcomer", 0),
                Step::Expect(Expect::DefaultChoices),
                to(Page::Trophies),
                Step::Wait(3.0),
                Step::Expect(Expect::Room(0)),
                Step::Photograph("profiles-newcomer-room"),
                to(Page::Hunters),
                hunter(H::Switch(0)),
                Step::Wait(1.0),
                active(3, "Muldoon", 9),
                muldoons(),
                to(Page::Trophies),
                Step::Wait(4.0),
                Step::Expect(Expect::Room(9)),
                Step::Photograph("profiles-muldoon-room"),
                // A new hunter, named on the keyboard, then deleted.
                to(Page::Hunters),
                hunter(H::StartNew),
                Step::Wait(0.5),
                Step::Type("Alan Grant"),
                Step::Wait(1.0),
                Step::Photograph("profiles-naming"),
                hunter(H::Commit),
                Step::Wait(1.0),
                active(4, "Alan Grant", 0),
                Step::Expect(Expect::OnDisk(
                    &["muldoon", "ellie", "newcomer", "alan-grant"],
                    "alan-grant",
                )),
                hunter(H::AskDelete(3)),
                Step::Wait(1.0),
                Step::Photograph("profiles-confirm-delete"),
                hunter(H::Commit),
                Step::Wait(1.0),
                active(3, "Newcomer", 0),
                Step::Expect(Expect::OnDisk(
                    &["muldoon", "ellie", "newcomer"],
                    "newcomer",
                )),
                Step::Expect(Expect::Removed("alan-grant")),
                Step::Photograph("profiles-after"),
                Step::Wait(1.0),
                Step::Exit,
            ],
            at: 0,
            next_at: 0.0,
            failures: Vec::new(),
        }
    }
}

/// What the shot checks against.
#[derive(SystemParam)]
struct Seen<'w> {
    hub: Res<'w, Hub>,
    hunters: Res<'w, Hunters>,
    profile: Res<'w, Profile>,
    scene: Res<'w, HubScene>,
}

impl Seen<'_> {
    fn check(&self, expect: &Expect) -> Result<(), String> {
        let choices = &self.hub.choices;
        match expect {
            Expect::Active {
                hunters,
                name,
                trophies,
            } => {
                let got = (
                    self.hunters.list.len(),
                    self.profile.name.as_str(),
                    self.profile.trophies.len(),
                );
                if got != (*hunters, *name, *trophies) {
                    return Err(format!(
                        "expected {hunters} hunters with {name} hunting on {trophies} trophies, \
                         found {got:?}"
                    ));
                }
                if self.hunters.active_hunter().map(|it| it.name.as_str()) != Some(name) {
                    return Err(format!("the list does not mark {name} as hunting"));
                }
            }
            Expect::Room(count) => {
                if self.scene.camera.is_none()
                    || self.scene.built_for != (*count, self.hunters.generation)
                {
                    return Err(format!(
                        "expected the room built for {count} trophies of generation {}, found \
                         {:?}",
                        self.hunters.generation, self.scene.built_for
                    ));
                }
            }
            Expect::Choices {
                biome,
                hunt,
                quarry,
            } => {
                let got = (choices.biome, choices.hunt, choices.quarry.as_deref());
                if got != (*biome, *hunt, *quarry) {
                    return Err(format!(
                        "expected the choices {:?}, found {got:?}",
                        (biome, hunt, quarry)
                    ));
                }
            }
            Expect::DefaultChoices => {
                let defaults = Choices {
                    seed: choices.seed,
                    ..Choices::default()
                };
                if *choices != defaults {
                    return Err(format!("expected the default choices, found {choices:?}"));
                }
            }
            Expect::OnDisk(order, active) => {
                let Store::Directory(root) = &self.hunters.store else {
                    return Err("the shot's hunters are not in a directory".into());
                };
                let index =
                    Index::read(&root.join(hunters::INDEX_FILE))?.ok_or("no index on disk")?;
                if index.order != *order || index.active.as_deref() != Some(*active) {
                    return Err(format!(
                        "expected the index {order:?} with {active} active, found {index:?}"
                    ));
                }
                for slug in *order {
                    if self.hunters.file_of(slug).is_none_or(|it| !it.exists()) {
                        return Err(format!("no file for {slug}"));
                    }
                }
            }
            Expect::Removed(slug) => {
                let file = self.hunters.file_of(slug).ok_or("no directory")?;
                let mut aside = file.as_os_str().to_owned();
                aside.push(".deleted");
                if file.exists() || std::path::Path::new(&aside).exists() {
                    return Err(format!(
                        "expected {} removed, with nothing set aside",
                        file.display()
                    ));
                }
            }
        }
        Ok(())
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "a self-test script drives the hub, the keyboard and the exit, and checks what it sees"
)]
fn run_the_shot(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut shot: ResMut<ProfilesShot>,
    seen: Seen,
    window: Option<Single<Entity, With<PrimaryWindow>>>,
    mut actions: MessageWriter<HubAction>,
    mut keyboard: MessageWriter<KeyboardInput>,
    mut exit: MessageWriter<AppExit>,
) {
    let now = time.elapsed_secs();
    while now >= shot.next_at {
        let Some(step) = shot.steps.get(shot.at) else {
            return;
        };
        match step {
            Step::Wait(seconds) => shot.next_at = now + seconds,
            Step::Photograph(name) => {
                let path = format!("userdata/screenshots/{name}.png");
                std::fs::create_dir_all("userdata/screenshots").ok();
                info!("profiles shot: saving {path}");
                commands
                    .spawn(Screenshot::primary_window())
                    .observe(save_to_disk(
                        // An owned String: see `devtools::capture`.
                        #[allow(clippy::unnecessary_to_owned)]
                        path.to_string(),
                    ));
                // Held still until the capture is taken, a frame or two on.
                shot.next_at = now + 0.5;
            }
            Step::Do(action) => {
                info!("profiles shot: {action:?}");
                actions.write(action.clone());
            }
            Step::Type(typed) => {
                let window = window.as_deref().copied().unwrap_or(Entity::PLACEHOLDER);
                for c in typed.chars() {
                    keyboard.write(KeyboardInput {
                        key_code: if c == ' ' {
                            KeyCode::Space
                        } else {
                            KeyCode::Unidentified(
                                bevy::input::keyboard::NativeKeyCode::Unidentified,
                            )
                        },
                        logical_key: Key::Character(c.to_string().into()),
                        state: ButtonState::Pressed,
                        text: Some(c.to_string().into()),
                        repeat: false,
                        window,
                    });
                }
            }
            Step::Expect(expect) => match seen.check(expect) {
                Ok(()) => info!("profiles shot: as expected — {}", describe(expect)),
                Err(err) => {
                    error!("profiles shot: FAILED — {err}");
                    shot.failures.push(err);
                }
            },
            Step::Exit => {
                if shot.failures.is_empty() {
                    info!("profiles shot: every check passed, exiting");
                    exit.write(AppExit::Success);
                } else {
                    error!(
                        "profiles shot: {} checks failed: {:?}",
                        shot.failures.len(),
                        shot.failures
                    );
                    exit.write(AppExit::error());
                }
            }
        }
        shot.at += 1;
    }
}

fn describe(expect: &Expect) -> String {
    glyph_safe(&match expect {
        Expect::Active { name, trophies, .. } => format!("{name} hunting, {trophies} trophies"),
        Expect::Room(count) => format!("the room holds {count}"),
        Expect::Choices { hunt, biome, .. } => {
            format!("{} on {} restored", hunt.name(), biome.name())
        }
        Expect::DefaultChoices => "the default choices".into(),
        Expect::OnDisk(order, active) => format!("index {order:?}, {active} active"),
        Expect::Removed(slug) => format!("{slug}'s file removed"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The keyboard's place in the list runs from the first hunter to the
    /// "new hunter" line and no further; a name keeps only what the font
    /// draws and stops at the limit.
    #[test]
    fn the_page_walks_and_types() {
        let mut app = App::new();
        let (hunters, profile) = Hunters::load(Store::Nowhere, HunterParams::default());
        app.insert_resource(hunters)
            .insert_resource(profile)
            .insert_resource(ProfilePath(None))
            .init_resource::<HunterParams>()
            .init_resource::<HuntersPage>()
            .init_resource::<RoomView>()
            .insert_resource(Hub {
                open: true,
                page: Page::Hunters,
                row: 0,
                choices: Choices::default(),
                trophy: 0,
                typing: None,
                enabled: true,
                opened: default(),
            })
            .add_message::<HubAction>()
            .add_systems(Update, act);
        let send = |app: &mut App, actions: &[HunterAction]| {
            for action in actions {
                app.world_mut()
                    .write_message(HubAction::Hunter(action.clone()));
            }
            app.update();
        };
        use HunterAction as H;
        send(&mut app, &[H::Step(-3)]);
        assert_eq!(app.world().resource::<HuntersPage>().row, 0);
        send(&mut app, &[H::Step(5)]);
        assert_eq!(app.world().resource::<HuntersPage>().row, 1, "the new line");
        let mut typed: Vec<H> = "Rex/:\\ Ünd".chars().map(H::Type).collect();
        typed.insert(0, H::Use);
        send(&mut app, &typed);
        let Mode::Naming { text, .. } = &app.world().resource::<HuntersPage>().mode else {
            panic!("Enter on the new line names a hunter");
        };
        assert_eq!(text, "Rex nd");
        send(&mut app, &[H::Erase, H::Erase, H::Erase, H::Commit]);
        assert_eq!(app.world().resource::<Hunters>().list.len(), 2);
        assert_eq!(app.world().resource::<Profile>().name, "Rex");
        let long: Vec<H> = std::iter::once(H::StartRename(1))
            .chain("x".repeat(40).chars().map(H::Type))
            .collect();
        send(&mut app, &long);
        let Mode::Naming { text, .. } = &app.world().resource::<HuntersPage>().mode else {
            panic!("renaming");
        };
        assert_eq!(text.len(), HunterParams::default().max_name_chars);
        send(&mut app, &[H::Cancel, H::AskDelete(1), H::Commit]);
        assert_eq!(app.world().resource::<Hunters>().list.len(), 1);
        assert_eq!(
            app.world().resource::<Profile>().name,
            hunters::DEFAULT_NAME
        );
    }
}
