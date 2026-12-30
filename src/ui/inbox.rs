//! Suggestions waiting for a yes or no. For now these are pages that look like the same
//! thing; suggestions from email come with Gmail.
use super::*;
use affogato_gpui::{context::Kind as EntityKind, store::Merge};

impl AppView {
    pub(super) fn inbox(&self, cx: &mut Context<Self>) -> Div {
        let t = Theme::get(cx);
        let head = page_head().child(
            div()
                .flex_1()
                .min_w_0()
                .child(page_title("inbox", "Inbox", t))
                .child(
                    page_sub(
                        "Suggestions wait here. Nothing changes until you say yes. Email isn't connected in the desktop app yet.",
                        t,
                    )
                    .mt(dp(6.)),
                ),
        );
        let merges: Vec<_> = self
            .data
            .merges
            .iter()
            .map(|m| self.merge_row(m, t, cx))
            .collect();
        if merges.is_empty() {
            return page().child(head).child(empty_state(
                "art-inbox",
                "Nothing to sort",
                "When two pages in Context look like the same thing, Affogato asks here.",
                t,
            ));
        }
        page()
            .child(head)
            .child(
                section_title("For your context", t).child(
                    div()
                        .font_weight(FontWeight::NORMAL)
                        .text_color(t.ink_3)
                        .child("Dates, threads, and people Affogato picked up"),
                ),
            )
            .children(merges)
    }

    fn merge_row(&self, m: &Merge, t: Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let (accept, reject) = (m.clone(), m.id.clone());
        let what = match m.kind {
            EntityKind::Person => "person",
            EntityKind::Thread => "thing",
        };
        let muted = |text: &'static str| {
            div()
                .font_weight(FontWeight::NORMAL)
                .text_color(t.ink_3)
                .child(text)
        };
        div()
            .id(SharedString::from(m.id.clone()))
            .pt(dp(18.))
            .pb(dp(20.))
            .border_b_1()
            .border_color(t.line)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(dp(7.))
                    .text_size(dp(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.ink_2)
                    .child(icon("git-merge", 14., t.ink_3))
                    .child(format!("Looks like the same {what}")),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(dp(6.))
                    .mt(dp(8.))
                    .text_size(dp(15.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(m.drop_title.clone())
                    .child(muted("and"))
                    .child(m.keep_title.clone()),
            )
            .child(
                div()
                    .mt(dp(6.))
                    .text_size(dp(13.5))
                    .text_color(t.ink_2)
                    .child(m.why.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(dp(6.))
                    .mt(dp(12.))
                    .child(
                        button(
                            "merge",
                            None,
                            format!("Merge into {}", m.keep_title),
                            Kind::Primary,
                            t,
                        )
                        .on_click(cx.listener(move |s, _, _, cx| {
                            let result = s.store.accept_merge(&accept);
                            // A page that has gone also settles the suggestion.
                            let merged = s.applied(result, cx);
                            s.reload(cx);
                            if merged {
                                s.toast(format!("Merged into {}", accept.keep_title), None, cx);
                            }
                        })),
                    )
                    .child(
                        button("keep", None, "Keep separate", Kind::Ghost, t).on_click(
                            cx.listener(move |s, _, _, cx| {
                                let result = s.store.reject_merge(&reject);
                                s.applied(result, cx);
                            }),
                        ),
                    ),
            )
    }
}
