//! A window and its dialogs (`xdg_toplevel.set_parent`, and across an app's
//! connections `xdg_foreign`, as GTK's file chooser asks it for a browser):
//! a dialog opens over its window and stays above it; either brought to the
//! front brings the other along, as on macOS and in GNOME.

use smithay::wayland::xdg_foreign::{XdgForeignHandler, XdgForeignState};

use super::*;

impl State {
    /// The window `window` is a dialog of, on the screen.
    pub(super) fn parent(&self, window: &Window) -> Option<Window> {
        let parent = window.toplevel()?.parent()?;
        // Minimized, too: its app's symbol says that the dialog waits (`forward`).
        self.any_window(&parent)
    }

    /// Whether the active window is a dialog on glass of `window`: that one
    /// is the active one to the person, its app in the menu bar.
    pub fn dialog_active_over(&self, window: &Window) -> bool {
        self.active_window()
            .is_some_and(|active| self.asked_by(&active) == *window && active != *window)
    }

    /// The window the dialog on glass `window` is about, through dialogs of
    /// dialogs; `window` itself if it is none.
    pub fn asked_by(&self, window: &Window) -> Window {
        let mut at = window.clone();
        let mut been = Vec::new();
        while on_glass(&at)
            && let Some(parent) = self.parent(&at)
            && !been.contains(&parent)
        {
            been.push(at);
            at = parent;
        }
        at
    }

    /// The dialog on glass open over `window`, through dialogs of dialogs:
    /// it is in front, so the keyboard is its (ADR 0030). `window` itself if
    /// there is none.
    pub fn asking_over(&self, window: &Window) -> Window {
        let mut at = window.clone();
        let mut been = Vec::new();
        while let Some(dialog) = self
            .space
            .elements()
            .rev()
            .find(|w| on_glass(w) && self.parent(w).as_ref() == Some(&at))
            && !been.contains(dialog)
        {
            been.push(at);
            at = dialog.clone();
        }
        at
    }

    /// The windows `window` is a dialog of, through dialogs of dialogs, the nearest
    /// first.
    pub fn parents(&self, window: &Window) -> Vec<Window> {
        let mut parents = Vec::new();
        let mut at = window.clone();
        // A ring of parents ends where it began.
        while let Some(parent) = self.parent(&at)
            && parent != *window
            && !parents.contains(&parent)
        {
            parents.push(parent.clone());
            at = parent;
        }
        parents
    }

    /// Brings `window` to the front with its family: the windows it is a
    /// dialog of right below, its own dialogs above it.
    pub fn raise(&mut self, window: &Window, activate: bool) {
        let below = self.parents(window);
        for parent in below.iter().rev() {
            self.space.raise_element(parent, false);
        }
        self.space.raise_element(window, activate);
        let mut above = vec![window.clone()];
        let mut next = 0;
        while next < above.len() {
            // In the order they lie.
            let dialogs: Vec<Window> = self
                .space
                .elements()
                .filter(|w| self.parent(w).as_ref() == Some(&above[next]))
                .filter(|w| !above.contains(w) && !below.contains(w))
                .cloned()
                .collect();
            for dialog in dialogs {
                self.space.raise_element(&dialog, false);
                above.push(dialog);
            }
            next += 1;
        }
    }

    /// Moves `window`, and leaves it where it lies among the others: Smithay brings
    /// to the top what it maps, and a window from behind would cover the one that
    /// has the keyboard.
    pub(super) fn move_where_it_lies(&mut self, window: &Window, to: Point<i32, Logical>) {
        let above = self.space.elements().skip_while(|w| *w != window).skip(1);
        let above: Vec<Window> = above.cloned().collect();
        self.space.map_element(window.clone(), to, false);
        for other in &above {
            self.space.raise_element(other, false);
        }
    }

    /// Where a dialog of `size` opens: in the middle of its window, within
    /// the screen's area for windows.
    pub(super) fn dialog_place(
        &self,
        window: &Window,
        size: Size<i32, Logical>,
    ) -> Option<Point<i32, Logical>> {
        let parent = self.parent(window)?;
        let over = frame(&parent, self.space.element_geometry(&parent)?);
        Some(centred_over(over, size, self.window_area()))
    }
}

/// Whether `window` is a dialog of one of Beize's programs.
pub fn on_glass(window: &Window) -> bool {
    window
        .toplevel()
        .is_some_and(|t| crate::glass::window_has(t.wl_surface()))
}

fn centred_over(
    over: Rectangle<i32, Logical>,
    size: Size<i32, Logical>,
    area: Rectangle<i32, Logical>,
) -> Point<i32, Logical> {
    let along = |at: i32, length: i32, own: i32, from: i32, all: i32| {
        (at + (length - own) / 2).clamp(from, from.max(from + all - own))
    };
    Point::from((
        along(over.loc.x, over.size.w, size.w, area.loc.x, area.size.w),
        along(over.loc.y, over.size.h, size.h, area.loc.y, area.size.h),
    ))
}

impl XdgForeignHandler for State {
    fn xdg_foreign_state(&mut self) -> &mut XdgForeignState {
        &mut self.xdg_foreign
    }
}

smithay::delegate_xdg_foreign!(State);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dialog_opens_over_its_window_and_on_the_screen() {
        let area = Rectangle::new((0, 32).into(), (1000, 700).into());
        let over = |x, y| Rectangle::new((x, y).into(), (400, 300).into());
        let place = |over, size: (i32, i32)| centred_over(over, size.into(), area);
        assert_eq!(place(over(100, 100), (200, 100)), (200, 200).into());
        // At the edges it stays whole; one too large keeps its title bar.
        assert_eq!(place(over(-300, 600), (200, 200)), (0, 532).into());
        assert_eq!(place(over(900, 32), (200, 100)), (800, 132).into());
        assert_eq!(place(over(100, 100), (2000, 2000)), (0, 32).into());
    }
}
