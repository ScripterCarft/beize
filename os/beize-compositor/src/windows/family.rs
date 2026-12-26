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
        self.window_for(&parent)
    }

    /// Brings `window` to the front with its family: the windows it is a
    /// dialog of right below, its own dialogs above it.
    pub fn raise(&mut self, window: &Window, activate: bool) {
        let mut below = Vec::new();
        let mut at = window.clone();
        // A ring of parents ends where it began.
        while let Some(parent) = self.parent(&at)
            && parent != *window
            && !below.contains(&parent)
        {
            below.push(parent.clone());
            at = parent;
        }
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
