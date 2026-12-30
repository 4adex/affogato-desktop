// Text input adapted from GPUI 0.3.0 examples/input.rs. Copyright Zed Industries.
// Original licensed under Apache-2.0; see licenses/GPUI-APACHE.txt.
use std::ops::Range;

use crate::ui::Theme;
use gpui::{
    App, AvailableSpace, Bounds, ClipboardItem, Context, CursorStyle, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, FocusHandle, Focusable, GlobalElementId,
    KeyBinding, KeyDownEvent, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PaintQuad, Pixels, Point, ScrollEvent, SharedString, Size, Style, TextRun, TextStyle,
    UTF16Selection, UnderlineStyle, Window, WrappedLine, actions, div, fill, point, prelude::*, px,
    relative, size,
};
use unicode_segmentation::*;

actions!(
    text_input,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        ShowCharacterPalette,
        Paste,
        Cut,
        Copy,
    ]
);

/// How an input lays out its text, and what Enter does in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// One line that scrolls sideways.
    Line,
    /// Wraps, but holds no line breaks.
    Wrap,
    /// Grows with its text up to a height, then scrolls. Shift+Enter breaks a line and
    /// Enter is left to the form.
    Note { max_rows: usize },
    /// A text area. Enter breaks a line and Ctrl+Enter is left to the form.
    Area { min_rows: usize },
}

/// The text as last drawn, kept to answer where things are.
struct Laid {
    /// What was drawn: the content, or a dot per character for secrets.
    text: SharedString,
    lines: Vec<WrappedLine>,
    line_height: Pixels,
    width: Pixels,
}

impl Laid {
    fn rows(line: &WrappedLine) -> usize {
        line.wrap_boundaries().len() + 1
    }
    fn height(&self) -> Pixels {
        self.line_height * self.lines.iter().map(Self::rows).sum::<usize>()
    }

    /// Where the caret goes for a byte of the drawn text. At a soft wrap that is the
    /// start of the next row.
    fn position(&self, index: usize) -> Point<Pixels> {
        let (mut start, mut top) = (0, px(0.));
        for (i, line) in self.lines.iter().enumerate() {
            if index <= start + line.len() || i + 1 == self.lines.len() {
                let index = (index - start).min(line.len());
                let wrap = line
                    .wrap_boundaries()
                    .iter()
                    .position(|w| line.runs()[w.run_ix].glyphs[w.glyph_ix].index == index);
                let at = match wrap {
                    Some(row) => point(px(0.), self.line_height * (row + 1)),
                    None => line
                        .position_for_index(index, self.line_height)
                        .unwrap_or_default(),
                };
                return point(at.x, at.y + top);
            }
            start += line.len() + 1;
            top += self.line_height * Self::rows(line);
        }
        Point::default()
    }

    /// The byte of the drawn text closest to a point.
    fn index_at(&self, at: Point<Pixels>) -> usize {
        if at.y < px(0.) {
            return 0;
        }
        let (mut start, mut top) = (0, px(0.));
        for line in &self.lines {
            let height = self.line_height * Self::rows(line);
            if at.y < top + height {
                let inside = point(at.x, at.y - top);
                let (Ok(index) | Err(index)) =
                    line.closest_index_for_position(inside, self.line_height);
                // The end of a wrapped row is drawn at the start of the next one, so
                // stay on the row that was asked for.
                let row_bottom =
                    top + self.line_height * ((inside.y / self.line_height) as usize + 1);
                let mut index = start + index;
                if self.position(index).y >= row_bottom && index > start {
                    index = self.text[..index]
                        .grapheme_indices(true)
                        .next_back()
                        .map_or(start, |(i, _)| i);
                }
                return index;
            }
            start += line.len() + 1;
            top += height;
        }
        self.text.len()
    }

    /// The boxes that cover a stretch of text, one per row it touches.
    fn boxes(&self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        let (from, to) = (self.position(range.start), self.position(range.end));
        let mut boxes = Vec::new();
        let mut top = from.y;
        while top <= to.y {
            let left = if top == from.y { from.x } else { px(0.) };
            let right = if top == to.y {
                to.x
            } else {
                self.width.max(from.x)
            };
            boxes.push(Bounds::from_corners(
                point(left, top),
                point(right, top + self.line_height),
            ));
            top += self.line_height;
        }
        boxes
    }
}

const DOT: &str = "•";

pub struct TextInput {
    focus_handle: FocusHandle,
    pub content: SharedString,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    shape: Shape,
    /// Draws dots and never copies out, for keys and passwords.
    secret: bool,
    laid: Option<Laid>,
    /// Where the text starts, scrolling included.
    origin: Point<Pixels>,
    view: Size<Pixels>,
    scroll: Point<Pixels>,
    /// Scroll to the caret on the next draw.
    follow: bool,
    is_selecting: bool,
}

