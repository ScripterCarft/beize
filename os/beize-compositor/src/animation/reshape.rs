//! Snapping, maximizing and back: the frame springs from the old
//! rectangle to the new, its shadow cast by it as it moves. The window
//! shows at its new size from the commit that has it, cut to the frame
//! (`cropped`), its edges drawn on where the frame reaches past it
//! (`extended`): nothing is stretched, a title bar keeps its size.

use super::*;

impl Reshape {
    /// The frame as shown at `at`.
    pub(super) fn shown(&mut self, at: Duration) -> Option<Rectangle<i32, Physical>> {
        let edges = self.edges.as_mut()?;
        let [left, top, right, bottom] = [0, 1, 2, 3].map(|i| edges[i].at(at).round() as i32);
        Some(Rectangle::new(
            (left, top).into(),
            ((right - left).max(1), (bottom - top).max(1)).into(),
        ))
    }

    /// Drawn as a reshape: from the commit in its new place until the
    /// frame rests and no new size is awaited.
    pub(super) fn shows(&self) -> bool {
        self.edges.is_some()
    }

    /// Asks for frames: while an edge moves. Waiting at
    /// rest for an app's answer to a new aim asks for none – a slow or
    /// hung app costs no frames.
    pub(super) fn moving(&self) -> bool {
        self.aim
            || self
                .edges
                .as_ref()
                .is_some_and(|edges| edges.iter().any(Motion::moving))
    }

    pub(super) fn done(&self) -> bool {
        self.asked.is_none()
            && !self.aim
            && self
                .edges
                .as_ref()
                .is_some_and(|edges| edges.iter().all(|e| !e.moving()))
    }
}

/// The four edges of `frame`: left, top, right, bottom.
pub(super) fn edges_of(frame: Rectangle<i32, Physical>) -> [f64; 4] {
    [
        f64::from(frame.loc.x),
        f64::from(frame.loc.y),
        f64::from(frame.loc.x + frame.size.w),
        f64::from(frame.loc.y + frame.size.h),
    ]
}

/// A picture of `place`, which lay about its frame `frame`, at its own
/// size with that frame's corner on `shown`'s, cut to `shown`: where it is
/// drawn and the part of the picture (its pixels are the screen's). None
/// where nothing of it is in `shown`.
pub(super) fn cropped(
    place: Rectangle<i32, Physical>,
    frame: Rectangle<i32, Physical>,
    shown: Rectangle<i32, Physical>,
) -> Option<(Rectangle<i32, Physical>, Rectangle<f64, Buffer>)> {
    let at = Rectangle::new(shown.loc + (place.loc - frame.loc), place.size);
    let dst = at.intersection(shown).filter(|d| !d.is_empty())?;
    let src = Rectangle::new(
        (
            f64::from(dst.loc.x - at.loc.x),
            f64::from(dst.loc.y - at.loc.y),
        )
            .into(),
        (f64::from(dst.size.w), f64::from(dst.size.h)).into(),
    );
    Some((dst, src))
}

/// Where the frame `shown` reaches past a picture of `place` placed as
/// `cropped` places it: the picture's column and row `inset` in from its
/// right and bottom edge – inside its round corners – drawn on to the
/// frame's right and bottom, and their pixel into the corner between, each
/// starting `inset` inside the picture to lie under its corners. A window's
/// bar and background go on, as a window's background shows where its
/// content has not reached yet on macOS. Each: where it is drawn and the
/// part of the picture stretched there.
pub(super) fn extended(
    place: Rectangle<i32, Physical>,
    frame: Rectangle<i32, Physical>,
    shown: Rectangle<i32, Physical>,
    inset: i32,
) -> Vec<(Rectangle<i32, Physical>, Rectangle<f64, Buffer>)> {
    let at = Rectangle::new(shown.loc + (place.loc - frame.loc), place.size);
    let (right, bottom) = (at.loc.x + at.size.w, at.loc.y + at.size.h);
    let (far_right, far_bottom) = (shown.loc.x + shown.size.w, shown.loc.y + shown.size.h);
    if at.is_empty() || (far_right <= right && far_bottom <= bottom) {
        return Vec::new();
    }
    let inset = inset.clamp(0, at.size.w.min(at.size.h) - 1);
    let (column, row) = (at.size.w - 1 - inset, at.size.h - 1 - inset);
    let (inner_right, inner_bottom) = (right - inset, bottom - inset);
    let rect = |x0: i32, y0: i32, x1: i32, y1: i32| {
        Rectangle::<i32, Physical>::new((x0, y0).into(), (x1 - x0, y1 - y0).into())
    };
    let pieces = [
        // Down the right: its column, row for row.
        (
            far_right > right,
            rect(inner_right, at.loc.y, far_right, inner_bottom),
            true,
            false,
        ),
        // Along the bottom: its row, column for column.
        (
            far_bottom > bottom,
            rect(at.loc.x, inner_bottom, inner_right, far_bottom),
            false,
            true,
        ),
        // The corner: one pixel.
        (
            true,
            rect(inner_right, inner_bottom, far_right, far_bottom),
            false,
            false,
        ),
    ];
    pieces
        .into_iter()
        .filter(|&(needed, ..)| needed)
        .filter_map(|(_, piece, rows, columns)| {
            let dst = piece.intersection(shown).filter(|d| !d.is_empty())?;
            let (x, w) = if columns {
                (f64::from(dst.loc.x - at.loc.x), f64::from(dst.size.w))
            } else {
                (f64::from(column), 1.0)
            };
            let (y, h) = if rows {
                (f64::from(dst.loc.y - at.loc.y), f64::from(dst.size.h))
            } else {
                (f64::from(row), 1.0)
            };
            Some((dst, Rectangle::new((x, y).into(), (w, h).into())))
        })
        .collect()
}

