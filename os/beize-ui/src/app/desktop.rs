//! What only the shell asks of the compositor (`beize_shell_v1`, ADR
//! 0028 §1): the desktop's windows and what to do with them, Alt+Tab,
//! the appearance, the dock's icons, marks for animations. Other apps
//! never see that global.

use super::*;

impl App {
    /// Hears of the desktop's windows from now on: only the shell may
    /// (beize-shell-v1; the compositor offers it to no other client).
    pub fn watch_desktop(&mut self) -> Result<()> {
        if self.state.desktop.is_none() {
            let shell = self
                .globals
                .bind(&self.queue.handle(), 1..=1, ())
                .context("the compositor offers this program no list of windows")?;
            self.state.desktop = Some(Desktop::new(shell));
        }
        Ok(())
    }

    /// The desktop's windows, in the order they opened (`watch_desktop`).
    pub fn desktop_windows(&self) -> Vec<DesktopWindow> {
        self.state
            .desktop
            .as_ref()
            .map(|d| d.windows().cloned().collect())
            .unwrap_or_default()
    }

    /// Whether the Beize menu's key was pressed since the last asked.
    pub fn take_beize_menu_key(&mut self) -> bool {
        self.state
            .desktop
            .as_mut()
            .is_some_and(|d| std::mem::take(&mut d.beize_menu_key))
    }

    /// Whether Alt was held as a panel was pressed, since the last asked.
    pub fn take_alt_press(&mut self) -> bool {
        self.state
            .desktop
            .as_mut()
            .is_some_and(|d| std::mem::take(&mut d.alt_press))
    }

    /// The volume keys pressed since the last asked, in order
    /// (`watch_desktop`).
    pub fn take_volume_keys(&mut self) -> Vec<crate::VolumeKey> {
        self.state
            .desktop
            .as_mut()
            .map(|d| std::mem::take(&mut d.volume_keys))
            .unwrap_or_default()
    }

    /// The media keys pressed since the last asked, in order
    /// (`watch_desktop`).
    pub fn take_media_keys(&mut self) -> Vec<crate::MediaKey> {
        self.state
            .desktop
            .as_mut()
            .map(|d| std::mem::take(&mut d.media_keys))
            .unwrap_or_default()
    }

    /// The apps that wanted what was copied without the keys that paste, since the last asked
    /// (`watch_desktop`).
    pub fn take_pastes_without_keys(&mut self) -> Vec<String> {
        self.state
            .desktop
            .as_mut()
            .map(|d| std::mem::take(&mut d.pastes_without_keys))
            .unwrap_or_default()
    }

    /// How light it is behind the menu bar (`watch_desktop`): light wants
    /// dark ink. The appearance's until the compositor has measured it.
    pub fn menu_bar_backdrop(&self) -> Appearance {
        self.state
            .desktop
            .as_ref()
            .and_then(|d| d.menu_bar_backdrop)
            .unwrap_or_else(|| self.appearance())
    }

    /// Brings a window of the desktop to the front, back on the screen if
    /// it was minimized.
    pub fn activate_desktop_window(&mut self, id: DesktopWindowId) {
        if let Some(desktop) = &self.state.desktop {
            desktop.activate(id);
        }
    }

    /// The switcher (Alt+Tab) while the compositor shows it (`watch_desktop`).
    pub fn desktop_switcher(&self) -> Option<SwitcherNews> {
        self.state.desktop.as_ref()?.switcher.clone()
    }

    /// The pointer moved onto a window's tile in the switcher.
    pub fn switcher_hover(&mut self, id: DesktopWindowId) {
        if let Some(desktop) = &self.state.desktop {
            desktop.switcher_hover(id);
        }
    }

    /// A click on a window's tile in the switcher: it is chosen.
    pub fn switcher_choose(&mut self, id: DesktopWindowId) {
        if let Some(desktop) = &self.state.desktop {
            desktop.switcher_choose(id);
        }
    }

