//! What a scenario presses, by the names Beize gives it: the control
//! center's buttons (os/beize-shell/src/control_center.rs, `controls`), a
//! menu's rows (os/beize-ui/src/menu.rs, `places`), the dock's tiles. No test
//! knows how high a row is or how far a button lies from which edge.

use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};

use std::path::Path;

use super::desktop::{
    BAR_MARGIN, DOCK_ZONE, MENU_BAR, bar_buttons, until_compositor_says, until_shell_says,
    wait_for_menu,
};
use super::pause;
use crate::vm::console::{click, keys};
use crate::vm::debug::Shell;

type Point = (i32, i32);

/// The last line the shell said that begins with `start`, once `ready` (a
/// grep's options and pattern) takes it, and without `start`.
fn last_line(shell: &Shell, start: &str, ready: &str) -> Result<String> {
    let lines = shell.capture(&format!(
        "said() {{ journalctl --user -b -u beize-shell.service -o cat | grep '^{start}' \
         | tail -n 1; }}; for i in $(seq 300); do said | grep -q {ready} && break; sleep 0.2; \
         [ $i -lt 300 ] || echo BEIZE-NOT-SAID; done; said"
    ))?;
    let line = lines.iter().find_map(|l| l.strip_prefix(start));
    ensure!(
        !lines.iter().any(|l| l == "BEIZE-NOT-SAID"),
        "the shell never said what was looked for ({ready}); last it said: {start}{}",
        line.unwrap_or("nothing")
    );
    Ok(line
        .with_context(|| format!("the shell said no {start:?}: {lines:?}"))?
        .to_owned())
}

/// Where the popup's `at` is on the screen: its right end where the menu
/// bar's margin ends, right below the bar.
fn on_screen(screen: (usize, usize), width: usize, (x, y): Point) -> Result<Point> {
    let left = screen
        .0
        .checked_sub(BAR_MARGIN + width)
        .context("the control center is wider than the screen")?;
    Ok((i32::try_from(left)? + x, i32::try_from(MENU_BAR)? + y))
}

fn point(text: &str) -> Option<Point> {
    let (x, y) = text.split_once(',')?;
    Some((x.parse().ok()?, y.parse().ok()?))
}

/// Width and buttons, from "340: network 82,50; network button 38,50".
fn parse(line: &str) -> Option<(usize, Vec<(&str, Point)>)> {
    let (width, controls) = line.split_once(": ")?;
    let controls = controls
        .split("; ")
        .map(|c| {
            let (name, at) = c.rsplit_once(' ')?;
            Some((name, point(at)?))
        })
        .collect::<Option<_>>()?;
    Some((width.parse().ok()?, controls))
}

/// Opens the control center by its button, and waits until it has grown:
/// only then its buttons lie where the shell says.
pub(super) fn open_control_center(shell: &Shell, qmp: &Path, screen: (usize, usize)) -> Result<()> {
    let (_, button) = bar_buttons(shell)?;
    until_compositor_says(shell, "animation: control center appeared", || {
        until_shell_says(shell, "ControlCenter open", || {
            click(qmp, screen, button, 1)
        })
    })
}

/// Closes the control center, no module open, by Escape.
pub(super) fn close_control_center(shell: &Shell, qmp: &Path) -> Result<()> {
    until_shell_says(shell, "ControlCenter closed", || keys(qmp, &["esc"]))
}

/// Where to press the button `name` of the control center, which shows or
/// showed its grid.
pub(super) fn control(shell: &Shell, screen: (usize, usize), name: &str) -> Result<Point> {
    let line = last_line(
        shell,
        "control center controls in ",
        &format!("-E '[:;] {name} [0-9]'"),
    )?;
    let (width, controls) =
        parse(&line).with_context(|| format!("not the buttons' places: {line}"))?;
    let (_, at) = controls
        .iter()
        .find(|(n, _)| *n == name)
        .with_context(|| format!("the control center has no {name:?}: {line}"))?;
    on_screen(screen, width, *at)
}

/// Where to press the slider `name` ("volume", "brightness") for `percent`.
pub(super) fn slider(
    shell: &Shell,
    screen: (usize, usize),
    name: &str,
    percent: i32,
) -> Result<Point> {
    let (none, y) = control(shell, screen, &format!("{name} 0"))?;
    let (all, _) = control(shell, screen, &format!("{name} 100"))?;
    Ok((none + (all - none) * percent / 100, y))
}

