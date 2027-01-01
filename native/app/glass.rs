//! The background, and the surfaces it shows through.
//!
//! GPUI can't blur what is already drawn. Each surface paints its own part of a copy that
//! was blurred along with the picture, in the same place as the background. What lies
//! between the two, such as the songs under a menu, therefore never shines through.
use super::*;

/// Something that covers the whole background, unless it is still fading in.
#[derive(Clone)]
struct Layer {
    picture: Picture,
    /// Distorts the picture rather than cropping it.
    stretched: bool,
    opacity: f32,
}

impl Layer {
    fn fit(&self) -> ObjectFit {
        if self.stretched {
            ObjectFit::Fill
        } else {
            ObjectFit::Cover
        }
    }
}

/// What shows through the surfaces of the frame being drawn. Nothing does while they are solid.
pub(super) struct Glass {
    /// From back to front.
    layers: Vec<Layer>,
    dim: f32,
    tint: f32,
}
impl Global for Glass {}

fn shown(cx: &App) -> Option<&Glass> {
    cx.try_global::<Glass>().filter(|glass| glass.tint < 1.)
}

/// Frees the textures of a picture that is no longer shown.
pub(super) fn release(picture: &mut Option<Picture>, cx: &mut App) {
    if let Some(Picture { image, glass }) = picture.take() {
        cx.drop_image(image, None);
        if let Some(glass) = glass {
            cx.drop_image(glass, None);
        }
    }
}

fn cover() -> Div {
    div().absolute().inset_0()
}

/// The part of a layer behind this element.
fn behind(layer: &Layer, radius: f32) -> Div {
    let (picture, fit) = (layer.picture.clone(), layer.fit());
    let paint = move |bounds: Bounds<Pixels>, (): (), w: &mut Window, _: &mut App| {
        let window = Bounds::new(Point::default(), w.viewport_size());
        let whole = fit.get_bounds(window, picture.image.size(0));
        let image = picture.glass.unwrap_or(picture.image);
        let corners = Corners::all(r(radius).to_pixels(w.rem_size()));
        // Cutting a part out of the image rounds to its pixels, which are large in a blurred
        // one. Only round corners need that. A mask doesn't shift while a panel slides.
        let (part, mask) = if radius > 0. {
            (bounds, None)
        } else {
            (whole, Some(ContentMask { bounds }))
        };
        w.with_content_mask(mask, |w| {
            let _ = w.paint_image(part, whole, corners, image, 0, false);
        });
    };
    cover()
        .opacity(layer.opacity)
        .child(canvas(|_, _, _| (), paint).size_full())
}

/// A color for something that lies on a surface and lets as much through as the surface.
pub(super) fn tinted(color: Hsla, cx: &App) -> Hsla {
    color.opacity(shown(cx).map_or(1., |glass| glass.tint))
}

/// Fills an element. Call these before adding children, which would end up underneath.
pub(super) trait Surface: Styled + ParentElement + Sized {
    fn surface(self, color: Hsla, radius: f32, cx: &App) -> Self {
        let Some(glass) = shown(cx) else {
            return self.bg(color);
        };
        let fill = |color| cover().rounded(r(radius)).bg(color);
        self.child(
            cover()
                // Children start inside the border, but the glass lies under it.
                .inset(px(-1.))
                .child(fill(theme(cx).app))
                .children(glass.layers.iter().map(|layer| behind(layer, radius)))
                .when(glass.dim > 0., |d| {
                    d.child(fill(black().opacity(glass.dim)))
                })
                .child(fill(tinted(color, cx))),
        )
    }
    /// A part of the window's frame.
    fn panel(self, cx: &App) -> Self {
        self.surface(theme(cx).panel, 0., cx)
    }
    /// Something that floats above the player.
    fn raised(self, radius: f32, cx: &App) -> Self {
        let t = theme(cx);
        self.rounded(r(radius))
            .border_1()
            .border_color(t.border)
            .surface(t.raised, radius, cx)
    }
}
impl<T: Styled + ParentElement> Surface for T {}

impl Music {
    /// What the background and the surfaces of this frame are made of.
    pub(super) fn glass(&self) -> Glass {
        let art = match &self.hero {
            Some(hero) => Layer {
                picture: hero.clone(),
                stretched: false,
                opacity: 1.,
            },
            None => Layer {
                picture: artwork::backdrop(),
                stretched: true,
                opacity: 1.,
            },
        };
        let video = self.video.clone().map(|picture| Layer {
            picture,
            stretched: false,
            opacity: self.motion.video,
        });
        Glass {
            layers: [art].into_iter().chain(video).collect(),
            dim: self.prefs.dim / 100.,
            tint: self.prefs.panel_tint(),
        }
    }
    /// The artwork and the video over it. Fills its parent.
    pub(super) fn background(&self, cx: &Cx) -> Div {
        let Glass { layers, dim, .. } = self.glass();
        cover()
            .bg(theme(cx).app)
            .children(layers.into_iter().map(|layer| {
                let fit = layer.fit();
                img(layer.picture.image)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(fit)
                    .opacity(layer.opacity)
            }))
            .when(dim > 0., |d| d.child(cover().bg(black().opacity(dim))))
    }
}