    /// The compositor draws these windows' live pictures on `id`, each in its
    /// rectangle; applies with its next draw.
    /// The shell's window `id` is a dialog: the compositor shows it
    /// appearing and going (ADR 0032). Before its first content.
    pub fn mark_dialog(&mut self, id: WindowId) {
        if let (Some(wl), Some(desktop)) = (
            self.state.surface(id).map(|s| s.wl.clone()),
            &self.state.desktop,
        ) {
            desktop.dialog(&wl);
        }
    }

    /// The shell's popup `id` grows out of the rectangle it is anchored
    /// to and goes back into it (the control center, ADR 0032). Before its
    /// first content.
    pub fn mark_grows(&mut self, id: WindowId) {
        if let (Some(wl), Some(desktop)) = (
            self.state.surface(id).map(|s| s.wl.clone()),
            &self.state.desktop,
        ) {
            desktop.grows(&wl);
        }
    }

    /// The cover `id` (`App::cover`) comes, or goes while it stays open:
    /// the compositor moves it, never the app. First before its first
    /// content.
    pub fn show_cover(&mut self, id: WindowId, here: bool) {
        if let (Some(wl), Some(desktop)) = (
            self.state.surface(id).map(|s| s.wl.clone()),
            &self.state.desktop,
        ) {
            desktop.cover(&wl, here);
            if let Some(window) = self.windows.iter_mut().find(|w| w.id == id) {
                window.sparse = Some(desktop.shell());
            }
        }
    }

    /// The shell's window `id` fades in with its first frame, and with
    /// `out` fades out when closed – the compositor fades it, never the
    /// app (the switcher, the level display). Before its first content.
    pub fn mark_fades(&mut self, id: WindowId, out: bool) {
        if let (Some(wl), Some(desktop)) = (
            self.state.surface(id).map(|s| s.wl.clone()),
            &self.state.desktop,
        ) {
            desktop.fades(&wl, out);
        }
    }

    /// While `hold`, a press outside the shell's grabbing popup `id` does
    /// not close it: it is taken, and `take_pressed_outside` says so (the
    /// control center's module goes back to its grid, as macOS').
    pub fn hold_outside(&mut self, id: WindowId, hold: bool) {
        if let (Some(wl), Some(desktop)) = (
            self.state.surface(id).map(|s| s.wl.clone()),
            &self.state.desktop,
        ) {
            desktop.hold_outside(&wl, hold);
        }
    }

    /// Whether the window in front fills the screen, over the menu bar.
    pub fn menu_bar_covered(&self) -> bool {
        self.state.desktop.as_ref().is_some_and(|d| d.covered)
    }

    /// The lock screen covers all (`watch_desktop`).
    pub fn locked(&self) -> bool {
        self.state.desktop.as_ref().is_some_and(|d| d.locked)
    }

    /// Has the lock screen show what came, `beize_shell_v1.set_lock_notes`
    /// says how; empty, nothing.
    pub fn set_lock_notes(&self, came: &str) {
        if let Some(desktop) = &self.state.desktop {
            desktop.set_lock_notes(came);
        }
    }

    /// What the shell has the lock screen show.
    pub fn lock_notes(&self) -> &str {
        self.state.desktop.as_ref().map_or("", |d| &d.lock_notes)
    }

    /// Has the shell open what came from `app` once unlocked: the lock
    /// screen's, before `unlock`.
    pub fn open_lock_note(&self, app: &str) {
        if let Some(desktop) = &self.state.desktop {
            desktop.open_lock_note(app);
        }
    }

    /// The app it was unlocked for, to see what came from it, since the last
    /// asked.
    pub fn take_lock_note_opened(&mut self) -> Option<String> {
        self.state.desktop.as_mut()?.lock_note_opened.take()
    }

