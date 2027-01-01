//! Input from libinput (devices opened by logind) to the seat: keys to the
//! window with the keyboard, the pointer to the window under it, a click
//! makes a window the active one – not through a panel of the shell above
//! it. Ctrl+Alt+F1…F12 do nothing and reach no window: Beize's sessions
//! have no consoles to switch to (ADR 0036 §7), and at the greeter the key
//! would lead past the password to a session still there – one logging
//! out, later one locked; between sessions Beize switches itself, as macOS
//! does (beize-login). Ctrl+Alt+T opens a terminal (`apps`); Super+F switches the
//! active window's fullscreen (ADR 0028 §2); Super+Shift+3 and Print take
//! a screenshot (`screenshot`).
//!
//! While a fullscreen window is in front, the panels show only with the
//! pointer at their edge of the screen, and the dock also while a maximized
//! one is on it (`State::reveal`).

use smithay::backend::input::{
    AbsolutePositionEvent, Axis, AxisSource, ButtonState, Event, InputBackend, InputEvent,
    KeyState, KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent, PointerMotionEvent,
};
use smithay::backend::libinput::LibinputInputBackend;
use smithay::input::keyboard::{FilterResult, Keysym, ModifiersState};
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent};
use smithay::reexports::input::DeviceCapability;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle, SERIAL_COUNTER};

use crate::apps;
use crate::decorations::Hit;
use crate::hold::Hold;
use crate::shell_v1::{MediaKey, VolumeKey};
use crate::state::{ClientState, State};
use crate::switcher::SwitcherKey;
use crate::windows::Arrow;

pub fn handle(state: &mut State, event: InputEvent<LibinputInputBackend>) {
    // Someone uses the computer (`idle`): any key, pointer, touch, tablet
    // or gesture – not a device plugged in or a lid switch. The event that
    // turns the screen on still reaches its window, as in Weston and Mutter.
    if !matches!(
        event,
        InputEvent::DeviceAdded { .. }
            | InputEvent::DeviceRemoved { .. }
            | InputEvent::SwitchToggle { .. }
            | InputEvent::Special(_)
    ) {
        state.input_came();
    }
    match event {
        // A keyboard's lights show the state it joins (niri does so too).
        InputEvent::DeviceAdded { mut device } => {
            if device.has_capability(DeviceCapability::Keyboard) {
                device.led_update(state.keyboard.led_state().into());
                state.keyboards.push(device);
            }
        }
        InputEvent::DeviceRemoved { device } => state.keyboards.retain(|k| *k != device),
        InputEvent::Keyboard { event } => key::<LibinputInputBackend>(state, &event),
        InputEvent::PointerMotion { event } => {
            state.pointer_rests = state.sleeps();
            let to = state.pointer + event.delta();
            let hold = state.hold();
            if hold == Hold::None || hold == Hold::Within && state.hold_allows(to) {
                move_to(state, to, event.time_msec());
            }
            state.moved_by(event.delta(), event.delta_unaccel(), event.time());
            if let Some(pointer) = state.seat.get_pointer() {
                pointer.frame(state);
            }
        }
        InputEvent::PointerMotionAbsolute { event } => {
            state.pointer_rests = state.sleeps();
            let area = state.screen_area();
            let to = event.position_transformed(area.size) + area.loc.to_f64();
            if state.hold() != Hold::Still {
                move_to(state, to, event.time_msec());
            }
        }
        InputEvent::PointerButton { event } => button::<LibinputInputBackend>(state, &event),
        InputEvent::PointerAxis { event } => axis::<LibinputInputBackend>(state, &event),
        _ => {}
    }
}

/// What a key the compositor takes does.
#[derive(Debug, PartialEq)]
enum Action {
    /// Ctrl+Alt+F1…F12: held back, see the module's doc.
    VtKey,
    OpenTerminal,
    ToggleFullscreen,
    BeizeMenu,
    Screenshot,
    Close,
    Arrow(Arrow),
    SwitcherStart(isize),
    Switcher(SwitcherKey),
    Volume(VolumeKey),
    Media(MediaKey),
    /// Super+L, as Windows and GNOME.
    Lock,
    /// An installed app's own (`app_keys`): its id and its action.
    App(String, String),
}