/// `place`, which lies about the frame `from`, stretched as `from` is to
/// `to`.
#[cfg(test)]
pub(super) fn stretched(
    place: Rectangle<i32, Physical>,
    from: Rectangle<i32, Physical>,
    to: Rectangle<i32, Physical>,
) -> Rectangle<i32, Physical> {
    let sx = f64::from(to.size.w) / f64::from(from.size.w.max(1));
    let sy = f64::from(to.size.h) / f64::from(from.size.h.max(1));
    let x = |v: i32| (f64::from(to.loc.x) + f64::from(v - from.loc.x) * sx).round() as i32;
    let y = |v: i32| (f64::from(to.loc.y) + f64::from(v - from.loc.y) * sy).round() as i32;
    let (left, top) = (x(place.loc.x), y(place.loc.y));
    let (right, bottom) = (x(place.loc.x + place.size.w), y(place.loc.y + place.size.h));
    Rectangle::new((left, top).into(), (right - left, bottom - top).into())
}

impl Animations {
    /// `window` of `app` was asked for a new size, snapped, maximized or
    /// back (`asked`), its frame at `frame`. Moving already, it goes on
    /// from where its frame is.
    pub fn reshape(
        &mut self,
        window: &Window,
        app: String,
        frame: Rectangle<i32, Physical>,
        asked: Serial,
    ) {
        if let Some(reshape) = self.reshapes.iter_mut().find(|r| r.window == *window) {
            reshape.old_frame = frame;
            reshape.asked = Some(asked);
            return;
        }
        self.reshapes.push(Reshape {
            window: window.clone(),
            app,
            old_frame: frame,
            asked: Some(asked),
            edges: None,
            frame,
            aim: false,
            live: Picture::new(),
            edge_ids: [Id::new(), Id::new(), Id::new()],
        });
    }

    /// Whether `window` waits for its new place or moves to it.
    pub fn reshaping(&self, window: &Window) -> bool {
        self.reshapes.iter().any(|r| r.window == *window)
    }

    /// `window` committed, its frame now at `frame`, with the configure
    /// `acked` acknowledged: the commit with its new size moves the frame
    /// there from where it was; a frame moving goes on to where the model
    /// has it. An answer in the old place is no move.
    pub fn placed(
        &mut self,
        window: &Window,
        frame: Rectangle<i32, Physical>,
        acked: Option<Serial>,
    ) {
        let Some(i) = self.reshapes.iter().position(|r| r.window == *window) else {
            return;
        };
        let reshape = &mut self.reshapes[i];
        if let Some(asked) = reshape.asked {
            if !acked.is_some_and(|acked| acked.is_no_older_than(&asked)) {
                return;
            }
            reshape.asked = None;
            if reshape.edges.is_none() && frame == reshape.old_frame {
                self.reshapes.remove(i);
                return;
            }
            info!("animation: {} moves", reshape.app);
            if reshape.edges.is_none() {
                reshape.edges =
                    Some(edges_of(reshape.old_frame).map(|e| Motion::new(e, EDGE_UNSEEN)));
            }
            // Its first commit in the new place aims the frame there.
            reshape.frame = frame;
            reshape.aim = true;
            return;
        }
        if reshape.edges.is_some() && frame != reshape.frame {
            reshape.frame = frame;
            reshape.aim = true;
        }
    }

    /// `window` shows in its model's place at once: taken by the pointer,
    /// or gone.
    pub fn stop_reshape(&mut self, window: &Window) {
        self.reshapes.retain(|r| {
            let stops = r.window == *window;
            if stops && r.shows() {
                info!("animation: {} stopped moving", r.app);
            }
            !stops
        });
    }
}