impl TextInput {
    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), window, cx);
        } else {
            self.move_to(self.selected_range.start, window, cx)
        }
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.selected_range.end), window, cx);
        } else {
            self.move_to(self.selected_range.end, window, cx)
        }
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), window, cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx)
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.row_edge(px(-1.)), window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.row_edge(Pixels::MAX), window, cx);
    }

    /// The start or end of the row the caret is on.
    fn row_edge(&self, x: Pixels) -> usize {
        let Some(laid) = self.current() else {
            return if x > px(0.) { self.content.len() } else { 0 };
        };
        let row = laid.position(self.drawn_index(self.cursor_offset())).y;
        self.content_index(laid.index_at(point(x, row + laid.line_height / 2.)))
    }

    /// Up and Down, and the Enters that break a line. These wait for the key to come
    /// back up from the focused field, so an open menu can take it first.
    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.shape == Shape::Line || self.marked_range.is_some() {
            return;
        }
        let shift = event.keystroke.modifiers.shift;
        let breaks = match self.shape {
            // Ctrl+Enter is left to the form.
            Shape::Area { .. } => !event.keystroke.modifiers.control,
            Shape::Note { .. } => shift,
            _ => false,
        };
        match event.keystroke.key.as_str() {
            "enter" if breaks => self.replace_text_in_range(None, "\n", window, cx),
            key @ ("up" | "down") => {
                let Some(laid) = self.current() else {
                    return;
                };
                let at = laid.position(self.drawn_index(self.cursor_offset()));
                let step = if key == "up" { -0.5 } else { 1.5 };
                let to = laid.index_at(point(at.x, at.y + laid.line_height * step));
                let to = self.content_index(to);
                if shift {
                    self.select_to(to, window, cx)
                } else {
                    self.move_to(to, window, cx)
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn on_scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(laid) = &self.laid else {
            return;
        };
        let most = laid.height() - self.view.height;
        if most > px(0.) {
            let by = event.delta.pixel_delta(laid.line_height).y;
            self.scroll.y = (self.scroll.y - by).clamp(px(0.), most);
            cx.stop_propagation();
            cx.notify();
        }
    }

    /// What was last drawn, unless the text has changed since.
    fn current(&self) -> Option<&Laid> {
        self.laid.as_ref().filter(|l| l.text == self.drawn())
    }

    /// The text to draw. Every byte offset maps to the content's through `drawn_index`.
    fn drawn(&self) -> SharedString {
        if self.secret {
            DOT.repeat(self.content.chars().count()).into()
        } else if self.shape == Shape::Line && self.content.contains('\n') {
            self.content.replace('\n', " ").into()
        } else {
            self.content.clone()
        }
    }
    fn drawn_index(&self, index: usize) -> usize {
        match self.secret {
            true => self.content[..index].chars().count() * DOT.len(),
            false => index,
        }
    }
    fn content_index(&self, index: usize) -> usize {
        match self.secret {
            true => self
                .content
                .char_indices()
                .nth(index / DOT.len())
                .map_or(self.content.len(), |(i, _)| i),
            // The placeholder is longer than the text it stands in for.
            false => index.min(self.content.len()),
        }
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let prev = self.previous_boundary(self.cursor_offset());
            if self.cursor_offset() == prev {
                window.play_system_bell();
                return;
            }
            self.select_to(prev, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let next = self.next_boundary(self.cursor_offset());
            if self.cursor_offset() == next {
                window.play_system_bell();
                return;
            }
            self.select_to(next, window, cx)
        }
        self.replace_text_in_range(None, "", window, cx)
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.is_selecting = true;
        window.focus(&self.focus_handle, cx);
        window.request_virtual_keyboard();

        if event.modifiers.shift {
            self.select_to(self.index_for_mouse_position(event.position), window, cx);
        } else {
            self.move_to(self.index_for_mouse_position(event.position), window, cx)
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _window: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), window, cx);
        }
    }

    fn show_character_palette(
        &mut self,
        _: &ShowCharacterPalette,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        window.show_character_palette();
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let text = text.replace("\r\n", "\n");
            let text = match self.shape {
                Shape::Line | Shape::Wrap => text.replace('\n', " "),
                Shape::Note { .. } | Shape::Area { .. } => text,
            };
            self.replace_text_in_range(None, &text, window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() && !self.secret {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }
    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() && !self.secret {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            self.replace_text_in_range(None, "", window, cx)
        }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.follow = true;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        match self.current() {
            Some(laid) => self.content_index(laid.index_at(position - self.origin)),
            None => self.cursor_offset(),
        }
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        };
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        self.follow = true;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify()
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;

        for ch in self.content.chars() {
            if utf16_count >= offset {
                break;
            }
            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }

        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;

        for ch in self.content.chars() {
            if utf8_count >= offset {
                break;
            }
            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }

        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range_utf16: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range_utf16.start)..self.offset_from_utf16(range_utf16.end)
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(idx, _)| (idx < offset).then_some(idx))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(idx, _)| (idx > offset).then_some(idx))
            .unwrap_or(self.content.len())
    }

    fn reset(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.content = "".into();
        self.selected_range = 0..0;
        self.selection_reversed = false;
        self.marked_range = None;
        self.laid = None;
        self.scroll = Point::default();
        self.is_selecting = false;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = self.range_from_utf16(&range_utf16);
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        self.selected_range = range.start + new_text.len()..range.start + new_text.len();
        self.selection_reversed = false;
        self.marked_range.take();
        self.follow = true;
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range_utf16| self.range_from_utf16(range_utf16))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());

        self.content =
            (self.content[0..range.start].to_owned() + new_text + &self.content[range.end..])
                .into();
        if !new_text.is_empty() {
            self.marked_range = Some(range.start..range.start + new_text.len());
        } else {
            self.marked_range = None;
        }
        let insertion_start_utf16 = self.offset_to_utf16(range.start);
        let inserted_length_utf16 = new_text.encode_utf16().count();
        self.selected_range = new_selected_range_utf16
            .map(|selected| {
                self.range_from_utf16(
                    &(insertion_start_utf16 + selected.start.min(inserted_length_utf16)
                        ..insertion_start_utf16 + selected.end.min(inserted_length_utf16)),
                )
            })
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());
        self.selection_reversed = false;
        self.follow = true;

        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let boxes = self.selection_bounds_for_range(range_utf16, _bounds, window, cx);
        boxes.first().copied()
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        _bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range_utf16);
        let Some(laid) = self.current() else {
            return vec![];
        };
        laid.boxes(self.drawn_index(range.start)..self.drawn_index(range.end))
            .into_iter()
            .map(|b| Bounds::new(b.origin + self.origin, b.size))
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let laid = self.current()?;
        let index = self.content_index(laid.index_at(point - self.origin));
        Some(self.offset_to_utf16(index))
    }
}