/// Where to press the rows of the open module, its headings among them,
/// once it has `count`.
pub(super) fn rows(shell: &Shell, screen: (usize, usize), count: usize) -> Result<Vec<Point>> {
    let line = last_line(
        shell,
        "control center rows: ",
        &format!("-E '^control center rows:( [0-9]+,[0-9]+){{{count},}}$'"),
    )?;
    // As wide as the grid, whose width the shell said as it opened.
    let grid = last_line(shell, "control center controls in ", "-F :")?;
    let (width, _) = parse(&grid).with_context(|| format!("not the buttons' places: {grid}"))?;
    line.split(' ')
        .map(|at| {
            let at = point(at).with_context(|| format!("not a row's place: {line}"))?;
            on_screen(screen, width, at)
        })
        .collect()
}

/// The named places of a line: "Copy 56,21 | Select All 56,81". A title may
/// hold the separator itself; what is no place then is left out.
fn places(line: &str) -> Vec<(String, Point)> {
    line.split(" | ")
        .filter_map(|part| {
            let (name, at) = part.rsplit_once(' ')?;
            Some((name.to_owned(), point(at)?))
        })
        .collect()
}

/// An open menu: where it lies, and its rows in it.
pub(super) struct OpenMenu {
    at: Point,
    rows: Vec<(String, Point)>,
}

impl OpenMenu {
    /// The row `name`'s place in the list; a title that goes on ("Log Out
    /// Joe…") is found by its beginning, if only one begins so.
    fn find(&self, name: &str) -> Result<usize> {
        if let Some(i) = self.rows.iter().position(|(n, _)| n == name) {
            return Ok(i);
        }
        let begins: Vec<usize> = (0..self.rows.len())
            .filter(|&i| {
                self.rows[i]
                    .0
                    .strip_prefix(name)
                    .is_some_and(|rest| rest.starts_with(' '))
            })
            .collect();
        let names: Vec<&str> = self.rows.iter().map(|(n, _)| n.as_str()).collect();
        match begins[..] {
            [i] => Ok(i),
            [] => bail!("the menu has no {name:?}, but {names:?}"),
            _ => bail!("several rows of the menu begin with {name:?}: {names:?}"),
        }
    }

    /// Where to press the row `name` on the screen.
    pub(super) fn row(&self, name: &str) -> Result<Point> {
        let (_, (x, y)) = self.rows[self.find(name)?];
        Ok((self.at.0 + x, self.at.1 + y))
    }

    /// How often Down goes from the bar to the row `name`, every row before
    /// it enabled.
    pub(super) fn steps_to(&self, name: &str) -> Result<usize> {
        Ok(self.find(name)? + 1)
    }

    pub(super) fn has(&self, name: &str) -> bool {
        self.rows.iter().any(|(n, _)| n == name)
    }

    pub(super) fn names(&self) -> Vec<&str> {
        self.rows.iter().map(|(n, _)| n.as_str()).collect()
    }
}

const SESSION_SAID: &str = "journalctl --user -b -o cat";
const COMPOSITOR_SAID: &str = "journalctl --user -b -u beize-compositor.service -o cat";

