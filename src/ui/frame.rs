//! The window's own frame: rounded corners, shadow, resizable edges and window buttons,
//! in place of the system title bar.
use super::*;

/// Room around the window for its shadow, which is also where it can be resized from.
const EDGE: Pixels = px(12.);
const ROUNDING: Pixels = px(14.);

fn resize_edge(at: Point<Pixels>, size: Size<Pixels>, tiling: Tiling) -> Option<ResizeEdge> {
    // Corners reach a little further along the edge, so they are easier to catch.
    let corner = EDGE * 2.;
    let left = at.x < EDGE && !tiling.left;
    let right = at.x > size.width - EDGE && !tiling.right;
    let top = at.y < EDGE && !tiling.top;
    let bottom = at.y > size.height - EDGE && !tiling.bottom;
    if !(left || right || top || bottom) {
        return None;
    }
    let near_left = at.x < corner && !tiling.left;
    let near_right = at.x > size.width - corner && !tiling.right;
    let near_top = at.y < corner && !tiling.top;
    let near_bottom = at.y > size.height - corner && !tiling.bottom;
    Some(match (near_left, near_right, near_top, near_bottom) {
        (true, _, true, _) => ResizeEdge::TopLeft,
        (_, true, true, _) => ResizeEdge::TopRight,
        (true, _, _, true) => ResizeEdge::BottomLeft,
        (_, true, _, true) => ResizeEdge::BottomRight,
        _ if left => ResizeEdge::Left,
        _ if right => ResizeEdge::Right,
        _ if top => ResizeEdge::Top,
        _ => ResizeEdge::Bottom,
    })
}

fn edge_cursor(edge: ResizeEdge) -> CursorStyle {
    match edge {
        ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
        ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
        ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
        ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
    }
}

/// How rounded the app's own corners are right now, for panels that reach into them.
pub(super) fn rounding(window: &Window) -> Pixels {
    match window.window_decorations() {
        Decorations::Client { tiling } if !tiling.is_tiled() => ROUNDING - px(1.),
        _ => px(0.),
    }
}

/// The width left for the app inside its frame.
pub(super) fn inner_width(window: &Window) -> Pixels {
    let width = window.viewport_size().width;
    match window.window_decorations() {
        Decorations::Client { tiling } => {
            let sides = [tiling.left, tiling.right];
            width - EDGE * sides.iter().filter(|tiled| !**tiled).count()
        }
        Decorations::Server => width,
    }
}

/// Puts the app inside its own frame, or straight in the window when the system draws one.
pub(super) fn frame(app: Div, t: Theme, window: &mut Window) -> Div {
    let Decorations::Client { tiling } = window.window_decorations() else {
        window.set_client_inset(px(0.));
        return div().size_full().child(app);
    };
    window.set_client_inset(EDGE);
    let edges = canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, _| {
            if let Some(edge) = resize_edge(window.mouse_position(), bounds.size, tiling) {
                window.set_cursor_style(edge_cursor(edge), &hitbox);
            }
        },
    )
    .absolute()
    .inset_0();
    div()
        .size_full()
        .relative()
        .bg(transparent_black())
        .when(!tiling.top, |d| d.pt(EDGE))
        .when(!tiling.bottom, |d| d.pb(EDGE))
        .when(!tiling.left, |d| d.pl(EDGE))
        .when(!tiling.right, |d| d.pr(EDGE))
        .child(edges)
        .on_mouse_move(|_, window, _| window.refresh())
        .on_mouse_down(MouseButton::Left, move |e, window, _| {
            let size = window.viewport_size();
            if let Some(edge) = resize_edge(e.position, size, tiling) {
                window.start_window_resize(edge);
            }
        })
        .child(
            app.cursor(CursorStyle::Arrow)
                .on_mouse_move(|_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .when(!tiling.is_tiled(), |d| {
                    d.rounded(ROUNDING)
                        .border_1()
                        .border_color(if t.dark {
                            white().opacity(0.14)
                        } else {
                            black().opacity(0.14)
                        })
                        .shadow(vec![
                            BoxShadow::new(px(0.), px(2.), black().opacity(0.3)).blur_radius(EDGE),
                        ])
                }),
        )
}

impl AppView {
    /// Lets the window be moved by this element, like a title bar.
    pub(super) fn drag_area(&self, area: Div, cx: &mut Context<Self>) -> Div {
        area.on_mouse_down(
            MouseButton::Left,
            cx.listener(|s, e: &MouseDownEvent, window, _| {
                s.dragging = e.click_count == 1;
                if e.click_count == 2 {
                    window.zoom_window();
                }
            }),
        )
        // Moving starts with the first movement, so a double-click still gets through.
        .on_mouse_move(cx.listener(|s, _, window, _| {
            if std::mem::take(&mut s.dragging) {
                window.start_window_move();
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|s, _, _, _| s.dragging = false),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|s, _, _, _| s.dragging = false),
        )
        .on_mouse_down(MouseButton::Right, |e, window, _| {
            window.show_window_menu(e.position)
        })
    }

    /// Window buttons for one side, in the order the system is set to use.
    pub(super) fn window_buttons(
        &self,
        left: bool,
        t: Theme,
        window: &Window,
        cx: &gpui::App,
    ) -> Option<Div> {
        if matches!(window.window_decorations(), Decorations::Server) {
            return None;
        }
        let layout = cx
            .button_layout()
            .unwrap_or_else(WindowButtonLayout::linux_default);
        let side = if left { layout.left } else { layout.right };
        let ink = if window.is_window_active() {
            t.ink_2
        } else {
            t.ink_4
        };
        let buttons: Vec<_> = side
            .into_iter()
            .flatten()
            .map(|button| {
                let (icon_name, label) = match button {
                    WindowButton::Minimize => ("minus", "Minimize"),
                    WindowButton::Maximize if window.is_maximized() => ("copy", "Restore"),
                    WindowButton::Maximize => ("square", "Maximize"),
                    WindowButton::Close => ("x", "Close"),
                };
                let size = if button == WindowButton::Maximize {
                    12.
                } else {
                    15.
                };
                let hover = if button == WindowButton::Close {
                    t.late.opacity(0.18)
                } else {
                    t.press
                };
                div()
                    .id(button.id())
                    .role(gpui::Role::Button)
                    .aria_label(label)
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(dp(28.))
                    .rounded(RADIUS_S)
                    .hover(move |s| s.bg(hover))
                    .child(icon(icon_name, size, ink))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, window, _| match button {
                        WindowButton::Minimize => window.minimize_window(),
                        WindowButton::Maximize => window.zoom_window(),
                        WindowButton::Close => window.remove_window(),
                    })
            })
            .collect();
        (!buttons.is_empty()).then(|| div().flex().flex_none().gap(dp(4.)).children(buttons))
    }
}