fn key<B: InputBackend>(state: &mut State, event: &B::KeyboardKeyEvent) {
    let code = event.key_code();
    let pressed = event.state() == KeyState::Pressed;
    let keyboard = state.keyboard.clone();
    let serial = SERIAL_COUNTER.next_serial();
    let client = keyboard
        .current_focus()
        .and_then(|surface| surface.client());
    let input = client.as_ref().map(|client| (serial, client.id()));
    if pressed {
        state.last_key = input;
    } else {
        state.last_release = input;
    }
    let action = keyboard.input(
        state,
        code,
        event.state(),
        serial,
        event.time_msec(),
        |state, modifiers, keysym| {
            if !pressed {
                return if state.taken_keys.remove(&code) {
                    FilterResult::Intercept(None)
                } else {
                    FilterResult::Forward
                };
            }
            // While the switcher is open it has every key but the modifiers:
            // a modifier stays whole for the window, so none stays held when
            // the keyboard moves on.
            if state.switcher.is_some() {
                let sym = keysym.modified_sym();
                if sym.is_modifier_key() {
                    return FilterResult::Forward;
                }
                state.taken_keys.insert(code);
                return FilterResult::Intercept(switcher_key(sym).map(Action::Switcher));
            }
            // Locked, only the volume and Super+L; the VT keys stay held back.
            let locked = state.locked();
            let latin = keysym.raw_latin_sym_or_raw_current_sym();
            match action(modifiers, keysym.modified_sym(), latin)
                .or_else(|| {
                    let (app, action) = state.app_keys.find(modifiers, latin)?;
                    Some(Action::App(app, action))
                })
                .filter(|a| {
                    !locked || matches!(a, Action::VtKey | Action::Volume(_) | Action::Lock)
                }) {
                Some(action) => {
                    state.taken_keys.insert(code);
                    FilterResult::Intercept(Some(action))
                }
                None => {
                    if let Some(client) = &client
                        && !keysym.modified_sym().is_modifier_key()
                    {
                        state.asked.went_on();
                        let paste = pastes(modifiers, keysym.modified_sym(), latin);
                        state.pasting.key(&client.id(), paste);
                    }
                    FilterResult::Forward
                }
            }
        },
    );
    match action.flatten() {
        Some(Action::VtKey) => {}
        // No app runs at the greeter (ADR 0036 §1.3).
        Some(Action::OpenTerminal) if crate::login::greeter() => {}
        Some(Action::OpenTerminal) => apps::open_terminal(),
        Some(Action::App(..))
            if crate::login::greeter() || state.overlay_keyboard.top().is_some() => {}
        Some(Action::App(app, action)) => {
            crate::app_keys::AppKeys::run(&app, &action);
        }
        Some(Action::ToggleFullscreen) => {
            let active = keyboard
                .current_focus()
                .and_then(|surface| state.window_for(&surface));
            if let Some(toplevel) = active.as_ref().and_then(|w| w.toplevel()) {
                state.toggle_fullscreen(&toplevel.clone());
            }
        }
        // Not past a dialog with the keyboard, as below.
        Some(Action::BeizeMenu) if state.overlay_keyboard.top().is_none() => {
            state.tell_beize_menu()
        }
        Some(Action::BeizeMenu) => {}
        Some(Action::Screenshot) => state.screenshot(),
        Some(Action::Lock) => state.lock(),
        // Not past a dialog with the keyboard: to what lies behind it.
        Some(Action::Close) if state.overlay_keyboard.top().is_none() => {
            if let Some(window) = state.active_window() {
                state.close(&window);
            }
        }
        Some(Action::Arrow(arrow)) if state.overlay_keyboard.top().is_none() => {
            state.asked.went_on();
            state.arrow_key(arrow);
        }
        Some(Action::Close | Action::Arrow(_)) => {}
        Some(Action::SwitcherStart(by)) => {
            state.switcher_start(by);
            state.switcher_held(code, by);
        }
        Some(Action::Switcher(key)) => {
            state.switcher_key(key);
            if let SwitcherKey::Step(by) = key {
                state.switcher_held(code, by);
            }
        }
        // Past fullscreen windows and dialogs, as macOS' volume keys.
        Some(Action::Volume(key)) => state.tell_volume_key(key),
        Some(Action::Media(key)) => state.tell_media_key(key),
        None => {}
    }
    if !pressed {
        state.switcher_let_go(Some(code));
    }
    // Alt let go, which went to the window whole: the choice.
    if state.switcher.is_some() && !keyboard.modifier_state().alt {
        state.switcher_choose();
    }
}