    /// Whether a press outside the held popup came since the last asked.
    pub fn take_pressed_outside(&mut self) -> bool {
        self.state
            .desktop
            .as_mut()
            .is_some_and(|d| std::mem::take(&mut d.pressed_outside))
    }

    /// The dialog `id` shakes: a wrong answer.
    pub fn shake(&mut self, id: WindowId) {
        if let (Some(wl), Some(desktop)) = (
            self.state.surface(id).map(|s| s.wl.clone()),
            &self.state.desktop,
        ) {
            desktop.shake(&wl);
        }
    }

    /// Where the apps' symbols lie in the window `id` (the dock), by app
    /// id; applies with its next draw.
    pub fn show_dock_icons(&mut self, id: WindowId, icons: &[(String, beize_draw::Rect)]) {
        let Some(wl) = self.state.surface(id).map(|s| s.wl.clone()) else {
            return;
        };
        if let Some(desktop) = &self.state.desktop {
            desktop.show_dock_icons(&wl, icons);
        }
    }

    pub fn show_thumbnails(
        &mut self,
        id: WindowId,
        pictures: &[(DesktopWindowId, beize_draw::Rect)],
    ) {
        let Some(wl) = self.state.surface(id).map(|s| s.wl.clone()) else {
            return;
        };
        if let Some(desktop) = &self.state.desktop {
            desktop.show_thumbnails(&wl, pictures);
        }
    }

    /// The user chose command `command` of a window's menus (the shell).
    pub fn activate_menu(&mut self, id: DesktopWindowId, command: u32) {
        if let Some(desktop) = &self.state.desktop {
            desktop.menu_activate(id, command);
        }
    }

    /// Takes a window of the desktop off the screen.
    pub fn minimize_desktop_window(&mut self, id: DesktopWindowId) {
        if let Some(desktop) = &self.state.desktop {
            desktop.minimize(id);
        }
    }

    /// Hides the app of a window of the desktop, as macOS' Hide: its
    /// windows leave the screen until one of them is activated.
    pub fn hide_desktop_app(&mut self, id: DesktopWindowId) {
        if let Some(desktop) = &self.state.desktop {
            desktop.hide_app(id);
        }
    }

    /// Maximizes a window of the desktop, or brings it back.
    pub fn zoom_desktop_window(&mut self, id: DesktopWindowId) {
        if let Some(desktop) = &self.state.desktop {
            desktop.zoom(id);
        }
    }

    /// Moves a window of the desktop to `place`.
    pub fn move_desktop_window(&mut self, id: DesktopWindowId, place: DesktopPlace) {
        if let Some(desktop) = &self.state.desktop {
            desktop.move_to(id, place);
        }
    }

    /// Asks a window of the desktop to close, as its own close button does.
    pub fn close_desktop_window(&mut self, id: DesktopWindowId) {
        if let Some(desktop) = &self.state.desktop {
            desktop.close(id);
        }
    }

    /// Switches the system's appearance (the control center; only the
    /// shell, `watch_desktop`): the compositor keeps it and tells the shell
    /// back (`appearance`).
    pub fn choose_appearance(&mut self, appearance: Appearance) {
        if let Some(desktop) = &self.state.desktop {
            desktop.choose_appearance(appearance);
        }
    }

    /// Locks the session: the lock screen comes (ADR 0036 §1.5).
    pub fn lock(&mut self) {
        if let Some(desktop) = &self.state.desktop {
            desktop.lock();
        }
    }

    /// Unlocks it; the compositor hears this from the lock screen only,
    /// and closes its cover once that has gone.
    pub fn unlock(&mut self) {
        if let Some(desktop) = &self.state.desktop {
            desktop.unlock();
        }
    }

    /// Tells the compositor the shell's panels are drawn, so the desktop
    /// appears in one piece (ADR 0028 §6): once, after the first draw of
    /// each (`watch_desktop`).
    pub fn desktop_ready(&mut self) {
        if let Some(desktop) = &self.state.desktop {
            desktop.ready();
        }
    }
}