/// Shapes what an input shows: its text, or its placeholder while it is empty.
fn lay_out(
    input: &TextInput,
    style: &TextStyle,
    line_height: Pixels,
    width: Pixels,
    window: &Window,
    cx: &App,
) -> Laid {
    let drawn = input.drawn();
    let (shown, color) = if drawn.is_empty() {
        (input.placeholder.clone(), Theme::get(cx).ink_3)
    } else {
        (drawn.clone(), style.color)
    };
    let run = |len, marked: bool| TextRun {
        len,
        font: style.font(),
        color,
        background_color: None,
        underline: marked.then_some(UnderlineStyle {
            color: Some(color),
            thickness: px(1.0),
            wavy: false,
        }),
        strikethrough: None,
    };
    let runs = match input.marked_range.clone().filter(|_| !input.secret) {
        Some(marked) => vec![
            run(marked.start, false),
            run(marked.len(), true),
            run(shown.len() - marked.end, false),
        ],
        None => vec![run(shown.len(), false)],
    };
    let font_size = style.font_size.to_pixels(window.rem_size());
    let wrap = (input.shape != Shape::Line).then_some(width);
    let lines = window
        .text_system()
        .shape_text(shown, font_size, &runs, wrap, None)
        .map(|lines| lines.into_iter().collect())
        .unwrap_or_default();
    Laid {
        text: drawn,
        lines,
        line_height,
        width,
    }
}

struct TextElement {
    input: Entity<TextInput>,
}