/// The keys that paste, in every app: Ctrl+V, with Shift too (a terminal's,
/// and as plain text), Shift+Insert, and a key of its own.
fn pastes(modifiers: &ModifiersState, sym: Keysym, latin: Option<Keysym>) -> bool {
    let ModifiersState {
        ctrl,
        alt,
        shift,
        logo,
        ..
    } = *modifiers;
    let v = matches!(sym, Keysym::v | Keysym::V) || latin == Some(Keysym::v);
    let insert = matches!(sym, Keysym::Insert | Keysym::KP_Insert);
    sym == Keysym::XF86_Paste || !alt && !logo && (ctrl && v || shift && !ctrl && insert)
}

/// What a key does while the switcher is open.
fn switcher_key(sym: Keysym) -> Option<SwitcherKey> {
    match sym {
        Keysym::Tab | Keysym::Right => Some(SwitcherKey::Step(1)),
        Keysym::ISO_Left_Tab | Keysym::Left => Some(SwitcherKey::Step(-1)),
        Keysym::Return | Keysym::KP_Enter => Some(SwitcherKey::Choose),
        Keysym::Escape => Some(SwitcherKey::Cancel),
        _ => None,
    }
}

/// The compositor's keys: Ctrl+Alt+F1…F12 (the layout gives them as VT
/// keysyms), held back, Ctrl+Alt+T for a new terminal, as on Ubuntu, Super+F for
/// fullscreen (Super belongs to the shell), Super+R for the Beize menu (the
/// owner's, 31.10.), Super+Shift+3 for a screenshot
/// (macOS' ⌘⇧3; the key's own level, whatever Shift makes of it) and Print
/// alone (Windows, GNOME), Alt+F4 to close the active window and Super+arrows
/// to snap it (Windows, ADR 0028 §7), and the volume and media keys with any
/// modifiers, for the shell (ADR 0035 §5). The letter counts as a Latin
/// layout among the loaded ones has it (Smithay), so with Russian next to
/// US the key stays where it is, as in GNOME.
fn action(modifiers: &ModifiersState, sym: Keysym, latin: Option<Keysym>) -> Option<Action> {
    let first = Keysym::XF86_Switch_VT_1.raw();
    if (first..=Keysym::XF86_Switch_VT_12.raw()).contains(&sym.raw()) {
        return Some(Action::VtKey);
    }
    match sym {
        Keysym::XF86_AudioRaiseVolume => return Some(Action::Volume(VolumeKey::Up)),
        Keysym::XF86_AudioLowerVolume => return Some(Action::Volume(VolumeKey::Down)),
        Keysym::XF86_AudioMute => return Some(Action::Volume(VolumeKey::Mute)),
        Keysym::XF86_AudioPlay => return Some(Action::Media(MediaKey::Play)),
        Keysym::XF86_AudioPause => return Some(Action::Media(MediaKey::Pause)),
        Keysym::XF86_AudioStop => return Some(Action::Media(MediaKey::Stop)),
        Keysym::XF86_AudioNext => return Some(Action::Media(MediaKey::Next)),
        Keysym::XF86_AudioPrev => return Some(Action::Media(MediaKey::Previous)),
        _ => {}
    }
    let only_ctrl_alt = modifiers.ctrl && modifiers.alt && !modifiers.shift && !modifiers.logo;
    let only_super = modifiers.logo && !modifiers.ctrl && !modifiers.alt && !modifiers.shift;
    let super_shift = modifiers.logo && modifiers.shift && !modifiers.ctrl && !modifiers.alt;
    let none = !(modifiers.logo || modifiers.shift || modifiers.ctrl || modifiers.alt);
    let only_alt = modifiers.alt && !modifiers.ctrl && !modifiers.shift && !modifiers.logo;
    if only_alt && sym == Keysym::F4 {
        return Some(Action::Close);
    }
    if only_alt && sym == Keysym::Tab {
        return Some(Action::SwitcherStart(1));
    }
    if modifiers.alt
        && modifiers.shift
        && !modifiers.ctrl
        && !modifiers.logo
        && sym == Keysym::ISO_Left_Tab
    {
        return Some(Action::SwitcherStart(-1));
    }
    if only_super {
        let arrow = match sym {
            Keysym::Left => Some(Arrow::Left),
            Keysym::Right => Some(Arrow::Right),
            Keysym::Up => Some(Arrow::Up),
            Keysym::Down => Some(Arrow::Down),
            _ => None,
        };
        if let Some(arrow) = arrow {
            return Some(Action::Arrow(arrow));
        }
    }
    match latin {
        Some(Keysym::t) if only_ctrl_alt => Some(Action::OpenTerminal),
        Some(Keysym::f) if only_super => Some(Action::ToggleFullscreen),
        Some(Keysym::r) if only_super => Some(Action::BeizeMenu),
        Some(Keysym::l) if only_super => Some(Action::Lock),
        Some(Keysym::_3) if super_shift => Some(Action::Screenshot),
        _ if sym == Keysym::Print && none => Some(Action::Screenshot),
        _ => None,
    }
}

