//! The control center's buttons by the names the shell gives them
//! (os/beize-shell/src/control_center.rs, `controls`): a scenario says what
//! it presses, and no test knows how far a button lies from which edge.

use anyhow::{Context, Result, ensure};

use super::desktop::{BAR_MARGIN, MENU_BAR};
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

#[cfg(test)]
mod tests {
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
