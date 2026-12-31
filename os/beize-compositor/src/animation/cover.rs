//! Signing in and out as one motion (ADR 0036 §1.4): the greeter's cover
//! lands on the background, which is nearer while it is there. Signing in, the
//! greeter stands as it is until the desktop is ready. Then the desktop moves
//! all of it from its first frame on: the greeter's last picture settles with
//! the background and fades, the panels land from a little nearer. (Until
//! 24.12. the greeter went as soon as the password was right, and the bare
//! background stood for half a second.) Unlocking, the lock screen's cover
//! passes the person as it goes, the desktop is there already. Nothing is
//! drawn anew for it: surfaces scale and fade as a dialog's do (`Pose`),
//! the background is read from a smaller part of itself.

use super::*;

/// How much larger the cover is while it is not there, and the panels
/// before they land.
const COVER_NEAR: f64 = 0.15;
const PANELS_NEAR: f64 = 0.08;
/// How much nearer the background is behind the cover.
const BACKGROUND_NEAR: f64 = 0.06;
const COMES: Spring = Spring::new(0.7, 0.0);
const GOES: Spring = Spring::new(0.45, 0.0);
const SETTLES: Spring = Spring::new(1.2, 0.0);
const ARRIVES: Spring = Spring::new(0.6, 0.0);

/// The greeter's cover.
pub(super) struct Cover {
    surface: WlSurface,
    /// Whether it comes or goes.
    here: bool,
    started: bool,
    /// How far it is there, and how near the background is.
    shown: Motion,
    near: Motion,
    moving: bool,
}

/// The desktop's panels land about the screen's centre.
pub(super) struct Arrival {
    about: Point<f64, Physical>,
    landed: Motion,
    /// How near the background still is, which the greeter left near.
    near: Motion,
    /// Waits for the session's first frame to show (`first_shown`).
    held: bool,
    started: bool,
    /// What appears on its own while they land: it stays in its place.
    stays: Vec<WlSurface>,
    asked: Instant,
}

/// What opens this soon after an unlock belongs to the desktop that arrives:
/// the list of notifications a person unlocked for (some 7 ms on hardware).
const WITH_THE_DESKTOP: Duration = Duration::from_millis(100);

impl Animations {
    /// The cover on `surface` comes, or goes, from its next frame.
    pub fn cover(&mut self, surface: &WlSurface, here: bool) {
        if self.cover.as_ref().is_none_or(|c| c.surface != *surface) {
            self.cover = Some(Cover {
                surface: surface.clone(),
                here: false,
                started: true,
                shown: Motion::new(0.0, UNSEEN),
                near: Motion::new(0.0, UNSEEN),
                moving: false,
            });
        }
        if let Some(cover) = self.cover.as_mut().filter(|c| c.here != here) {
            info!("animation: cover {}", if here { "comes" } else { "goes" });
            cover.here = here;
            cover.started = false;
            cover.moving = true;
        }
        if self.cover_hurries && here {
            self.finish_cover();
        }
    }

    /// The desktop's panels land about `about`, the screen's centre, from
    /// the next frame.
    pub fn arrive(&mut self, about: Point<f64, Physical>) {
        self.arrival = Some(Arrival {
            about,
            landed: Motion::new(0.0, UNSEEN),
            near: Motion::new(0.0, UNSEEN),
            held: false,
            started: false,
            stays: self.dialogs.iter().map(|d| d.surface.clone()).collect(),
            asked: Instant::now(),
        });
    }

    /// Whether a popup that opens now lands with the panels, one of them.
    /// Growing out of its button instead (0.5.168, 0.5.169), it was there
    /// before the bar it hangs from.
    pub(super) fn lands_with_the_desktop(&self) -> bool {
        self.arrival
            .as_ref()
            .is_some_and(|a| !a.started || a.asked.elapsed() < WITH_THE_DESKTOP)
    }

    /// `surface` appears on its own: should the panels land meanwhile, it
    /// does not land with them. Until 0.5.168 it did, from the moment it had
    /// appeared: the list of notifications that an unlock opened stood in its
    /// place, then jumped some 20 pixels and crept back.
    pub(super) fn stays_put(&mut self, surface: &WlSurface) {
        if let Some(arrival) = &mut self.arrival {
            arrival.stays.push(surface.clone());
        }
    }

    /// As `arrive`, after the greeter: the background settles, too, and all
    /// of it waits for `first_shown`.
    pub fn arrive_after_greeter(&mut self, about: Point<f64, Physical>) {
        self.arrive(about);
        if let Some(arrival) = &mut self.arrival {
            arrival.near = Motion::new(1.0, UNSEEN);
            arrival.held = true;
        }
    }

    /// The session's first frame in front shows.
    pub fn first_shown(&mut self) {
        if let Some(arrival) = &mut self.arrival {
            arrival.held = false;
        }
    }