/// The pointer over what is under it now, without moving: after a window
/// left the screen or came back.
pub fn refresh_pointer(state: &mut State) {
    let (at, time) = (state.pointer, state.time_msec());
    move_to(state, at, time);
}

/// What a client's surface has the pointer, and where that lies; none on a
/// window's edge strip in front.
fn under_pointer(state: &State) -> Option<(WlSurface, Point<f64, Logical>)> {
    if state.edge_under(state.pointer).is_some() {
        return None;
    }
    state.surface_under(state.pointer)
}

/// After events: the pointer over what is under it now, if that changed
/// without it moving – a window that moved, came or went, the end of a drag
/// (Smithay gives back what lay there before the drag's last step) –, as
/// niri's `refresh_pointer_contents`. While a button or a menu holds the
/// pointer, that keeps it.
pub fn follow_pointer(state: &mut State) {
    let held = state.seat.get_pointer().is_some_and(|p| p.is_grabbed());
    if !held && under_pointer(state) != state.pointer_under {
        refresh_pointer(state);
    }
}

/// A press on an open menu: its button, the menu's surface and where that
/// lies.
pub struct MenuPress {
    button: u32,
    surface: WlSurface,
    at: Point<f64, Logical>,
}

/// Whether `surface` is a menu of the app whose menu holds the pointer.
fn is_open_menu(state: &State, surface: &WlSurface) -> bool {
    state
        .popup_grab
        .as_ref()
        .filter(|grab| !grab.has_ended())
        .and_then(|grab| grab.current_grab())
        .is_some_and(|menu| menu.client() == surface.client())
        && state.popups.find_popup(surface).is_some()
}

/// What has the pointer, `under` it as it lies: while a button pressed on an
/// open menu is held, that menu, wherever the pointer goes, as KWin – a
/// slider of the control center follows a drag that leaves its tile, and
/// hears the release out there. Smithay holds a press on a window or panel
/// itself (`ClickGrab`), but not one while a menu has its grab: the slider
/// lost the pointer beside each tile and jumped when it came back (0.5.160).
/// Another menu of the app still takes it: from a menu into its submenu.
fn held_by_menu(
    state: &State,
    under: Option<(WlSurface, Point<f64, Logical>)>,
) -> Option<(WlSurface, Point<f64, Logical>)> {
    match &state.menu_press {
        Some(press)
            if is_open_menu(state, &press.surface)
                && !under
                    .as_ref()
                    .is_some_and(|(surface, _)| is_open_menu(state, surface)) =>
        {
            Some((press.surface.clone(), press.at))
        }
        _ => under,
    }
}