/// Does `act`, which opens a menu or moves one, and waits until the
/// compositor shows it and its app said its rows.
pub(super) fn menu(shell: &Shell, act: impl FnOnce() -> Result<()>) -> Result<OpenMenu> {
    let lines = shell.capture(&format!(
        "echo BEIZE-MENUS-$({COMPOSITOR_SAID} | grep -c '^menu shown at '); \
         echo BEIZE-ROWS-$({SESSION_SAID} | grep -c '^menu rows: ')"
    ))?;
    let count = |start: &str| -> Result<usize> {
        lines
            .iter()
            .find_map(|l| l.strip_prefix(start)?.parse().ok())
            .with_context(|| format!("could not count the menus: {lines:?}"))
    };
    let (shown, said) = (count("BEIZE-MENUS-")?, count("BEIZE-ROWS-")?);
    act()?;
    wait_for_menu(shell, shown + 1)?;
    // Two programs say the two lines: the rows may come after the place.
    let lines = shell.capture(&format!(
        "for i in $(seq 300); do [ $({SESSION_SAID} | grep -c '^menu rows: ') -gt {said} ] \
         && break; sleep 0.2; [ $i -lt 300 ] || echo BEIZE-NOT-SAID; done; \
         {SESSION_SAID} | grep '^menu rows: ' | tail -n 1; \
         {COMPOSITOR_SAID} | grep '^menu shown at ' | tail -n 1"
    ))?;
    ensure!(
        !lines.iter().any(|l| l == "BEIZE-NOT-SAID"),
        "a menu showed, but its app did not say its rows; the last it said: {lines:?}"
    );
    let line = |start: &str| lines.iter().find_map(|l| l.strip_prefix(start));
    let at = line("menu shown at ")
        .and_then(point)
        .with_context(|| format!("the compositor did not say where the menu is: {lines:?}"))?;
    let rows = places(line("menu rows: ").context("the menu's app said no rows")?);
    Ok(OpenMenu { at, rows })
}

/// As `menu`, for the shell's, which also says `opened`.
pub(super) fn shell_menu(
    shell: &Shell,
    opened: &str,
    act: impl FnOnce() -> Result<()>,
) -> Result<OpenMenu> {
    menu(shell, || until_shell_says(shell, opened, act))
}

/// Where to press the dock's tile of `app`, once the dock on the screen has
/// the apps the shell named last.
pub(super) fn tile(shell: &Shell, screen: (usize, usize), app: &str) -> Result<Point> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let lines = shell.capture(
            "for l in 'dock: ' 'dock tiles in '; do journalctl --user -b -u beize-shell.service \
             -o cat | grep \"^$l\" | tail -n 1; done",
        )?;
        let line = |start: &str| lines.iter().find_map(|l| l.strip_prefix(start));
        let apps: Vec<&str> = line("dock: ")
            .unwrap_or_default()
            .split(", ")
            .map(|a| a.strip_suffix(" running").unwrap_or(a))
            .collect();
        if let Some((width, tiles)) = line("dock tiles in ").and_then(|l| l.split_once(": ")) {
            let tiles = places(tiles);
            let drawn = tiles.iter().map(|(name, _)| name.as_str());
            if drawn.eq(apps.iter().copied()) {
                let (_, (x, y)) = tiles
                    .iter()
                    .find(|(name, _)| name == app)
                    .with_context(|| format!("the dock has no {app:?}: {lines:?}"))?;
                // In the middle of the bottom edge.
                let left = (screen.0 - width.parse::<usize>()?) / 2;
                let top = screen.1 - DOCK_ZONE;
                return Ok((i32::try_from(left)? + x, i32::try_from(top)? + y));
            }
        }
        ensure!(
            Instant::now() < deadline,
            "the dock never showed the apps the shell named: {lines:?}"
        );
        pause::look_again(Duration::from_millis(200));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_menus_rows_are_found_by_name() {
        let menu = OpenMenu {
            at: (100, 32),
            rows: places(
                "Hide Terminal 56,21 | Hide Others 56,51 | a | b 56,81 | Log Out Joe… 56,125",
            ),
        };
        assert_eq!(menu.row("Hide Others").unwrap(), (156, 83));
        assert_eq!(menu.row("Log Out").unwrap(), (156, 157));
        assert_eq!(menu.steps_to("Hide Others").unwrap(), 2);
        assert!(
            menu.row("Hide")
                .unwrap_err()
                .to_string()
                .contains("several")
        );
        assert!(
            menu.row("Quit")
                .unwrap_err()
                .to_string()
                .contains("no \"Quit\"")
        );
        assert!(!menu.has("Hide"));
    }

    use super::*;

    #[test]
    fn the_shells_line_is_read() {
        let (width, controls) = parse("340: network 82,50; network button 38,50").unwrap();
        assert_eq!(width, 340);
        assert_eq!(
            controls,
            [("network", (82, 50)), ("network button", (38, 50))]
        );
        assert_eq!(on_screen((1280, 800), width, (82, 50)).unwrap(), (1002, 82));
        assert!(parse("340: network").is_none());
    }
}
