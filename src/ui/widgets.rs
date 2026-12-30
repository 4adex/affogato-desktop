//! Shared pieces, sized from the source's globals.css.
use crate::input::TextInput;
use affogato_gpui::theme::{self, Oklch, ThemeId, Tokens};
use gpui::{prelude::*, *};

pub const RADIUS_S: Rems = dp(6.);
pub const RADIUS_M: Rems = dp(9.);
pub const RADIUS_L: Rems = dp(14.);

/// Text size choices, and how much they scale the app.
pub const TEXT_SIZES: [(&str, f32); 4] = [
    ("Small", 0.9),
    ("Default", 1.),
    ("Large", 1.15),
    ("Extra large", 1.3),
];

/// A length in the design's pixels. It grows with the text size setting, controls included,
/// so larger text never gets cut off.
pub const fn dp(design: f32) -> Rems {
    Rems(design / 16.)
}

pub fn color(c: Oklch) -> Hsla {
    let [r, g, b] = theme::srgb(c);
    Rgba { r, g, b, a: 1. }.into()
}

/// The active theme, resolved to paintable colors.
#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub canvas: Hsla,
    pub surface: Hsla,
    pub raised: Hsla,
    pub hover: Hsla,
    pub press: Hsla,
    pub ink: Hsla,
    pub ink_2: Hsla,
    pub ink_3: Hsla,
    pub ink_4: Hsla,
    pub line: Hsla,
    pub line_strong: Hsla,
    pub accent: Hsla,
    pub accent_ink: Hsla,
    pub accent_soft: Hsla,
    pub on_accent: Hsla,
    pub soon: Hsla,
    pub late: Hsla,
}
impl Global for Theme {}

impl From<&Tokens> for Theme {
    fn from(t: &Tokens) -> Self {
        Self {
            dark: t.dark,
            canvas: color(t.canvas),
            surface: color(t.surface),
            raised: color(t.raised),
            hover: color(t.hover),
            press: color(t.press),
            ink: color(t.ink),
            ink_2: color(t.ink_2),
            ink_3: color(t.ink_3),
            ink_4: color(t.ink_4),
            line: color(t.line),
            line_strong: color(t.line_strong),
            accent: color(t.accent),
            accent_ink: color(t.accent_ink),
            accent_soft: color(t.accent_soft),
            on_accent: color(t.on_accent),
            soon: color(t.soon),
            late: color(t.late),
        }
    }
}

impl Theme {
    pub fn get(cx: &gpui::App) -> Self {
        *cx.global::<Self>()
    }
    pub fn apply(id: ThemeId, window: &Window, cx: &mut gpui::App) {
        let system_dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        cx.set_global(Self::from(id.tokens(system_dark)));
    }
    pub fn shadow_pop(&self) -> Vec<BoxShadow> {
        let (near, far) = if self.dark { (0.3, 0.55) } else { (0.06, 0.16) };
        vec![
            BoxShadow::new(px(0.), px(1.), black().opacity(near)).blur_radius(px(2.)),
            BoxShadow::new(px(0.), px(8.), black().opacity(far))
                .blur_radius(px(24.))
                .spread_radius(px(-6.)),
        ]
    }
    pub fn focus_ring(&self) -> Vec<BoxShadow> {
        vec![BoxShadow::new(px(0.), px(0.), self.accent.opacity(0.2)).spread_radius(px(3.))]
    }
}

pub fn icon(name: &'static str, size: f32, color: Hsla) -> Svg {
    svg()
        .path(name)
        .size(dp(size))
        .flex_none()
        .text_color(color)
}

pub fn spinner(size: f32, color: Hsla) -> impl IntoElement {
    icon("loader-circle", size, color).with_animation(
        "spin",
        Animation::new(std::time::Duration::from_secs(1)).repeat(),
        |icon, x| icon.with_transformation(Transformation::rotate(percentage(x))),
    )
}

pub fn brand_mark(t: Theme) -> Div {
    div()
        .size(dp(22.))
        .rounded(dp(5.5))
        .bg(t.accent)
        .child(icon("affogato-glyph", 22., t.on_accent))
}

pub fn dot(size: f32, color: Hsla) -> Div {
    div().size(dp(size)).flex_none().rounded_full().bg(color)
}

/// Accessible, focusable base for anything clickable.
pub fn pressable(id: impl Into<ElementId>, label: SharedString, t: Theme) -> Stateful<Div> {
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label)
        .tab_index(0)
        .cursor_pointer()
        // A border, because a shadow would fill the see-through buttons.
        .focus_visible(move |s| s.border_1().border_color(t.accent))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Normal,
    Primary,
    Ghost,
}