/// `to` kept on the screen: the last pixel is the limit, the cursor never
/// leaves it. Without a screen (`area` empty) the pointer is nowhere, which a
/// clamp to an empty range would make a panic.
pub(crate) fn on_screen(
    area: Rectangle<f64, Logical>,
    to: Point<f64, Logical>,
) -> Option<Point<f64, Logical>> {
    if area.size.w < 1.0 || area.size.h < 1.0 {
        return None;
    }
    Some(Point::from((
        to.x.clamp(area.loc.x, area.loc.x + area.size.w - 1.0),
        to.y.clamp(area.loc.y, area.loc.y + area.size.h - 1.0),
    )))
}

/// Where the pointer starts if no session before left one on the screen
/// (`State::pointer_stays`): in the middle, on a whole pixel, as KDE (KWin's
/// `PointerInputRedirection::init`) starts it. A pointer in the corner is hard
/// to find, one in the middle is where the eye already is.
pub(crate) fn start(area: Rectangle<i32, Logical>) -> Point<f64, Logical> {
    Point::from((
        f64::from(area.loc.x + area.size.w / 2),
        f64::from(area.loc.y + area.size.h / 2),
    ))
}

fn move_to(state: &mut State, to: Point<f64, Logical>, time: u32) {
    let Some(to) = on_screen(state.screen_area().to_f64(), to) else {
        return;
    };
    state.pointer = to;
    let revealed = state.reveal();
    let hovered = state.bar_hover(to);
    let under = held_by_menu(state, under_pointer(state));
    state.pointer_under.clone_from(&under);
    let own = under.is_none();
    let entered = under.as_ref().map(|(surface, _)| surface.clone());
    let mut new_surface = false;
    if let Some(pointer) = state.seat.get_pointer() {
        // Held by a drag, the cursor is the drag's, whatever it passes over.
        new_surface =
            entered.is_some() && pointer.current_focus() != entered && !pointer.is_grabbed();
        pointer.motion(
            state,
            under,
            &MotionEvent {
                location: to,
                serial: SERIAL_COUNTER.next_serial(),
                time,
            },
        );
        pointer.frame(state);
    }
    if own {
        state.own_cursor();
    } else if new_surface {
        // A surface newly under the pointer shows the arrow until its app
        // names an image (set_cursor, its answer to the enter just sent),
        // as a window without a cursor of its own on macOS – not the last
        // one, a resize arrow from the edge the pointer came over.
        state.default_cursor();
    }
    // Its plane moves and nothing is drawn, unless something follows it: a
    // window or a picture that is dragged, a button of a title bar.
    let held = state
        .seat
        .get_pointer()
        .is_some_and(|pointer| pointer.is_grabbed());
    if held || revealed || hovered {
        state.changed();
    } else {
        state.pointer_moved();
    }
}

