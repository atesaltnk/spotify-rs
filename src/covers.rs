// Covers whose corners are cut in the picture itself. A rounded clip in the interface makes Slint
// draw the cover into a texture of its own first, and the graphics driver takes 2-3 ms to make one:
// when a row of cards came into view, the frame was late and the scrolling stuttered.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// The outline of a cover.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Cut {
    /// As it was downloaded: for covers that the interface clips on its own.
    Plain,
    Round,
    /// Rounded corners; the radius is a share of the width.
    Corner(f32),
}

impl Cut {
    /// Covers of cards are 152-196 px wide, depending on the window (on the home page 154 or 172 px):
    /// their 6 px radius is exact in between, a fraction of a pixel off at the ends.
    pub const CARD: Cut = Cut::Corner(6.0 / 168.0);
    /// Rows of the library and the queue, and the small pictures in front of titles.
    pub const ROW: Cut = Cut::Corner(4.0 / 48.0);
    /// Rows of a track list.
    pub const TRACK: Cut = Cut::Corner(4.0 / 40.0);

    /// How much of the pixel with its centre at (x, y) is inside the outline of an n px wide square.
    fn coverage(self, x: f32, y: f32, n: f32) -> f32 {
        let r = match self {
            Cut::Plain => return 1.0,
            Cut::Round => n / 2.0,
            Cut::Corner(share) => n * share,
        };
        let (dx, dy) = (r - x.min(n - x), r - y.min(n - y));
        if dx <= 0.0 || dy <= 0.0 { 1.0 } else { (r - dx.hypot(dy) + 0.5).clamp(0.0, 1.0) }
    }
}

/// A downloaded picture and the cuts of it that are on screen. Only what is shown is kept: a cut
/// leaves the colours alone, so any other one can be made from it again.
pub(crate) struct Picture {
    plain: Option<Image>,
    cuts: Vec<(Cut, Image)>,
    /// The plain picture is in use or couldn't be made again (not a square, or partly transparent).
    keep: bool,
}

impl Picture {
    pub fn new(rgba: SharedPixelBuffer<Rgba8Pixel>) -> Self {
        let keep = rgba.width() != rgba.height() || rgba.as_slice().iter().any(|p| p.a != 255);
        Picture { plain: Some(Image::from_rgba8(rgba)), cuts: Vec::new(), keep }
    }

    pub fn get(&mut self, cut: Cut) -> Image {
        if cut == Cut::Plain {
            self.keep = true;
            if self.plain.is_none() {
                self.plain = self.cuts.first().map(|(_, i)| outline(i, cut, true));
            }
            return self.plain.clone().unwrap_or_default();
        }
        if let Some((_, i)) = self.cuts.iter().find(|(c, _)| *c == cut) {
            return i.clone();
        }
        let image = match (&self.plain, self.cuts.first()) {
            (Some(p), _) => outline(p, cut, false),
            (None, Some((_, c))) => outline(c, cut, true),
            (None, None) => Image::default(),
        };
        self.cuts.push((cut, image.clone()));
        if !self.keep {
            self.plain = None;
        }
        image
    }
}

/// The middle square of the picture with the given outline. `solid`: the source is a cut picture that
/// was fully opaque before.
fn outline(source: &Image, cut: Cut, solid: bool) -> Image {
    let Some(mut px) = source.to_rgba8() else { return source.clone() };
    let (w, h) = (px.width() as usize, px.height() as usize);
    let n = w.min(h);
    if n == 0 {
        return source.clone();
    }
    if w != h {
        let (x0, y0) = ((w - n) / 2, (h - n) / 2);
        let mut square = SharedPixelBuffer::new(n as u32, n as u32);
        let rows = px.as_slice().chunks_exact(w).skip(y0);
        for (to, from) in square.make_mut_slice().chunks_exact_mut(n).zip(rows) {
            to.copy_from_slice(&from[x0..x0 + n]);
        }
        px = square;
    }
    for (i, p) in px.make_mut_slice().iter_mut().enumerate() {
        let c = cut.coverage((i % n) as f32 + 0.5, (i / n) as f32 + 0.5, n as f32);
        let a = if solid { 255 } else { p.a };
        p.a = (a as f32 * c).round() as u8;
    }
    Image::from_rgba8(px)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: u32, h: u32) -> Picture {
        let mut px = SharedPixelBuffer::new(w, h);
        for (i, p) in (0..).zip(px.make_mut_slice()) {
            *p = Rgba8Pixel { r: (i % w) as u8, g: (i / w) as u8, b: 7, a: 255 };
        }
        Picture::new(px)
    }

    fn at(i: &Image, x: usize, y: usize) -> Rgba8Pixel {
        let px = i.to_rgba8().unwrap();
        px.as_slice()[y * px.width() as usize + x]
    }

    #[test]
    fn corners_are_cut_and_edges_stay_whole() {
        let mut p = picture(200, 200);
        let card = p.get(Cut::Corner(0.05));
        assert_eq!((at(&card, 0, 0).a, at(&card, 199, 199).a), (0, 0));
        assert_eq!((at(&card, 10, 0).a, at(&card, 0, 100).a, at(&card, 100, 100).a), (255, 255, 255));
        // The radius is 10 px: on the diagonal the arc is 2.9 px away from both edges.
        assert_eq!((at(&card, 2, 2).a, at(&card, 3, 3).a), (0, 255));
        assert!((1..255).contains(&at(&card, 3, 2).a));
        let round = p.get(Cut::Round);
        assert_eq!((at(&round, 20, 20).a, at(&round, 100, 0).a, at(&round, 40, 40).a), (0, 255, 255));
    }

    #[test]
    fn the_plain_picture_comes_back() {
        let mut p = picture(64, 64);
        p.get(Cut::ROW);
        assert!(p.plain.is_none());
        let plain = p.get(Cut::Plain);
        assert_eq!(at(&plain, 0, 0), Rgba8Pixel { r: 0, g: 0, b: 7, a: 255 });
        assert_eq!(at(&plain, 63, 5), Rgba8Pixel { r: 63, g: 5, b: 7, a: 255 });
    }

    #[test]
    fn a_wide_picture_is_cut_from_its_middle() {
        let mut p = picture(120, 80);
        let round = p.get(Cut::Round);
        assert_eq!((round.size().width, round.size().height), (80, 80));
        assert_eq!(at(&round, 40, 40), Rgba8Pixel { r: 60, g: 40, b: 7, a: 255 });
        assert_eq!(p.get(Cut::Plain).size().width, 120);
    }
}