struct Prepainted {
    laid: Laid,
    origin: Point<Pixels>,
    cursor: Option<PaintQuad>,
    selection: Vec<PaintQuad>,
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepainted;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let line_height = window.line_height();
        let (least, most) = match self.input.read(cx).shape {
            Shape::Line => {
                style.size.height = line_height.into();
                return (window.request_layout(style, [], cx), ());
            }
            Shape::Wrap => (1, usize::MAX),
            Shape::Note { max_rows } => (1, max_rows),
            Shape::Area { min_rows } => (min_rows, usize::MAX),
        };
        let (input, text_style) = (self.input.clone(), window.text_style());
        let measure = move |known: Size<Option<Pixels>>,
                            available: Size<AvailableSpace>,
                            window: &mut Window,
                            cx: &mut App| {
            let width = known.width.unwrap_or(match available.width {
                AvailableSpace::Definite(width) => width,
                AvailableSpace::MinContent => px(0.),
                AvailableSpace::MaxContent => px(400.),
            });
            let laid = lay_out(input.read(cx), &text_style, line_height, width, window, cx);
            let rows: usize = laid.lines.iter().map(Laid::rows).sum();
            size(width, line_height * rows.clamp(least, most))
        };
        (window.request_measured_layout(style, measure), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let accent = Theme::get(cx).accent;
        let (style, line_height) = (window.text_style(), window.line_height());
        let width = bounds.size.width;
        let laid = lay_out(self.input.read(cx), &style, line_height, width, window, cx);
        self.input.update(cx, |input, _| {
            let caret = laid.position(input.drawn_index(input.cursor_offset()));
            if input.shape == Shape::Line {
                input.scroll.x = (caret.x - bounds.size.width + px(12.)).max(px(0.));
            } else {
                if std::mem::take(&mut input.follow) {
                    let lowest = caret.y + line_height - bounds.size.height;
                    input.scroll.y = input.scroll.y.max(lowest).min(caret.y);
                }
                let most = (laid.height() - bounds.size.height).max(px(0.));
                input.scroll.y = input.scroll.y.clamp(px(0.), most);
            }
        });
        let input = self.input.read(cx);
        let origin = bounds.origin - input.scroll;
        let range = input.drawn_index(input.selected_range.start)
            ..input.drawn_index(input.selected_range.end);
        let (cursor, selection) = if range.is_empty() {
            let at = laid.position(range.start) + origin;
            let caret = fill(Bounds::new(at, size(px(1.5), line_height)), accent);
            (Some(caret), vec![])
        } else {
            let boxes = laid.boxes(range).into_iter();
            let boxes = boxes.map(|b| Bounds::new(b.origin + origin, b.size));
            (None, boxes.map(|b| fill(b, accent.opacity(0.28))).collect())
        };
        Prepainted {
            laid,
            origin,
            cursor,
            selection,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        for selection in prepaint.selection.drain(..) {
            window.paint_quad(selection)
        }
        let laid = std::mem::replace(
            &mut prepaint.laid,
            Laid {
                text: "".into(),
                lines: vec![],
                line_height: px(0.),
                width: px(0.),
            },
        );
        let mut at = prepaint.origin;
        for line in &laid.lines {
            let align = gpui::TextAlign::Left;
            if let Err(e) = line.paint(at, laid.line_height, align, None, window, cx) {
                log::warn!("Couldn't draw text: {e:#}");
            }
            at.y += laid.line_height * Laid::rows(line);
        }

        if focus_handle.is_focused(window)
            && let Some(cursor) = prepaint.cursor.take()
        {
            window.paint_quad(cursor);
        }

        self.input.update(cx, |input, _cx| {
            input.laid = Some(laid);
            input.origin = prepaint.origin;
            input.view = bounds.size;
        });
    }
}

impl Render for TextInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .w_full()
            .overflow_hidden()
            .key_context("TextInput")
            .track_focus(&self.focus_handle(cx))
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::show_character_palette))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_scroll(cx.listener(Self::on_scroll))
            .child(TextElement { input: cx.entity() })
    }
}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TextInput {
    pub fn new(placeholder: &str, cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle().tab_index(0).tab_stop(true),
            content: "".into(),
            placeholder: placeholder.to_owned().into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            shape: Shape::Line,
            secret: false,
            laid: None,
            origin: Point::default(),
            view: Size::default(),
            scroll: Point::default(),
            follow: false,
            is_selecting: false,
        }
    }
    pub fn shaped(mut self, shape: Shape) -> Self {
        self.shape = shape;
        self
    }
    pub fn secret(mut self) -> Self {
        self.secret = true;
        self
    }
    pub fn set_placeholder(&mut self, text: &'static str, cx: &mut Context<Self>) {
        if self.placeholder != text {
            self.placeholder = text.into();
            cx.notify();
        }
    }
    pub fn set(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.reset(window, cx);
        self.replace_text_in_range(None, text, window, cx);
    }
}
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, Some("TextInput")),
        KeyBinding::new("delete", Delete, Some("TextInput")),
        KeyBinding::new("left", Left, Some("TextInput")),
        KeyBinding::new("right", Right, Some("TextInput")),
        KeyBinding::new("shift-left", SelectLeft, Some("TextInput")),
        KeyBinding::new("shift-right", SelectRight, Some("TextInput")),
        KeyBinding::new("ctrl-a", SelectAll, Some("TextInput")),
        KeyBinding::new("ctrl-v", Paste, Some("TextInput")),
        KeyBinding::new("ctrl-c", Copy, Some("TextInput")),
        KeyBinding::new("ctrl-x", Cut, Some("TextInput")),
        KeyBinding::new("home", Home, Some("TextInput")),
        KeyBinding::new("end", End, Some("TextInput")),
    ]);
}