pub fn button(
    id: impl Into<ElementId>,
    icon_name: Option<&'static str>,
    label: impl Into<SharedString>,
    kind: Kind,
    t: Theme,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    let (bg, border, ink, hover) = match kind {
        Kind::Normal => (t.raised, t.line_strong, t.ink, t.hover),
        Kind::Primary => (
            t.accent,
            t.accent,
            t.on_accent,
            t.accent.blend(black().opacity(0.12)),
        ),
        Kind::Ghost => (transparent_black(), transparent_black(), t.ink_2, t.hover),
    };
    pressable(id, label.clone(), t)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(dp(7.))
        .h(dp(32.))
        .px(dp(13.))
        .border_1()
        .border_color(border)
        .rounded(RADIUS_S)
        .bg(bg)
        .text_color(ink)
        .text_size(dp(13.5))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .hover(move |s| s.bg(hover))
        .when(kind == Kind::Primary, |d| {
            d.focus_visible(move |s| {
                s.shadow(vec![
                    BoxShadow::new(px(0.), px(0.), t.accent.opacity(0.4)).spread_radius(px(3.)),
                ])
            })
        })
        .children(icon_name.map(|name| icon(name, 15., ink)))
        .child(label)
}

pub fn icon_button(
    id: impl Into<ElementId>,
    icon_name: &'static str,
    label: impl Into<SharedString>,
    t: Theme,
) -> Stateful<Div> {
    icon_trigger(id, icon_name, label, false, t)
}

/// An icon button that opens a menu; its tooltip steps aside while the menu is open.
pub fn icon_trigger(
    id: impl Into<ElementId>,
    icon_name: &'static str,
    label: impl Into<SharedString>,
    open: bool,
    t: Theme,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    pressable(id, label.clone(), t)
        .aria_expanded(open)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(dp(28.))
        .rounded(RADIUS_S)
        .hover(move |s| s.bg(t.press))
        .when(open, |d| d.bg(t.press))
        .when(!open, |d| {
            d.tooltip(move |_, cx| cx.new(|_| Tip(label.clone())).into())
        })
        .child(icon(icon_name, 16., t.ink_3))
}

struct Tip(SharedString);
impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = Theme::get(cx);
        div()
            .px(dp(8.))
            .py(dp(4.))
            .rounded(RADIUS_S)
            .bg(t.ink)
            .text_color(t.surface)
            .font_family("Geist")
            .text_size(dp(12.))
            .child(self.0.clone())
    }
}

pub fn chip(
    id: impl Into<ElementId>,
    icon_name: &'static str,
    label: impl Into<SharedString>,
    set: bool,
    menu: bool,
    t: Theme,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    pressable(id, label.clone(), t)
        .flex()
        .flex_none()
        .items_center()
        .gap(dp(6.))
        .h(dp(26.))
        .px(dp(9.))
        .border_1()
        .border_color(t.line)
        .rounded(dp(13.))
        .bg(t.raised)
        .text_color(if set { t.ink } else { t.ink_2 })
        .text_size(dp(12.5))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .hover(move |s| s.border_color(t.line_strong).text_color(t.ink))
        .child(icon(icon_name, 13., t.ink_3))
        .child(label)
        .children(menu.then(|| icon("chevron-down", 12., t.ink_3)))
}

/// A bordered single-line field around a [`TextInput`].
pub fn field_box(input: &Entity<TextInput>, height: f32, window: &Window, cx: &gpui::App) -> Div {
    let t = Theme::get(cx);
    let focused = input.focus_handle(cx).is_focused(window);
    div()
        .flex()
        .items_center()
        .w_full()
        .h(dp(height))
        .px(dp(11.))
        .border_1()
        .border_color(if focused { t.accent } else { t.line_strong })
        .rounded(RADIUS_S)
        .bg(t.raised)
        .when(focused, |d| d.shadow(t.focus_ring()))
        .child(input.clone())
}