    /// The size of the greeter's last picture `at`, to lie on the background
    /// that settles below it.
    pub fn standing(&mut self, at: Duration) -> f64 {
        match &mut self.arrival {
            Some(a) if a.held || a.near.moving() => {
                (1.0 + BACKGROUND_NEAR * a.near.at(at)) / (1.0 + BACKGROUND_NEAR)
            }
            _ => 1.0,
        }
    }

    /// How much larger than itself the background shows `at`, and how far
    /// the cover is there, whose shade lies on it. The greeter's leaves with
    /// the background: its picture (`standing`) has it, and without it on
    /// the background its edges would show as it settles.
    pub fn background(&mut self, at: Duration) -> (f64, f32) {
        let settles = self.arrival.as_mut().map_or(0.0, |a| a.near.at(at));
        let (near, shown) = self.cover.as_mut().map_or((0.0, 0.0), |c| {
            (c.near.at(at), c.shown.at(at).clamp(0.0, 1.0))
        });
        let near = near.max(settles).max(0.0);
        let shaded = shown.max(settles.clamp(0.0, 1.0));
        (1.0 + BACKGROUND_NEAR * near, shaded as f32)
    }

    /// Whether the cover on `surface` goes and shows no more: it is drawn no
    /// further, though the background still settles, for a second.
    pub fn cover_gone(&mut self, surface: &WlSurface, at: Duration) -> bool {
        self.cover
            .as_mut()
            .filter(|c| c.surface == *surface && !c.here && c.started)
            .is_some_and(|c| c.shown.at(at) < 0.002)
    }

    pub(super) fn cover_pose(
        &mut self,
        surface: &WlSurface,
        place: Rectangle<i32, Logical>,
        at: Duration,
    ) -> Pose {
        if let Some(cover) = self.cover.as_mut().filter(|c| c.surface == *surface) {
            let shown = cover.shown.at(at).clamp(0.0, 1.0);
            return Pose {
                scale: 1.0 + COVER_NEAR * (1.0 - shown),
                about: centre(place, self.scale),
                opacity: shown as f32,
                shift: 0,
                down: 0,
            };
        }
        match &mut self.arrival {
            Some(arrival) if !arrival.stays.contains(surface) => Pose {
                scale: 1.0 + PANELS_NEAR * (1.0 - arrival.landed.at(at)),
                about: arrival.about,
                ..Pose::still()
            },
            _ => Pose::still(),
        }
    }

    pub(super) fn start_cover(&mut self, from: Duration) {
        let (comes, goes, settles, arrives) = (
            self.spring(COMES),
            self.spring(GOES),
            self.spring(SETTLES),
            self.spring(ARRIVES),
        );
        if let Some(cover) = self.cover.as_mut().filter(|c| !c.started) {
            cover.started = true;
            let (to, spring) = if cover.here {
                (1.0, comes)
            } else {
                (0.0, goes)
            };
            cover.shown.to(to, spring, from);
            // The desktop settles it, or a cover that comes again finds it.
            let near = if crate::login::greeter() { 1.0 } else { to };
            cover.near.to(near, settles, from);
        }
        if let Some(arrival) = self.arrival.as_mut().filter(|a| !a.started && !a.held) {
            arrival.started = true;
            arrival.landed.to(1.0, arrives, from);
            arrival.near.to(0.0, settles, from);
        }
    }

    /// Says in the journal what has come to rest; whether the panels landed.
    pub(super) fn end_cover(&mut self, at: Duration) -> bool {
        if let Some(cover) = self.cover.as_mut().filter(|c| c.started && c.moving) {
            cover.shown.at(at);
            cover.near.at(at);
            if !cover.shown.moving() && !cover.near.moving() {
                cover.say();
            }
        }
        let landed = self.arrival.as_mut().is_some_and(|a| {
            a.landed.at(at);
            a.near.at(at);
            a.started && !a.landed.moving() && !a.near.moving()
        });
        if landed {
            info!("animation: desktop arrived");
            self.arrival = None;
        }
        landed
    }

    /// Without a screen: at rest at once.
    pub(super) fn finish_cover(&mut self) {
        if let Some(cover) = self.cover.as_mut().filter(|c| c.moving) {
            let to = if cover.here { 1.0 } else { 0.0 };
            cover.started = true;
            cover.shown.jump(to);
            cover
                .near
                .jump(if crate::login::greeter() { 1.0 } else { to });
            cover.say();
        }
        self.arrival = None;
    }

    /// The cover, or one that comes, is there without arriving: `before` sleep.
    pub fn cover_at_once(&mut self, before: bool) {
        self.cover_hurries = before;
        if before {
            self.finish_cover();
        }
    }

    pub fn cover_moves(&self) -> bool {
        self.cover.as_ref().is_some_and(|c| c.moving) || self.arrival.is_some()
    }
}

impl Cover {
    fn say(&mut self) {
        self.moving = false;
        info!(
            "animation: cover {}",
            if self.here { "came" } else { "went" }
        );
    }
}
