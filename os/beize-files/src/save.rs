//! The small dialog: under which name, and where, a file is saved. All folders
//! come with its button "…", the large dialog (`chooser`).

use std::path::{Path, PathBuf};
use std::time::Instant;

use beize_ui::browse::folder as folder_picture;
use beize_ui::button::{self, Kind, Look};
use beize_ui::dialog::Dialog;
use beize_ui::field::{Edit, Field};
use beize_ui::input::{Button, Pointer};
use beize_ui::menu::{Entry as MenuEntry, Mark, fitted};
use beize_ui::{
    App, Appearance, CursorShape, Events, Input, Key, KeyState, Keysym, Rect, Scene, Text,
    WindowId, tokens,
};
use tracing::info;

use crate::app::Asker;
use crate::chooser::{line, named, style};
use crate::folder::{Home, PLACES};
use crate::popup::{Open as Popup, Said};
use crate::request;
use beize_ui::ahead::Ahead;

/// From the picture the owner approved (28.12.2026).
const SIZE: (u32, u32) = (420, 235);
const LABEL_X: f32 = 28.0;
const ICON: u32 = 32;
const ICON_Y: f32 = 24.0;
const TITLE_X: f32 = 72.0;
const NAME: Rect = Rect {
    x: 96.0,
    y: 76.0,
    w: 304.0,
    h: button::HEIGHT,
};
const FOLDER: Rect = Rect {
    x: 96.0,
    y: 123.0,
    w: 261.0,
    h: button::HEIGHT,
};
const MORE: Rect = Rect {
    x: 365.0,
    y: 123.0,
    w: button::HEIGHT,
    h: button::HEIGHT,
};
const CANCEL: Rect = Rect {
    x: 20.0,
    y: 180.0,
    w: 186.0,
    h: button::HEIGHT,
};
const SAVE: Rect = Rect { x: 214.0, ..CANCEL };
/// The field's text's inset, for a press in it (`Field`'s own).
const TEXT_INSET: f32 = 12.0;
/// What is wrong with the name, between the rows and the buttons.
const NOTE_MIDDLE: f32 = 169.0;

pub enum Verdict {
    Cancelled,
    /// All folders are asked for.
    More,
    Save(PathBuf),
    /// There is a file of that name.
    Replace(PathBuf),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Name,
    Folder,
    More,
    Cancel,
    Save,
}

const ORDER: [(Target, Rect); 5] = [
    (Target::Name, NAME),
    (Target::Folder, FOLDER),
    (Target::More, MORE),
    (Target::Cancel, CANCEL),
    (Target::Save, SAVE),
];

pub struct Save {
    pub window: WindowId,
    asker: Asker,
    home: Home,
    name: Field,
    pub folder: PathBuf,
    /// Why it cannot be saved so, found when it was tried.
    note: Option<&'static str>,
    menu: Option<(Popup, Vec<PathBuf>)>,
    pointer: Option<(f64, f64)>,
    held: Option<Target>,
    focus: Target,
    ahead: Ahead,
    redraw: bool,
}

impl Save {
    pub fn open(
        app: &mut App,
        home: &Home,
        asker: &Asker,
        name: &str,
        folder: Option<&Path>,
    ) -> Result<Save, String> {
        let title = title(asker);
        let window = app
            .dialog(&title, "beize-files", SIZE, asker.over())
            .map_err(|e| e.to_string())?;
        info!("the dialog: {title}");
        let mut field = Field::plain("Name");
        field.set_text(name, request::ending(name));
        let folder = folder
            .and_then(|f| home.begins(f))
            .or_else(|| home.place("Downloads"))
            .unwrap_or_else(|| home.path().to_owned());
        Ok(Save {
            window,
            asker: asker.clone(),
            home: home.clone(),
            name: field,
            folder,
            note: None,
            menu: None,
            pointer: None,
            held: None,
            focus: Target::Name,
            ahead: Ahead::default(),
            redraw: false,
        })
    }

    pub fn close(&mut self, app: &mut App) {
        if let Some((menu, _)) = self.menu.take() {
            app.close(menu.id);
        }
        app.close(self.window);
    }

    pub fn owns(&self, id: WindowId) -> bool {
        self.window == id || self.menu.as_ref().is_some_and(|(m, _)| m.id == id)
    }

    pub fn set_folder(&mut self, folder: PathBuf) {
        self.folder = folder;
        self.note = None;
        self.redraw = true;
    }

    fn name_of(&self, folder: &Path) -> String {
        if folder == self.home.path() {
            "Home".to_owned()
        } else {
            named(folder)
        }
    }

