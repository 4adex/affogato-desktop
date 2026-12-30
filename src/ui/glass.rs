//! The frosted sidebar. GNOME gives apps no way to blur what is behind their window, so this
//! blurs the desktop wallpaper and lines it up with the window's place on the screen.
use super::*;
use image::{Frame, RgbaImage, imageops};
use std::{path::PathBuf, process::Command, sync::Arc};

/// Wide enough for soft color, small enough to redo on every theme change.
const WIDTH: u32 = 480;
const BLUR: f32 = 16.;
/// How far the wallpaper may push the sidebar lighter or darker than the theme.
const LIGHT_RANGE: f32 = 0.26;
/// Color strength on light and dark themes; the same color looks stronger on dark.
const VIBRANCY: (f32, f32) = (1.2, 0.65);
/// How much of the theme's own color lies over the wallpaper.
const TINT: f32 = 0.5;

#[derive(Default)]
pub(super) struct Glass {
    path: Option<PathBuf>,
    blurred: Option<RgbaImage>,
    image: Option<Arc<RenderImage>>,
}

fn gsetting(schema: &str, key: &str) -> Option<String> {
    let out = Command::new("gsettings")
        .args(["get", schema, key])
        .output()
        .ok()?;
    let value = String::from_utf8(out.stdout).ok()?;
    Some(value.trim().trim_matches('\'').to_owned())
}

fn wallpaper() -> Option<PathBuf> {
    const BACKGROUND: &str = "org.gnome.desktop.background";
    if gsetting(BACKGROUND, "picture-options")? == "none" {
        return None;
    }
    let dark = gsetting("org.gnome.desktop.interface", "color-scheme")
        .is_some_and(|scheme| scheme == "prefer-dark");
    let uri = dark
        .then(|| gsetting(BACKGROUND, "picture-uri-dark"))
        .flatten()
        .filter(|uri| !uri.is_empty())
        .or_else(|| gsetting(BACKGROUND, "picture-uri"))?;
    Some(file_path(&uri)?.into())
}

/// The path in a `file://` address, with `%20` and the like decoded.
fn file_path(uri: &str) -> Option<String> {
    let mut rest = uri.strip_prefix("file://")?.bytes();
    let mut path = vec![];
    while let Some(byte) = rest.next() {
        path.push(if byte == b'%' {
            let hex = [rest.next()?, rest.next()?];
            u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?
        } else {
            byte
        });
    }
    String::from_utf8(path).ok()
}

fn blur(path: &PathBuf, aspect: f32) -> Option<RgbaImage> {
    let picture = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    let height = (WIDTH as f32 * aspect).round().max(1.) as u32;
    let small = picture.resize_to_fill(WIDTH, height, imageops::FilterType::Triangle);
    Some(imageops::fast_blur(&small.to_rgba8(), BLUR))
}