pub fn field(label: impl Into<SharedString>, control: impl IntoElement, t: Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(dp(6.))
        .child(
            div()
                .text_size(dp(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.ink_2)
                .child(label.into()),
        )
        .child(control)
}

pub fn segmented(t: Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .gap(dp(2.))
        .p(dp(2.))
        .rounded(RADIUS_M)
        .bg(t.press)
}

pub fn segment(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    pressed: bool,
    t: Theme,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    pressable(id, label.clone(), t)
        .aria_selected(pressed)
        .flex()
        .items_center()
        .justify_center()
        .h(dp(28.))
        .px(dp(11.))
        .rounded(dp(7.))
        .text_size(dp(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(if pressed { t.ink } else { t.ink_2 })
        .hover(move |s| s.text_color(t.ink))
        .when(pressed, |d| {
            d.bg(t.raised).shadow(vec![
                BoxShadow::new(px(0.), px(0.), t.line).spread_radius(px(1.)),
                BoxShadow::new(px(0.), px(1.), black().opacity(0.12)).blur_radius(px(2.)),
            ])
        })
        .child(label)
}

/// A text area's box, which grows with the text in it.
pub fn area_box(input: &Entity<TextInput>, window: &Window, cx: &gpui::App) -> Div {
    field_box(input, 36., window, cx)
        .h_auto()
        .items_start()
        .py(dp(8.))
}

pub fn hint_text(text: impl Into<SharedString>, t: Theme) -> Div {
    div()
        .text_size(dp(12.5))
        .text_color(t.ink_3)
        .child(text.into())
}

/// Words that act as a link.
pub fn text_link(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    t: Theme,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    pressable(id, label.clone(), t)
        .role(gpui::Role::Link)
        .text_color(t.accent_ink)
        .hover(|s| s.underline())
        .child(label)
}

/// A heading above a list on a page, with a rule under it.
pub fn section_title(title: &'static str, t: Theme) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(dp(12.))
        .mt(dp(44.))
        .mb(dp(10.))
        .pb(dp(8.))
        .border_b_1()
        .border_color(t.line)
        .text_size(dp(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.ink_2)
        .child(title)
}

/// The box of a checkbox, without its behavior.
pub fn check_mark(checked: bool, size: f32, t: Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(dp(size))
        .border(dp(1.6))
        .border_color(if checked { t.accent } else { t.ink_4 })
        .rounded(dp(size * 0.3))
        .bg(if checked { t.accent } else { t.raised })
        .children(checked.then(|| icon("check", size * 0.65, t.on_accent)))
}

/// A checkbox that marks a task done.
pub fn check_box(
    id: impl Into<ElementId>,
    label: String,
    checked: bool,
    t: Theme,
) -> Stateful<Div> {
    check_mark(checked, 20., t)
        .id(id)
        .role(gpui::Role::CheckBox)
        .aria_label(label)
        .aria_toggled(if checked {
            Toggled::True
        } else {
            Toggled::False
        })
        .tab_index(0)
        .cursor_pointer()
        .hover(|s| s.border_color(t.accent))
        .focus_visible(|s| s.border_color(t.accent).shadow(t.focus_ring()))
}

/// A person's initials on their role's color.
pub fn avatar(name: &str, size: f32, tint: Hsla, t: Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(dp(size))
        .rounded_full()
        .bg(t.raised.blend(tint.opacity(0.16)))
        .text_color(t.ink.blend(tint.opacity(0.7)))
        .text_size(dp(if size > 30. { 14. } else { 11. }))
        .font_weight(FontWeight::SEMIBOLD)
        .child(affogato_gpui::context::initials(name))
}

/// The card a menu or popover is drawn on.
pub fn menu_card(t: Theme) -> Div {
    div()
        .occlude()
        .flex()
        .flex_col()
        .min_w(dp(190.))
        .p(dp(5.))
        .border_1()
        .border_color(t.line)
        .rounded(RADIUS_M)
        .bg(t.raised)
        .shadow(t.shadow_pop())
}

pub fn menu_label(label: &'static str, t: Theme) -> Div {
    div()
        .px(dp(9.))
        .pt(dp(6.))
        .pb(dp(4.))
        .text_size(dp(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.ink_3)
        .child(label)
}

pub fn menu_item(
    id: impl Into<ElementId>,
    icon_name: Option<&'static str>,
    label: impl Into<SharedString>,
    t: Theme,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    pressable(id, label.clone(), t)
        .flex()
        .items_center()
        .gap(dp(9.))
        .h(dp(32.))
        .px(dp(9.))
        .rounded(RADIUS_S)
        .text_size(dp(13.5))
        .text_color(t.ink)
        .hover(move |s| s.bg(t.hover))
        .children(icon_name.map(|name| icon(name, 15., t.ink_3)))
        .child(div().flex_1().whitespace_nowrap().child(label))
}

/// Hangs `card` just under the element it is a child of, above everything else.
/// The parent must be `relative()`.
pub fn popover(right_aligned: bool, card: impl IntoElement) -> Div {
    let anchor = if right_aligned {
        Anchor::TopRight
    } else {
        Anchor::TopLeft
    };
    div()
        .absolute()
        .top(relative(1.))
        .mt(dp(4.))
        .map(|d| {
            if right_aligned {
                d.right_0()
            } else {
                d.left_0()
            }
        })
        .child(
            deferred(
                anchored()
                    .anchor(anchor)
                    .snap_to_window_with_margin(px(8.))
                    .child(card),
            )
            .priority(1),
        )
}

pub fn page_title(icon_name: &'static str, title: impl Into<SharedString>, t: Theme) -> Div {
    title_row(icon(icon_name, 26., t.accent), title)
}

pub fn title_row(mark: impl IntoElement, title: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(dp(11.))
        .text_size(dp(28.))
        .line_height(dp(32.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(mark)
        .child(title.into())
}

pub fn page_sub(text: impl Into<SharedString>, t: Theme) -> Div {
    div().text_color(t.ink_3).child(text.into())
}

/// Centered measure with the source's page padding.
pub fn page() -> Div {
    div()
        .flex()
        .flex_col()
        .w_full()
        .max_w(dp(720.))
        .mx_auto()
        .pt(dp(16.))
        .px(dp(40.))
        .pb(dp(120.))
}

pub fn page_head() -> Div {
    div()
        .flex()
        .items_end()
        .justify_between()
        .gap(dp(16.))
        .mb(dp(28.))
}

pub fn empty_state(art: &'static str, title: &'static str, text: &'static str, t: Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .py(dp(56.))
        .text_center()
        .child(icon(art, 72., t.ink_4))
        .child(
            div()
                .mt(dp(18.))
                .mb(dp(6.))
                .text_size(dp(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(div().max_w(dp(340.)).text_color(t.ink_3).child(text))
}