fn button<B: InputBackend>(state: &mut State, event: &B::PointerButtonEvent) {
    let serial = SERIAL_COUNTER.next_serial();
    let pressed = event.state() == ButtonState::Pressed;
    // Before this press brings a window to the front.
    let front = state
        .keyboard
        .current_focus()
        .and_then(|surface| surface.client());
    // A press the shell's held popup took (`press_ends_popup_grab`), and
    // its release: neither goes anywhere else.
    if pressed && state.press_ends_popup_grab() {
        state.taken_buttons.push(event.button_code());
        return;
    }
    if !pressed
        && let Some(at) = state
            .taken_buttons
            .iter()
            .position(|&b| b == event.button_code())
    {
        state.taken_buttons.swap_remove(at);
        return;
    }
    if pressed {
        state.press_on_overlay(state.pointer);
    }
    let grabbed = state.seat.get_pointer().is_some_and(|p| p.is_grabbed());
    // On a window's edge in front (`edge_under`): the compositor resizes
    // it; the press goes to that drag (`windows`).
    if pressed
        && !grabbed
        && !state.panel_under(state.pointer)
        && !state.resize_from_edge(event.button_code(), serial)
        && let Some((window, hit)) = state.window_under(state.pointer)
    {
        state.asked.went_on();
        state.focus(Some(window.clone()));
        if hit == Hit::Bar {
            // The compositor's title bar (`decorations`): a drag goes to its
            // grab, like the edge's.
            state.bar_press(&window, event.button_code(), serial);
        }
    }
    let alt = state
        .seat
        .get_keyboard()
        .is_some_and(|k| k.modifier_state().alt);
    if pressed && alt && state.panel_under(state.pointer) {
        state.tell_alt_press();
    }
    if let Some(pointer) = state.seat.get_pointer() {
        let client = pointer.current_focus().and_then(|surface| surface.client());
        // The press: a menu opening on its release names it, too.
        if pressed {
            state.last_button = client.as_ref().map(|client| (serial, client.id()));
            // In an app's menu, too, which has the pointer.
            if client
                .as_ref()
                .and_then(|client| client.get_data::<ClientState>())
                .is_some_and(|data| !data.beizes())
            {
                state.asked.went_on();
            }
            if let Some(client) = client.as_ref().filter(|c| Some(*c) == front.as_ref()) {
                state.pasting.pressed(&client.id());
            }
            if state.menu_press.is_none()
                && let Some((surface, at)) = state.pointer_under.clone()
                && is_open_menu(state, &surface)
            {
                state.menu_press = Some(MenuPress {
                    button: event.button_code(),
                    surface,
                    at,
                });
            }
        }
        pointer.button(
            state,
            &ButtonEvent {
                button: event.button_code(),
                state: event.state(),
                serial,
                time: event.time_msec(),
            },
        );
        pointer.frame(state);
    }
    if !pressed {
        if state
            .menu_press
            .take_if(|press| press.button == event.button_code())
            .is_some()
        {
            // Now to what lies under it.
            refresh_pointer(state);
        }
        state.bar_release(event.button_code());
    }
}

