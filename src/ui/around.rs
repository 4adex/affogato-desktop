//! "Around you" on Today: what's happening today and coming up, from context threads.
use super::*;
use affogato_gpui::context::{Around, Moment, Span, around_you};

const MAX_COMING: usize = 5;

impl AppView {
    pub(super) fn around(&self) -> Option<Around> {
        let around = around_you(&self.data.entities, Local::now().date_naive());
        let empty = around.today.is_empty() && around.upcoming.is_empty();
        (!empty).then_some(around)
    }

    /// A role's color, or a neutral one for things without a role.
    pub(super) fn role_tint(&self, id: Option<i64>, t: Theme) -> Hsla {
        self.role(id).map_or(t.ink_4, |(_, color)| color)
    }

    fn collapse_around(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        self.around_collapsed = collapsed;
        let value = if collapsed { "1" } else { "0" };
        let result = self.store.set_pref("around_collapsed", value);
        self.applied(result, cx);
    }

    /// The column to the right of the board, or its folded edge.
    pub(super) fn around_rail(&self, around: Around, t: Theme, cx: &mut Context<Self>) -> Div {
        if self.around_collapsed {
            let count = around.today.len();
            return div()
                .w(dp(52.))
                .flex()
                .flex_col()
                .items_center()
                .gap(dp(10.))
                .pt(dp(14.))
                .child(
                    icon_button("around-show", "panel-right-open", "Show Around you", t)
                        .on_click(cx.listener(|s, _, _, cx| s.collapse_around(false, cx))),
                )
                .children((count > 0).then(|| {
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .min_w(dp(20.))
                        .h(dp(20.))
                        .px(dp(6.))
                        .rounded(dp(10.))
                        .bg(t.press)
                        .text_color(t.ink_2)
                        .text_size(dp(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(count.to_string())
                }));
        }
        let today = Local::now().date_naive();
        let more = around.upcoming.len().saturating_sub(MAX_COMING);
        let group = |title: &'static str, rows: Vec<Stateful<Div>>| {
            (!rows.is_empty()).then(|| {
                div()
                    .mt(dp(18.))
                    .child(
                        div()
                            .mb(dp(6.))
                            .text_size(dp(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.ink_3)
                            .child(title),
                    )
                    .child(div().mx(dp(-8.)).children(rows))
            })
        };
        let now = around.today.iter().map(|m| {
            let label = match m.span.end {
                Some(end) if m.ongoing => format!("On now, until {}", Span::day(end).label(today)),
                _ => m.span.time.clone().unwrap_or("Today".into()),
            };
            self.around_row(m, label, t, cx)
        });
        let now = now.collect();
        let coming = around.upcoming.iter().take(MAX_COMING);
        let coming = coming
            .map(|m| self.around_row(m, m.span.label(today), t, cx))
            .collect();
        let all = if more > 0 {
            format!("+{more} more in Context")
        } else {
            "All context".into()
        };
        div()
            .w(dp(270.))
            .px(dp(20.))
            .pt(dp(16.))
            .pb(dp(40.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(dp(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.ink_2)
                            .child("Around you"),
                    )
                    .child(
                        icon_button("around-hide", "panel-right-close", "Hide", t)
                            .mr(dp(-6.))
                            .on_click(cx.listener(|s, _, _, cx| s.collapse_around(true, cx))),
                    ),
            )
            .children(group("Today", now))
            .children(group("Coming up", coming))
            .child(
                div().flex().mt(dp(16.)).child(
                    text_link("around-more", all, t)
                        .text_size(dp(13.))
                        .on_click(
                            cx.listener(|s, _, window, cx| s.go(Page::Context, None, window, cx)),
                        ),
                ),
            )
    }

    fn around_row(
        &self,
        m: &Moment,
        when: String,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let thread = m.thread.clone();
        let title = m.label.as_ref().unwrap_or(&m.thread_title).clone();
        pressable(
            SharedString::from(m.key.clone()),
            format!("{title}, {when}").into(),
            t,
        )
        .role(gpui::Role::Link)
        .px(dp(8.))
        .py(dp(7.))
        .rounded(RADIUS_S)
        .hover(|s| s.bg(t.hover))
        .child(div().text_size(dp(12.)).text_color(t.ink_3).child(when))
        .child(
            div()
                .flex()
                .items_center()
                .gap(dp(7.))
                .text_size(dp(14.))
                .font_weight(FontWeight::MEDIUM)
                .child(dot(7., self.role_tint(m.role, t)))
                .child(div().flex_1().min_w_0().child(title))
                .children((m.open_tasks > 0).then(|| {
                    div()
                        .flex_none()
                        .text_size(dp(12.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(t.ink_3)
                        .child(format!("{} open", m.open_tasks))
                })),
        )
        .children(m.label.is_some().then(|| {
            div()
                .pl(dp(14.))
                .text_size(dp(12.))
                .text_color(t.ink_3)
                .child(m.thread_title.clone())
        }))
        .on_click(cx.listener(move |s, _, window, cx| s.open_thread(&thread, window, cx)))
    }

    /// One line above the board, where there's no room for the column.
    pub(super) fn around_strip(&self, around: Around, t: Theme, cx: &mut Context<Self>) -> Div {
        let today = Local::now().date_naive();
        let moments = around.today.iter().chain(&around.upcoming).take(3);
        let moments: Vec<_> = moments
            .map(|m| {
                let thread = m.thread.clone();
                let title = m.label.as_ref().unwrap_or(&m.thread_title).clone();
                div()
                    .flex()
                    .items_center()
                    .gap(dp(6.))
                    .whitespace_nowrap()
                    .child(
                        pressable(
                            SharedString::from(format!("strip-{}", m.key)),
                            title.clone().into(),
                            t,
                        )
                        .role(gpui::Role::Link)
                        .flex()
                        .items_center()
                        .gap(dp(6.))
                        .text_color(t.ink)
                        .font_weight(FontWeight::MEDIUM)
                        .hover(|s| s.underline())
                        .child(dot(7., self.role_tint(m.role, t)))
                        .child(title)
                        .on_click(
                            cx.listener(move |s, _, window, cx| s.open_thread(&thread, window, cx)),
                        ),
                    )
                    .child(div().text_color(t.ink_3).child(m.span.label(today)))
            })
            .collect();
        div()
            .flex()
            .flex_wrap()
            .gap_x(dp(14.))
            .gap_y(dp(2.))
            .mt(dp(-12.))
            .mb(dp(18.))
            .text_size(dp(13.5))
            .children(moments)
    }
}