    /// The places, and the folder chosen if it is none of them.
    fn open_menu(&mut self, app: &mut App) {
        let mut folders: Vec<(PathBuf, &str)> = PLACES
            .iter()
            .filter_map(|(name, symbol)| Some((self.home.place(name)?, *symbol)))
            .collect();
        if !folders.iter().any(|(path, _)| *path == self.folder) {
            folders.insert(0, (self.folder.clone(), "folder"));
        }
        let entries = folders.iter().map(|(path, symbol)| {
            let entry = MenuEntry::item(self.name_of(path)).symbol(symbol);
            if *path == self.folder {
                entry.mark(Mark::Check)
            } else {
                entry
            }
        });
        let entries = entries.collect();
        self.menu = Popup::new(app, self.window, FOLDER, false, entries)
            .map(|menu| (menu, folders.into_iter().map(|(path, _)| path).collect()));
    }

    fn save(&mut self) -> Option<Verdict> {
        let name = self.name.text().to_owned();
        self.redraw = true;
        self.note = request::wrong(&name);
        if self.note.is_some() {
            self.focus = Target::Name;
            return None;
        }
        let path = self.folder.join(&name);
        let Ok(there) = path.symlink_metadata() else {
            return Some(Verdict::Save(path));
        };
        if path.is_dir() {
            self.note = Some("There is a folder with this name.");
        } else if there.is_symlink() {
            // It would be replaced elsewhere (`Home::is_itself`).
            self.note = Some("This name can't be used here.");
        } else {
            return Some(Verdict::Replace(path));
        }
        self.focus = Target::Name;
        None
    }

    fn press(&mut self, app: &mut App, target: Target) -> Option<Verdict> {
        match target {
            Target::Name => None,
            Target::Folder => {
                self.open_menu(app);
                None
            }
            Target::More => Some(Verdict::More),
            Target::Cancel => Some(Verdict::Cancelled),
            Target::Save => self.save(),
        }
    }

    fn target(&self) -> Option<Target> {
        let at = self.pointer?;
        ORDER
            .iter()
            .find(|(_, rect)| button::holds(*rect, at))
            .map(|(target, _)| *target)
    }

    pub fn handle(
        &mut self,
        app: &mut App,
        id: WindowId,
        events: Events,
        paste: &mut bool,
    ) -> Option<Verdict> {
        if id != self.window {
            let (menu, folders) = self.menu.as_mut()?;
            let said = menu.input(app, &events);
            if events.configured {
                info!("the dialog's menu: {}", menu.places(app));
            }
            let folder = match said {
                Said::Nothing => return None,
                Said::Closed => None,
                Said::Chosen(i) => folders.get(i).cloned(),
            };
            app.close(menu.id);
            self.menu = None;
            if let Some(folder) = folder {
                self.set_folder(folder);
            }
            return None;
        }
        self.redraw |= events.configured;
        if events.closed {
            return Some(Verdict::Cancelled);
        }
        let now = Instant::now();
        for input in &events.input {
            let ahead = match input {
                Input::Key(key) if key.sym != Keysym::Escape => {
                    key.state != KeyState::Released && self.ahead.key(now)
                }
                Input::Pointer(Pointer::Button { pressed: true, .. }) => self.ahead.click(now),
                _ => false,
            };
            if ahead {
                continue;
            }
            let verdict = match input {
                Input::Pointer(pointer) => self.pointer(app, pointer),
                Input::Key(key) => self.key(app, key, paste),
                _ => None,
            };
            if verdict.is_some() {
                return verdict;
            }
        }
        None
    }

    fn pointer(&mut self, app: &mut App, pointer: &Pointer) -> Option<Verdict> {
        match pointer {
            &Pointer::Enter(x, y) | &Pointer::Motion(x, y) => {
                self.pointer = Some((x, y));
                if self.held == Some(Target::Name) {
                    let edit = self
                        .name
                        .point(app.text(), NAME, TEXT_INSET, x as f32, true);
                    self.redraw |= edit == Edit::Changed;
                }
                let over = self.target() == Some(Target::Name);
                let shape = if over {
                    CursorShape::Text
                } else {
                    CursorShape::Default
                };
                app.set_cursor(self.window, shape);
            }
            Pointer::Leave => self.pointer = None,
            Pointer::Button {
                button: Button::Left,
                pressed: true,
            } => {
                if let Some((menu, _)) = self.menu.take() {
                    app.close(menu.id);
                    return None;
                }
                let target = self.target();
                match target {
                    Some(Target::Name) => {
                        self.focus = Target::Name;
                        if let Some((x, _)) = self.pointer {
                            self.name
                                .point(app.text(), NAME, TEXT_INSET, x as f32, false);
                        }
                    }
                    Some(Target::Folder) => self.open_menu(app),
                    None if self.pointer.is_some_and(|(_, y)| y < f64::from(NAME.y)) => {
                        app.start_move(self.window);
                    }
                    _ => {}
                }
                self.held = target;
                self.redraw = true;
            }
            Pointer::Button {
                button: Button::Left,
                pressed: false,
            } => {
                let held = self.held.take()?;
                self.redraw = true;
                if self.target() == Some(held) && held != Target::Folder {
                    return self.press(app, held);
                }
            }
            _ => {}
        }
        None
    }