/// Scrolling, smooth (touchpads) and by wheel clicks (`v120`), as libinput
/// reports it.
fn axis<B: InputBackend>(state: &mut State, event: &B::PointerAxisEvent) {
    let source = event.source();
    let mut frame = AxisFrame::new(event.time_msec()).source(source);
    for axis in [Axis::Horizontal, Axis::Vertical] {
        let v120 = event.amount_v120(axis);
        // A wheel click is 15 units of smooth scrolling, as in libinput.
        let amount = event
            .amount(axis)
            .unwrap_or_else(|| v120.unwrap_or(0.0) * 15.0 / 120.0);
        if amount != 0.0 {
            frame = frame.value(axis, amount);
            if let Some(v120) = v120 {
                frame = frame.v120(axis, v120 as i32);
            }
        } else if source == AxisSource::Finger {
            frame = frame.stop(axis);
        }
    }
    if let Some(pointer) = state.seat.get_pointer() {
        pointer.axis(state, frame);
        pointer.frame(state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_screen_the_pointer_is_nowhere() {
        let none = Rectangle::<f64, Logical>::default();
        assert_eq!(on_screen(none, (5.0, 5.0).into()), None);
        let screen = Rectangle::from_size((100.0, 50.0).into());
        assert_eq!(
            on_screen(screen, (500.0, -5.0).into()),
            Some((99.0, 0.0).into())
        );
    }

    #[test]
    fn the_pointer_starts_in_the_middle() {
        let screen = Rectangle::new((0, 0).into(), (2048, 1152).into());
        assert_eq!(start(screen), (1024.0, 576.0).into());
        // An odd size: on a whole pixel, which is on the screen.
        let screen = Rectangle::new((0, 0).into(), (1365, 767).into());
        assert_eq!(start(screen), (682.0, 383.0).into());
    }

    #[test]
    fn what_pastes_and_what_does_not() {
        let (none, ctrl, shift) = (
            held(false, false, false),
            held(true, false, false),
            held(false, false, true),
        );
        assert!(pastes(&ctrl, Keysym::v, Some(Keysym::v)));
        assert!(pastes(&held(true, false, true), Keysym::V, Some(Keysym::v)));
        // A Russian layout next to a Latin one.
        assert!(pastes(&ctrl, Keysym::Cyrillic_em, Some(Keysym::v)));
        assert!(pastes(&shift, Keysym::Insert, None));
        assert!(pastes(&none, Keysym::XF86_Paste, None));
        assert!(!pastes(&none, Keysym::v, Some(Keysym::v)));
        assert!(!pastes(&none, Keysym::Insert, None));
        assert!(!pastes(&ctrl, Keysym::Insert, None));
        assert!(!pastes(&ctrl, Keysym::c, Some(Keysym::c)));
        assert!(!pastes(
            &held(true, true, false),
            Keysym::v,
            Some(Keysym::v)
        ));
    }

    fn held(ctrl: bool, alt: bool, shift: bool) -> ModifiersState {
        ModifiersState {
            ctrl,
            alt,
            shift,
            ..ModifiersState::default()
        }
    }

    #[test]
    fn takes_only_its_own_keys() {
        let ctrl_alt = held(true, true, false);
        assert_eq!(
            action(&ctrl_alt, Keysym::XF86_Switch_VT_2, None),
            Some(Action::VtKey)
        );
        assert_eq!(
            action(&ctrl_alt, Keysym::t, Some(Keysym::t)),
            Some(Action::OpenTerminal)
        );
        // Russian active, US loaded too: the key of T gives Cyrillic ie.
        assert_eq!(
            action(&ctrl_alt, Keysym::Cyrillic_ie, Some(Keysym::t)),
            Some(Action::OpenTerminal)
        );
        for modifiers in [
            held(true, false, false),
            held(false, true, false),
            held(true, true, true),
        ] {
            assert_eq!(action(&modifiers, Keysym::t, Some(Keysym::t)), None);
        }
        assert_eq!(action(&ctrl_alt, Keysym::u, Some(Keysym::u)), None);
        let logo = ModifiersState {
            logo: true,
            ..ModifiersState::default()
        };
        assert_eq!(
            action(&logo, Keysym::f, Some(Keysym::f)),
            Some(Action::ToggleFullscreen)
        );
        assert_eq!(action(&ctrl_alt, Keysym::f, Some(Keysym::f)), None);
        assert_eq!(action(&logo, Keysym::t, Some(Keysym::t)), None);
        assert_eq!(
            action(&logo, Keysym::r, Some(Keysym::r)),
            Some(Action::BeizeMenu)
        );
        assert_eq!(action(&ctrl_alt, Keysym::r, Some(Keysym::r)), None);
        assert_eq!(
            action(&logo, Keysym::l, Some(Keysym::l)),
            Some(Action::Lock)
        );
        // Super+Shift+3: Shift makes § of the key on a German layout, # on
        // a US one; the key's own level is 3 on both.
        let super_shift = ModifiersState {
            logo: true,
            shift: true,
            ..ModifiersState::default()
        };
        for shifted in [Keysym::section, Keysym::numbersign] {
            assert_eq!(
                action(&super_shift, shifted, Some(Keysym::_3)),
                Some(Action::Screenshot)
            );
        }
        assert_eq!(action(&logo, Keysym::_3, Some(Keysym::_3)), None);
        let none = ModifiersState::default();
        assert_eq!(
            action(&none, Keysym::Print, Some(Keysym::Print)),
            Some(Action::Screenshot)
        );
        assert_eq!(action(&ctrl_alt, Keysym::Print, Some(Keysym::Print)), None);
        let alt = held(false, true, false);
        assert_eq!(action(&alt, Keysym::F4, None), Some(Action::Close));
        assert_eq!(action(&none, Keysym::F4, None), None);
        assert_eq!(
            action(&alt, Keysym::Tab, None),
            Some(Action::SwitcherStart(1))
        );
        assert_eq!(
            action(&held(false, true, true), Keysym::ISO_Left_Tab, None),
            Some(Action::SwitcherStart(-1))
        );
        assert_eq!(action(&none, Keysym::Tab, None), None);
        assert_eq!(switcher_key(Keysym::Tab), Some(SwitcherKey::Step(1)));
        assert_eq!(switcher_key(Keysym::a), None);
        assert_eq!(
            action(&logo, Keysym::Left, None),
            Some(Action::Arrow(Arrow::Left))
        );
        assert_eq!(
            action(&logo, Keysym::Down, None),
            Some(Action::Arrow(Arrow::Down))
        );
        // Text fields keep their arrow keys.
        assert_eq!(action(&none, Keysym::Left, None), None);
        assert_eq!(action(&alt, Keysym::Left, None), None);
    }
}
