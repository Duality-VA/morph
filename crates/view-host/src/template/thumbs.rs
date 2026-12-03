//! Image slots: a thumbnail the Shell decoded, or the entry icon (Requirement 35).
//!
//! `view-host` makes no filesystem call and decodes nothing. It asks the
//! [`ThumbLookup`](crate::template::ThumbLookup) for a handle and draws it, and
//! draws the entry icon, at the same size, while the handle is queued, failed
//! or refused.

use iced::widget::{container, image, svg};
use iced::{Alignment, Color, ContentFit, Element, Length};
use view_model::action::SessionId;
use view_model::icon::IconName;
use view_model::template::ThumbBucket;

use crate::template::RenderCtx;

/// The share of the slot the fallback icon takes.
const ICON_SHARE: f32 = 0.5;

/// The bucket the Shell decodes for a slot of `px` logical pixels.
///
/// The Shell asks for the same bucket (`crates/app/src/thumbs.rs`), so a
/// decoded handle is found under it.
#[must_use]
pub fn bucket_for(px: u16) -> ThumbBucket {
    ThumbBucket::for_slot(px, 1.0)
}

/// Draws one image slot of `px` logical pixels square.
///
/// A ready thumbnail is centred with `ContentFit::Contain`; otherwise the entry
/// icon is drawn in the same square, so the layout does not move when the
/// thumbnail arrives.
#[must_use]
pub fn image_slot<'a, M: Clone + 'a>(
    id: Option<&SessionId>,
    icon: IconName,
    px: u16,
    ctx: &RenderCtx<'a>,
    color: Color,
) -> Element<'a, M> {
    let side = f32::from(px);
    let bucket = bucket_for(px);
    let handle = id.and_then(|id| ctx.thumbs.get(id, bucket));
    let svg_handle = id.and_then(|id| ctx.thumbs.get_svg(id, bucket));
    let content: Element<'a, M> = match (svg_handle, handle) {
        // An SVG file is drawn as vector art at the slot size.
        (Some(svg_handle), _) => svg(svg_handle.clone())
            .width(Length::Fixed(side))
            .height(Length::Fixed(side))
            .into(),
        (None, Some(handle)) => image(handle.clone())
            .content_fit(ContentFit::Contain)
            .width(Length::Fixed(side))
            .height(Length::Fixed(side))
            .into(),
        (None, None) => svg(ctx.assets.icon_handle(icon))
            .width(Length::Fixed(side * ICON_SHARE))
            .height(Length::Fixed(side * ICON_SHARE))
            .style(move |_, _| iced::widget::svg::Style { color: Some(color) })
            .into(),
    };
    container(content)
        .width(Length::Fixed(side))
        .height(Length::Fixed(side))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
}