fn luma([r, g, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Keeps the wallpaper's hues but pulls its lightness close to the theme's, so labels stay
/// readable over any picture. The result is in the BGRA order GPUI draws.
fn tone(blurred: &RgbaImage, theme: [f32; 3]) -> RgbaImage {
    let base = luma(theme);
    let vibrancy = if base > 0.5 { VIBRANCY.0 } else { VIBRANCY.1 };
    let mut out = blurred.clone();
    for pixel in out.pixels_mut() {
        let rgb = [0, 1, 2].map(|i| pixel[i] as f32 / 255.);
        let light = luma(rgb);
        let target = base + (light - 0.5) * LIGHT_RANGE;
        let [r, g, b] =
            rgb.map(|c| ((target + (c - light) * vibrancy).clamp(0., 1.) * 255.).round() as u8);
        pixel.0 = [b, g, r, 255];
    }
    out
}

impl Glass {
    fn paint(&mut self, t: Theme) -> Option<Arc<RenderImage>> {
        let canvas = Rgba::from(t.canvas);
        let image = self.blurred.as_ref().map(|blurred| {
            let toned = tone(blurred, [canvas.r, canvas.g, canvas.b]);
            Arc::new(RenderImage::new(vec![Frame::new(toned)]))
        });
        std::mem::replace(&mut self.image, image)
    }
}

impl AppView {
    /// Reads the wallpaper again if it changed. The slow part runs off the main thread.
    pub(super) fn refresh_glass(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.glass.path.clone();
        let aspect = window.display(cx).map_or(9. / 16., |d| {
            let size = d.bounds().size;
            size.height / size.width
        });
        cx.spawn_in(window, async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move {
                    let path = wallpaper();
                    (path != known).then(|| {
                        let blurred = path.as_ref().and_then(|p| blur(p, aspect));
                        (path, blurred)
                    })
                })
                .await;
            let Some((path, blurred)) = found else {
                return;
            };
            this.update_in(cx, |view, window, cx| {
                view.glass.path = path;
                view.glass.blurred = blurred;
                view.retone_glass(window, cx);
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn retone_glass(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(old) = self.glass.paint(Theme::get(cx)) {
            window.drop_image(old).ok();
        }
        cx.notify();
    }

    /// The panel's layers, to go behind its content. The parent must be `relative()`.
    pub(super) fn glass_layers(&self, radius: Pixels, t: Theme) -> Div {
        let layer = || div().absolute().inset_0().rounded(radius);
        let sheen = if t.dark { 0.05 } else { 0.35 };
        let picture = self.glass.image.clone().map(|picture| {
            canvas(
                |_, _, _| {},
                move |bounds, _, window, cx| {
                    let Some(display) = window.display(cx) else {
                        return;
                    };
                    let screen = display.bounds();
                    let place = Bounds::new(screen.origin - window.bounds().origin, screen.size);
                    // Off the screen's edge there is no wallpaper; keep to the nearest part.
                    let place = cover(place, bounds);
                    window
                        .paint_image(
                            bounds,
                            place,
                            Corners::all(radius),
                            picture.clone(),
                            0,
                            false,
                        )
                        .ok();
                },
            )
            .absolute()
            .inset_0()
        });
        let tint = if picture.is_some() { TINT } else { 1. };
        layer()
            .shadow(vec![
                BoxShadow::new(
                    px(0.),
                    px(1.),
                    black().opacity(if t.dark { 0.3 } else { 0.06 }),
                )
                .blur_radius(px(3.)),
                BoxShadow::new(
                    px(0.),
                    px(6.),
                    black().opacity(if t.dark { 0.3 } else { 0.08 }),
                )
                .blur_radius(px(20.))
                .spread_radius(px(-4.)),
            ])
            .children(picture)
            .child(layer().bg(t.canvas.opacity(tint)))
            .child(
                layer()
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(white().opacity(sheen), 0.),
                        linear_color_stop(white().opacity(0.), 0.4),
                    ))
                    .border_1()
                    .border_color(if t.dark {
                        white().opacity(0.1)
                    } else {
                        black().opacity(0.08)
                    }),
            )
    }
}

/// Slides `place` so it covers `target`, when it is big enough to.
fn cover(mut place: Bounds<Pixels>, target: Bounds<Pixels>) -> Bounds<Pixels> {
    place.size = place.size.max(&target.size);
    let lowest = target.bottom_right() - point(place.size.width, place.size.height);
    place.origin = place.origin.max(&lowest).min(&target.origin);
    place
}

#[cfg(test)]
mod tests {
    use super::{Hsla, Rgba, RgbaImage, TINT, Theme, ThemeId, file_path, luma, tone};

    #[test]
    fn wallpaper_addresses_are_decoded() {
        assert_eq!(
            file_path("file:///home/me/My%20Pictures/a.png").as_deref(),
            Some("/home/me/My Pictures/a.png")
        );
        assert_eq!(file_path("https://example.com/a.png"), None);
        assert_eq!(file_path("file:///bad%2"), None);
    }

    /// WCAG contrast of sidebar labels over the lightest and darkest possible wallpapers.
    #[test]
    fn labels_stay_readable_on_any_wallpaper() {
        let linear = |c: f32| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let relative = |c: [f32; 3]| luma(c.map(linear));
        for id in ThemeId::ALL {
            for dark in [false, true] {
                let t = Theme::from(id.tokens(dark));
                let rgb = |c: Hsla| {
                    let c = Rgba::from(c);
                    [c.r, c.g, c.b]
                };
                let canvas = rgb(t.canvas);
                for wallpaper in [
                    [0, 0, 0],
                    [255, 255, 255],
                    [255, 0, 0],
                    [0, 0, 255],
                    [0, 255, 0],
                ] {
                    let [r, g, b] = wallpaper;
                    let toned = tone(
                        &RgbaImage::from_pixel(1, 1, image::Rgba([r, g, b, 255])),
                        canvas,
                    );
                    let [b, g, r, _] = toned.get_pixel(0, 0).0;
                    let glass = [r, g, b].map(|c| c as f32 / 255.);
                    let back: [f32; 3] =
                        std::array::from_fn(|i| canvas[i] * TINT + glass[i] * (1. - TINT));
                    let (a, b) = (relative(back), relative(rgb(t.ink_2)));
                    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    assert!(
                        ratio >= 4.5,
                        "{} dark={dark} {wallpaper:?}: {ratio:.2}",
                        id.name()
                    );
                }
            }
        }
    }
}