    fn key(&mut self, app: &mut App, key: &Key, paste: &mut bool) -> Option<Verdict> {
        if key.state == KeyState::Released {
            return None;
        }
        let once = key.state == KeyState::Pressed;
        self.redraw = true;
        match key.sym {
            Keysym::Escape if once => return Some(Verdict::Cancelled),
            Keysym::Tab | Keysym::ISO_Left_Tab => {
                let back = key.mods.shift || key.sym == Keysym::ISO_Left_Tab;
                let at = ORDER.iter().position(|(t, _)| *t == self.focus);
                let by = if back { ORDER.len() - 1 } else { 1 };
                self.focus = ORDER[(at.unwrap_or(0) + by) % ORDER.len()].0;
            }
            Keysym::Return | Keysym::KP_Enter if once => {
                let target = match self.focus {
                    Target::Name => Target::Save,
                    other => other,
                };
                return self.press(app, target);
            }
            Keysym::space if once && self.focus != Target::Name => {
                return self.press(app, self.focus);
            }
            _ if self.focus == Target::Name => match self.name.key(key) {
                Edit::Changed => self.note = None,
                Edit::Paste => *paste = true,
                Edit::None => {}
            },
            _ => {}
        }
        None
    }

    pub fn paste(&mut self, text: &str) {
        if self.focus == Target::Name && self.name.paste(text) == Edit::Changed {
            self.note = None;
            self.redraw = true;
        }
    }

    pub fn draw(
        &mut self,
        app: &mut App,
        appearance: Appearance,
        again: bool,
    ) -> Result<(), String> {
        if let Some((menu, _)) = &mut self.menu {
            menu.draw(app, appearance, again)?;
        }
        self.redraw |= again;
        if !self.redraw || !app.ready(self.window) {
            return Ok(());
        }
        self.redraw = false;
        self.ahead.shows(Instant::now());
        app.set_glass(self.window, Some(Dialog::glass(SIZE)));
        let scene = self.scene(app.text(), appearance);
        app.draw(self.window, &scene).map_err(|e| e.to_string())
    }

    fn scene(&self, text: &mut Text, appearance: Appearance) -> Scene {
        let palette = tokens::palette(appearance);
        let mut scene = Scene::new();
        scene.clear(Rect {
            x: 0.0,
            y: 0.0,
            w: SIZE.0 as f32,
            h: SIZE.1 as f32,
        });
        let bold = style(tokens::TEXT, tokens::SEMIBOLD, palette.ink);
        let plain = style(tokens::TEXT, tokens::REGULAR, palette.ink);
        self.asker.draw(&mut scene, LABEL_X, ICON_Y, ICON);
        let x = if self.asker.icon.is_some() {
            TITLE_X
        } else {
            LABEL_X
        };
        let title = fitted(
            text,
            &title(&self.asker),
            &bold,
            SIZE.0 as f32 - LABEL_X - x,
        );
        let middle = ICON_Y + ICON as f32 / 2.0;
        line(&mut scene, text, &title, &bold, x, middle);
        for (label, row) in [("Name", NAME), ("Folder", FOLDER)] {
            let middle = row.y + row.h / 2.0;
            line(&mut scene, text, label, &plain, LABEL_X, middle);
        }
        let typing = self.focus == Target::Name;
        self.name
            .draw(&mut scene, text, NAME, appearance, typing, false, None);
        let can = request::wrong(self.name.text()) != Some("");
        let look = |target: Target| match self.held {
            Some(held) if held == target => Look::Held,
            _ => Look::Rest,
        };
        button::chooser(
            &mut scene,
            text,
            FOLDER,
            &self.name_of(&self.folder),
            Some(&folder_picture()),
            look(Target::Folder),
            appearance,
        );
        button::push_symbol(
            &mut scene,
            MORE,
            "dots-three-bold",
            look(Target::More),
            appearance,
        );
        if let Some(note) = self.note {
            let style = style(tokens::TEXT_SMALL, tokens::REGULAR, palette.danger);
            line(&mut scene, text, note, &style, NAME.x, NOTE_MIDDLE);
        }
        button::push(
            &mut scene,
            text,
            CANCEL,
            "Cancel",
            Kind::Neutral,
            look(Target::Cancel),
            appearance,
        );
        let save = if can {
            look(Target::Save)
        } else {
            Look::Waiting
        };
        button::push(
            &mut scene,
            text,
            SAVE,
            "Save",
            Kind::Action,
            save,
            appearance,
        );
        if !typing && let Some((_, rect)) = ORDER.iter().find(|(t, _)| *t == self.focus) {
            button::focus(&mut scene, *rect, rect.h / 2.0);
        }
        scene
    }
}

fn title(asker: &Asker) -> String {
    if asker.name.is_empty() {
        "Save".to_owned()
    } else {
        format!("Save from {}", asker.name)
    }
}
