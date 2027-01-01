//! Editable source pane: a transparent `<textarea>` layered over a
//! highlight-colored `<pre>` overlay, with a line-number gutter to the left.
//! `white-space: pre` and no wrap everywhere (`style.css`) keep line N of
//! the source mapped to row N of both the overlay and the gutter.
//!
//! The overlay and gutter never scroll themselves: `.overlay` and `.gutter`
//! are fixed-size `overflow: hidden` viewports, and `.overlay-content`/
//! `.gutter-content` -- sized to their full, unclipped content -- carry a
//! `transform: translate(...)` that `EditorMsg::Scroll` updates on every
//! native `scroll` event on the textarea. Translating the content instead
//! of scrolling the viewport (or translating the viewport itself, which
//! would drag its own clip box along with it) is what keeps the two layers
//! from visibly desyncing under fast or inertial scrolling.
//!
//! `Editor` also scrolls itself once, right after an execution stop leaves
//! `current_line` somewhere outside the textarea's visible rows -- see
//! `should_follow_current_line` and `scroll_top_to_reveal_line`.

use std::collections::BTreeSet;
use std::ops::Range;

use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement, HtmlTextAreaElement};
use yew::prelude::*;

use crate::diagnostics::ErrorLocation;
use crate::highlight;

#[derive(Properties, PartialEq)]
pub struct EditorProps {
    pub source: String,
    pub on_change: Callback<String>,
    /// Line numbers with a breakpoint set, for the gutter markers.
    pub breakpoints: BTreeSet<usize>,
    /// The line the paused machine's PC maps to, if any. `None` while
    /// running, since nothing should visibly track a moving PC mid-chunk.
    pub current_line: Option<usize>,
    /// Counts execution stops (`App::execution_stops`). `Editor` compares
    /// this against the count it last saw to decide whether to scroll
    /// `current_line` into view.
    pub execution_stops: u64,
    /// A parsed assembly-error location, if the error text carried one
    /// (`diagnostics.rs`'s `parse_error_location`). Independent of
    /// `current_line`: an error can exist whether or not the machine has
    /// ever run. The gutter and the line band read its line; the overlay's
    /// `.error-column` marker alone reads its column.
    pub error_location: Option<ErrorLocation>,
    pub on_toggle_breakpoint: Callback<usize>,
}

pub struct Editor {
    textarea_ref: NodeRef,
    overlay_content_ref: NodeRef,
    gutter_content_ref: NodeRef,
    /// The last `execution_stops` this component has seen -- seeded from
    /// the initial props at `create` (the count already on the page at
    /// mount), then updated on every subsequent props update through
    /// `changed`. The mount itself still follows nothing: `rendered`'s own
    /// `pending_scroll` starts `false`, before `changed` ever runs.
    last_execution_stops: u64,
    /// Set by `changed` when this props update should scroll the current
    /// line into view, and left set -- sticky -- until the next `rendered`
    /// consumes and clears it, so an intervening props update that itself
    /// has nothing to follow can't clear a scroll still owed.
    pending_scroll: bool,
}

pub enum EditorMsg {
    /// The textarea's value changed (typing, paste, cut, ...).
    Input,
    /// Tab was pressed: spaces, out to the next tab stop, were already
    /// spliced into the textarea's DOM value; report the new value upward.
    TabInserted,
    /// The textarea scrolled; transform the overlay and gutter content to
    /// match (see the module doc comment).
    Scroll,
}

impl Component for Editor {
    type Message = EditorMsg;
    type Properties = EditorProps;

    fn create(ctx: &Context<Self>) -> Self {
        Self {
            textarea_ref: NodeRef::default(),
            overlay_content_ref: NodeRef::default(),
            gutter_content_ref: NodeRef::default(),
            last_execution_stops: ctx.props().execution_stops,
            pending_scroll: false,
        }
    }

    fn update(&mut self, ctx: &Context<Self>, msg: Self::Message) -> bool {
        match msg {
            EditorMsg::Input | EditorMsg::TabInserted => {
                if let Some(textarea) = self.textarea_ref.cast::<HtmlTextAreaElement>() {
                    ctx.props().on_change.emit(textarea.value());
                }
                false
            }
            EditorMsg::Scroll => {
                let Some(textarea) = self.textarea_ref.cast::<HtmlElement>() else {
                    return false;
                };
                self.sync_scrolled_content(textarea.scroll_left(), textarea.scroll_top());
                false
            }
        }
    }

    fn changed(&mut self, ctx: &Context<Self>, _old_props: &Self::Properties) -> bool {
        let execution_stops = ctx.props().execution_stops;
        self.pending_scroll = self.pending_scroll
            || should_follow_current_line(
                self.last_execution_stops,
                execution_stops,
                ctx.props().current_line,
            );
        self.last_execution_stops = execution_stops;
        true
    }

    fn rendered(&mut self, _ctx: &Context<Self>, _first_render: bool) {
        if !self.pending_scroll {
            return;
        }
        self.pending_scroll = false;
        self.scroll_current_line_into_view();
    }

    fn view(&self, ctx: &Context<Self>) -> Html {
        let source = ctx.props().source.clone();
        // split, not lines(): a trailing '\n' means the cursor sits on a
        // new, empty final line, which still needs a gutter row.
        let lines: Vec<&str> = source.split('\n').collect();

        let breakpoints = ctx.props().breakpoints.clone();
        let current_line = ctx.props().current_line;
        let error_location = ctx.props().error_location;
        let error_row = error_location.map(|loc| loc.line);
        let on_toggle_breakpoint = ctx.props().on_toggle_breakpoint.clone();

        let gutter_rows: Html = lines
            .iter()
            .enumerate()
            .map(|(i, _)| {
                render_gutter_row(
                    i + 1,
                    &breakpoints,
                    current_line,
                    error_row,
                    &on_toggle_breakpoint,
                )
            })
            .collect();

        let overlay_rows: Html = lines
            .iter()
            .enumerate()
            .map(|(i, line)| {
                render_line(
                    line,
                    overlay_row_is_current(i, current_line),
                    overlay_row_is_error(i, error_row),
                    error_column_for_row(i, error_location),
                )
            })
            .collect();

        let oninput = ctx.link().callback(|_: InputEvent| EditorMsg::Input);
        let onscroll = ctx.link().callback(|_: Event| EditorMsg::Scroll);
        let onkeydown = {
            let textarea_ref = self.textarea_ref.clone();
            ctx.link().batch_callback(move |event: KeyboardEvent| {
                if !tab_should_intercept(
                    &event.key(),
                    event.shift_key(),
                    event.ctrl_key(),
                    event.alt_key(),
                    event.meta_key(),
                ) {
                    return None;
                }
                event.prevent_default();
                let textarea = textarea_ref.cast::<HtmlTextAreaElement>()?;
                splice_tab(&textarea);
                Some(EditorMsg::TabInserted)
            })
        };

        html! {
            <div class="editor">
                <div class="gutter">
                    <div class="gutter-content" ref={self.gutter_content_ref.clone()}>
                        { gutter_rows }
                    </div>
                </div>
                <div class="editor-surface">
                    <div class="overlay">
                        <pre class="overlay-content" ref={self.overlay_content_ref.clone()}>
                            { overlay_rows }
                        </pre>
                    </div>
                    <textarea
                        class="source-input"
                        ref={self.textarea_ref.clone()}
                        value={source}
                        spellcheck="false"
                        autocapitalize="off"
                        autocomplete="off"
                        {oninput}
                        {onscroll}
                        {onkeydown}
                    />
                </div>
            </div>
        }
    }
}

impl Editor {
    /// Writes `.overlay-content`'s and `.gutter-content`'s `transform` to
    /// match a scroll position -- the module doc comment's sync step, run
    /// both by the native `scroll` event (`EditorMsg::Scroll`) and,
    /// idempotently, right after `scroll_current_line_into_view` sets
    /// `scroll_top` itself.
    fn sync_scrolled_content(&self, scroll_left: i32, scroll_top: i32) {
        if let Some(overlay_content) = self.overlay_content_ref.cast::<Element>() {
            let style = format!(
                "transform: translate({}px, {}px)",
                -scroll_left, -scroll_top
            );
            let _ = overlay_content.set_attribute("style", &style);
        }
        if let Some(gutter_content) = self.gutter_content_ref.cast::<Element>() {
            let style = format!("transform: translateY({}px)", -scroll_top);
            let _ = gutter_content.set_attribute("style", &style);
        }
    }

    /// Scrolls the textarea so the current line clears the viewport
    /// (`scroll_top_to_reveal_line`), then syncs the overlay and gutter to
    /// match. A no-op when any element is missing, or the placement rule
    /// finds the line already visible. `query_selector` finding no
    /// `.overlay-current` row -- `current_line` is `None` -- is itself a
    /// no-op, needing no separate check. Never calls `focus()`: raising the
    /// iPad keyboard or moving the caret for a Step the user didn't type
    /// would be worse than the marker staying briefly off-screen.
    fn scroll_current_line_into_view(&self) {
        let Some(textarea) = self.textarea_ref.cast::<HtmlElement>() else {
            return;
        };
        let Some(overlay_content) = self.overlay_content_ref.cast::<Element>() else {
            return;
        };
        let Some(current_row) = overlay_content
            .query_selector(".overlay-current")
            .ok()
            .flatten()
            .and_then(|row| row.dyn_into::<HtmlElement>().ok())
        else {
            return;
        };

        let viewport_height = textarea.client_height();
        // `.max(0)`: a transient layout state (or a rounding quirk) could
        // read `scroll_height` at or below `client_height`; `f64::clamp`
        // panics if its upper bound comes in below its lower one.
        let max_scroll_top = (textarea.scroll_height() - viewport_height).max(0);
        let target = scroll_top_to_reveal_line(
            current_row.offset_top() as f64,
            current_row.offset_height() as f64,
            textarea.scroll_top() as f64,
            viewport_height as f64,
            max_scroll_top as f64,
        );
        let Some(scroll_top) = target else {
            return;
        };

        textarea.set_scroll_top(scroll_top as i32);
        // Read `scroll_top` back rather than reusing the requested value:
        // the browser is the source of truth for where it actually landed.
        self.sync_scrolled_content(textarea.scroll_left(), textarea.scroll_top());
    }
}

/// The textarea's scroll top that brings a line fully into view, or `None`
/// when it already is. `line_top`/`line_height` are the line's own offset
/// within the textarea's scroll coordinates; `viewport_scroll_top`/
/// `viewport_height` the textarea's own `scroll_top`/`client_height`;
/// `max_scroll_top` its `scroll_height - client_height`. Places the line a
/// third down the viewport rather than at its very top, since the lines
/// that follow the marker are what a stepping user reads next.
fn scroll_top_to_reveal_line(
    line_top: f64,
    line_height: f64,
    viewport_scroll_top: f64,
    viewport_height: f64,
    max_scroll_top: f64,
) -> Option<f64> {
    let line_bottom = line_top + line_height;
    let viewport_bottom = viewport_scroll_top + viewport_height;
    if line_top < viewport_scroll_top || line_bottom > viewport_bottom {
        Some((line_top - viewport_height / 3.0).clamp(0.0, max_scroll_top))
    } else {
        None
    }
}

/// Whether `Editor` should scroll to the current line: the execution-stop
/// count differs from the last one it saw, and a current line exists. An
/// edit that re-assembles without moving the marker (the count unchanged)
/// never follows.
fn should_follow_current_line(
    last_execution_stops: u64,
    execution_stops: u64,
    current_line: Option<usize>,
) -> bool {
    current_line.is_some() && execution_stops != last_execution_stops
}

/// Render one gutter row: the line number, styled for a breakpoint and/or
/// the paused machine's current line, and clickable to toggle a breakpoint.
fn render_gutter_row(
    line: usize,
    breakpoints: &BTreeSet<usize>,
    current_line: Option<usize>,
    error_row: Option<usize>,
    on_toggle_breakpoint: &Callback<usize>,
) -> Html {
    let mut class = classes!("gutter-line");
    if breakpoints.contains(&line) {
        class.push("gutter-breakpoint");
    }
    if current_line == Some(line) {
        class.push("gutter-current");
    }
    if error_row == Some(line) {
        class.push("gutter-error");
    }
    let on_toggle_breakpoint = on_toggle_breakpoint.clone();
    let onclick = Callback::from(move |_: MouseEvent| on_toggle_breakpoint.emit(line));
    html! { <span {class} {onclick}>{ line }</span> }
}

/// How many columns apart the tab stops are. MMIXAL has no single enforced
/// column standard -- Knuth's own `fib.mms` (the official MMIX home page's
/// example) hand-spaces its operands rather than snapping them to a fixed
/// column at all, and checksmix's bundled examples independently converge
/// on an 8-column field width, not 4. Default to the narrower, more common
/// editor tab-stop instead of asserting one of those as canonical: pressing
/// Tab twice reaches the same column an 8-stop convention would in one, at
/// the cost of two keystrokes instead of one for anyone who wants it. A
/// plain Space, untouched by `onkeydown` below, still inserts exactly one
/// column for pedantic hand-alignment in between.
const TAB_STOP_COLUMNS: usize = 4;

/// Whether a keydown should be intercepted to splice a soft tab: a bare
/// `Tab` with no Shift, Ctrl, Alt or Meta held. Shift+Tab is the standard way
/// back out of a text box; Ctrl/Alt/Meta+Tab belong to the browser and the
/// OS -- any of them passes through untouched.
fn tab_should_intercept(key: &str, shift: bool, ctrl: bool, alt: bool, meta: bool) -> bool {
    key == "Tab" && !shift && !ctrl && !alt && !meta
}

/// Splice spaces -- never a literal tab -- into `textarea` at the caret,
/// replacing any current selection, enough to reach the next tab stop, and
/// place the caret immediately after them. Spaces, not a `\t`, so a program
/// copied out of the editor renders identically wherever it's pasted, and a
/// fixed count rather than one space so instructions of different lengths
/// (`BP`, `ADDU`) still land their operands on the same column. Setting
/// `.value()` this way fires no `input` event, so the caller must re-run
/// source-change handling itself.
fn splice_tab(textarea: &HtmlTextAreaElement) {
    let value = textarea.value();
    let start = textarea.selection_start().ok().flatten().unwrap_or(0) as usize;
    let end = textarea.selection_end().ok().flatten().unwrap_or(0) as usize;

    let column = column_of_utf16_offset(&value, start);
    let spaces = TAB_STOP_COLUMNS - (column % TAB_STOP_COLUMNS);
    let insert = " ".repeat(spaces);

    let spliced = splice_at_utf16_offsets(&value, start, end, &insert);
    textarea.set_value(&spliced);

    let caret = (start + spaces) as u32;
    let _ = textarea.set_selection_range(caret, caret);
}

/// The caret's column on its own line -- characters since the line's last
/// `'\n'` (or the start of `value`), expanding any literal tab already
/// present to `TAB_STOP_COLUMNS` like the browser's own rendering does, so a
/// tab inserted before this fix shipped still lines up a following one
/// correctly. `utf16_offset` is a textarea selection endpoint (UTF-16 code
/// units); converted to a UTF-8 byte offset before slicing, then walked in
/// `char`s so a multibyte character still counts as one column.
fn column_of_utf16_offset(value: &str, utf16_offset: usize) -> usize {
    let caret_byte = utf16_offset_to_byte(value, utf16_offset);
    let line_start_byte = value[..caret_byte].rfind('\n').map(|i| i + 1).unwrap_or(0);
    value[line_start_byte..caret_byte]
        .chars()
        .fold(0, |column, ch| {
            if ch == '\t' {
                (column / TAB_STOP_COLUMNS + 1) * TAB_STOP_COLUMNS
            } else {
                column + 1
            }
        })
}

/// Convert a UTF-16 code-unit offset — what `selectionStart`/`selectionEnd`
/// report — into a UTF-8 byte offset into `value`. An offset at or past the
/// end of `value` clamps to `value.len()`.
fn utf16_offset_to_byte(value: &str, utf16_offset: usize) -> usize {
    let mut utf16_count = 0;
    for (byte_offset, ch) in value.char_indices() {
        if utf16_count >= utf16_offset {
            return byte_offset;
        }
        utf16_count += ch.len_utf16();
    }
    value.len()
}

/// Splice `insert` into `value` in place of the `[start_utf16, end_utf16)`
/// range, given as UTF-16 code-unit offsets (a textarea's selection
/// endpoints). Plain function, no browser types: `value.len()` (bytes) and
/// selection offsets (UTF-16 code units) disagree whenever `value` holds a
/// character outside the ASCII range, so indexing the raw offsets straight
/// into a UTF-8 `String` can land off a char boundary and panic; converting
/// through `utf16_offset_to_byte` first keeps this host-testable.
fn splice_at_utf16_offsets(
    value: &str,
    start_utf16: usize,
    end_utf16: usize,
    insert: &str,
) -> String {
    let start = utf16_offset_to_byte(value, start_utf16);
    let end = utf16_offset_to_byte(value, end_utf16);

    let mut spliced = String::with_capacity(value.len() + insert.len());
    spliced.push_str(&value[..start]);
    spliced.push_str(insert);
    spliced.push_str(&value[end..]);
    spliced
}

/// One piece of a tokenized line: either literal text between (or after)
/// `highlight::classify` spans, or the text of a span itself.
enum LinePiece<'a> {
    Plain(&'a str),
    Styled(&'a str, highlight::TokenKind),
}

impl<'a> LinePiece<'a> {
    fn text(&self) -> &'a str {
        match *self {
            LinePiece::Plain(text) | LinePiece::Styled(text, _) => text,
        }
    }
}

/// Split `line` into `LinePiece`s covering it end to end with no gaps and no
/// overlaps: `highlight::classify`'s spans as `Styled`, and everything
/// between them as `Plain`. Plain function, no `Html`, so the
/// reconstruction invariant this depends on — concatenating every piece's
/// text reproduces `line` exactly — is host-testable; `classify` emitting an
/// out-of-order or overlapping span is a bug in `classify`, not here.
fn line_pieces(line: &str) -> Vec<LinePiece<'_>> {
    let spans = highlight::classify(line);
    let mut pieces = Vec::new();
    let mut cursor = 0;

    for span in &spans {
        if span.start > cursor {
            pieces.push(LinePiece::Plain(&line[cursor..span.start]));
        }
        pieces.push(LinePiece::Styled(&line[span.start..span.end], span.kind));
        cursor = span.end;
    }
    if cursor < line.len() {
        pieces.push(LinePiece::Plain(&line[cursor..]));
    }

    pieces
}

/// Whether the overlay's zero-based row `i` (source line `i + 1`) is the
/// paused machine's current line. Factored out of `view()` so the row-index-
/// to-line-number mapping is testable on its own, separately from
/// `overlay_line_class`'s CSS-class logic.
fn overlay_row_is_current(i: usize, current_line: Option<usize>) -> bool {
    current_line == Some(i + 1)
}

/// Whether the overlay's zero-based row `i` (source line `i + 1`) carries a
/// parsed assembly-error location -- `overlay_row_is_current`'s twin for
/// `error_row`.
fn overlay_row_is_error(i: usize, error_row: Option<usize>) -> bool {
    error_row == Some(i + 1)
}

/// The 1-based column to mark on the overlay's zero-based row `i` (source
/// line `i + 1`), or `None` when this row doesn't carry `error_location`'s
/// line -- `overlay_row_is_error`'s twin for the column, kept separate
/// since the gutter and the line band only ever need the line.
fn error_column_for_row(i: usize, error_location: Option<ErrorLocation>) -> Option<usize> {
    error_location
        .filter(|location| location.line == i + 1)
        .map(|location| location.column)
}

/// The byte range of `line`'s `column`th character (1-based, `char`s --
/// checksmix's own counting: a tab is one column, a multi-byte character is
/// one column), or `None` past the line's last character -- the overlay
/// then marks nothing and the line band alone shows.
fn error_column_byte_range(line: &str, column: usize) -> Option<Range<usize>> {
    let (start, ch) = line.char_indices().nth(column.checked_sub(1)?)?;
    Some(start..start + ch.len_utf8())
}

/// One rendered fragment of an overlay line: a `line_pieces` piece's own
/// highlight class (`None` for `LinePiece::Plain`), and whether it is the
/// exact character `error_column` names.
struct MarkedFragment<'a> {
    text: &'a str,
    class: Option<&'static str>,
    is_error_column: bool,
}

/// Splits `line`'s highlight pieces around `error_column`, when it names a
/// real character (`error_column_byte_range`), so that one character stands
/// alone as its own fragment, tagged `is_error_column` -- at most one
/// fragment per line ever is. `error_column` naming nothing past `line`'s
/// last character, or `None`, marks nothing at all: every piece passes
/// through as its own untagged fragment. Concatenating every fragment's
/// `text`, in order, always reproduces `line` exactly -- `line_pieces`' own
/// invariant, preserved through the split since `highlight::classify`'s
/// spans, and so every piece boundary, fall on `char` boundaries, never
/// inside the one character this ever marks.
fn marked_line_fragments(line: &str, error_column: Option<usize>) -> Vec<MarkedFragment<'_>> {
    let marked_range = error_column.and_then(|column| error_column_byte_range(line, column));
    let mut fragments = Vec::new();
    let mut cursor = 0;

    for piece in line_pieces(line) {
        let text = piece.text();
        let start = cursor;
        let end = start + text.len();
        cursor = end;
        let class = match &piece {
            LinePiece::Plain(_) => None,
            LinePiece::Styled(_, kind) => Some(kind.css_class()),
        };

        let split = marked_range
            .clone()
            .filter(|range| range.start >= start && range.end <= end)
            .map(|range| (range.start - start, range.end - start));

        match split {
            Some((rel_start, rel_end)) => {
                let pre = &text[..rel_start];
                let marked = &text[rel_start..rel_end];
                let post = &text[rel_end..];
                if !pre.is_empty() {
                    fragments.push(MarkedFragment {
                        text: pre,
                        class,
                        is_error_column: false,
                    });
                }
                fragments.push(MarkedFragment {
                    text: marked,
                    class,
                    is_error_column: true,
                });
                if !post.is_empty() {
                    fragments.push(MarkedFragment {
                        text: post,
                        class,
                        is_error_column: false,
                    });
                }
            }
            None => fragments.push(MarkedFragment {
                text,
                class,
                is_error_column: false,
            }),
        }
    }

    fragments
}

/// `.overlay-line`, plus `.overlay-current` when this line carries the
/// paused machine's current line -- a full-width background band, additive
/// alongside the gutter's own `gutter-current` marker (defect 4 is
/// specifically that the gutter-only marker is too easy to miss) -- and
/// `.overlay-error` when it carries a parsed error location. Both classes
/// can apply to the same line; `.overlay-error`'s own rule (`style.css`,
/// declared after `.overlay-current`) wins that tie, since an error is the
/// more urgent signal.
fn overlay_line_class(is_current: bool, is_error: bool) -> Classes {
    let mut class = classes!("overlay-line");
    if is_current {
        class.push("overlay-current");
    }
    if is_error {
        class.push("overlay-error");
    }
    class
}

/// Render one source line as the overlay's colored spans, with an
/// `.error-column` span nested inside the piece it falls in when
/// `error_column` names a real character (`marked_line_fragments`).
/// Untagged gaps between spans render in the overlay's default text color.
fn render_line(line: &str, is_current: bool, is_error: bool, error_column: Option<usize>) -> Html {
    let children: Vec<Html> = marked_line_fragments(line, error_column)
        .into_iter()
        .map(|fragment| {
            let class = fragment.class;
            if fragment.is_error_column {
                html! { <span {class}><span class="error-column">{ fragment.text }</span></span> }
            } else {
                html! { <span {class}>{ fragment.text }</span> }
            }
        })
        .collect();

    html! { <span class={overlay_line_class(is_current, is_error)}>{ for children }</span> }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_should_intercept_only_a_bare_tab() {
        assert!(tab_should_intercept("Tab", false, false, false, false));
    }

    #[test]
    fn tab_should_intercept_lets_every_modified_tab_pass_through() {
        // Shift is the standard way back out of a text box; Ctrl/Alt/Meta
        // belong to the browser and the OS -- none may be intercepted.
        assert!(!tab_should_intercept("Tab", true, false, false, false));
        assert!(!tab_should_intercept("Tab", false, true, false, false));
        assert!(!tab_should_intercept("Tab", false, false, true, false));
        assert!(!tab_should_intercept("Tab", false, false, false, true));
    }

    #[test]
    fn tab_should_intercept_ignores_a_non_tab_key() {
        assert!(!tab_should_intercept("a", false, false, false, false));
    }

    #[test]
    fn column_of_utf16_offset_is_zero_at_the_start_of_an_empty_line() {
        assert_eq!(column_of_utf16_offset("", 0), 0);
    }

    #[test]
    fn column_of_utf16_offset_counts_plain_characters() {
        // "BP" is 2 characters -- the exact case that misaligned before this
        // fix: a fixed-width tab landed its operand 2 columns short of a
        // 4-character mnemonic's own tab-stop-aligned operand.
        assert_eq!(column_of_utf16_offset("BP", 2), 2);
    }

    #[test]
    fn column_of_utf16_offset_only_counts_the_current_line() {
        // The cursor is on the second line; the first line's length must
        // not leak into the column count.
        let value = "ADDU $0,$0,1\nBP";
        let caret = value.len(); // end of "BP"
        assert_eq!(column_of_utf16_offset(value, caret), 2);
    }

    #[test]
    fn column_of_utf16_offset_expands_an_existing_literal_tab_to_the_next_stop() {
        // A tab already in the text (predating this fix, or pasted in)
        // still expands to the next 4-column stop, matching the browser's
        // own tab-size: 4 rendering, so a following splice_tab still lines
        // its operand up with the rest of the file.
        assert_eq!(column_of_utf16_offset("\t", 1), 4);
        assert_eq!(column_of_utf16_offset("\tADDU", 5), 8);
    }

    #[test]
    fn column_of_utf16_offset_counts_a_multibyte_character_as_one_column() {
        // "café" is 4 characters but "é" is 2 UTF-16 code units, so the
        // caret just past it is reported at UTF-16 offset 5, not 4 -- must
        // still resolve to column 4, not 5.
        assert_eq!(column_of_utf16_offset("café", 5), 4);
    }

    #[test]
    fn splice_at_utf16_offsets_handles_multibyte_prefix() {
        // "café": 'é' is 2 UTF-8 bytes but 1 UTF-16 code unit, so a caret
        // reported at UTF-16 offset 4 (just after 'é') lands on UTF-8 byte
        // offset 4, which is mid-character. Indexing that byte offset
        // straight into the `String` (the original bug) panics; converting
        // through `utf16_offset_to_byte` first must not.
        let value = "café";
        let spliced = splice_at_utf16_offsets(value, 4, 4, "\t");
        assert_eq!(spliced, "café\t");
    }

    #[test]
    fn splice_at_utf16_offsets_replaces_a_selection_after_multibyte_text() {
        let value = "café bar";
        // "bar" sits at UTF-16 offsets 5..8, same as its byte offsets here,
        // but reached only by walking past the multibyte 'é' first.
        let spliced = splice_at_utf16_offsets(value, 5, 8, "\t");
        assert_eq!(spliced, "café \t");
    }

    #[test]
    fn splice_at_utf16_offsets_inserts_at_start_of_multibyte_line() {
        let value = "café";
        let spliced = splice_at_utf16_offsets(value, 0, 0, "\t");
        assert_eq!(spliced, "\tcafé");
    }

    fn reconstruct(line: &str) -> String {
        line_pieces(line)
            .into_iter()
            .map(|piece| piece.text())
            .collect()
    }

    #[test]
    fn line_pieces_reconstruct_every_test_corpus_line() {
        // Reconstruction invariant: for any line, concatenating every piece
        // `render_line` would draw must reproduce the line exactly. A
        // `classify` span that overlaps or skips out of order breaks this
        // and duplicates or drops glyphs in the overlay — see the
        // unterminated char-literal case below, which broke it once.
        let lines = [
            r#"Text	BYTE	"Hello world!",10,0"#,
            "X\tBYTE\t\"100%\"\t% real comment",
            "Main\tdebug \"hi\"",
            "\tLDA\t\t$255,Text",
            r"'\n'",
            "\t.BYTE\t1,2,3",
            "Main' IS 3",
            "café\tSET\t$1,2 % non-ASCII",
            "",
            // The rest of the highlight table `highlight::classify` covers
            // (its own HIGHLIGHT_CASES).
            "Main\tSET\t$1,2 set it",
            "Main\tSETL\t$1,2 note % x; INCL $1,5",
            "Main\tSETL\t$1,2 % x; INCL $1,5",
            "\tSET\t$1, 5 remark!!!!",
            "\tset\t$1,2",
            "Main\tset\t$1,2",
            "* note; INCL $1,5",
            "2H\tSET\t$1,2",
            ":Main\tSET\t$1,2",
            "Main\tSET\t$1,'''",
            "\tSET\t$2,'\\'",
            "\tLOCAL\t$40",
            "Main\tDEBUG \"hi\"",
            "Main\tSETL\t$1,2;Foo INCL $1,5",
            "\tBYTE\t\";\",1",
            "Main\tSET\t$1,7%4",
            "Main\tSETL\t$1,2 #zz; INCL $1,5",
            "\tSWYM\t% note; INCL $1,5",
            "Foo\t% entry; INCL $1,5",
            "Main\t% entry point",
            "  ; SET $1,5",
            "→x SET $1,5",
            "❤ SET $1,5",
            "döngü SET $1,5",
            "循环\tSET\t$1,5",
            "👩\u{200D}💻 SET $1,5",
            "❤\u{FE0F} SET $1,5",
            "\tSET $1,5 load five; SET $2,6",
            "\tSET $1,5 ;; SET $2,6",
            "\tSET $1,5 ; SET $2,6",
            "Loop // top; SET $2,6",
            "Loop # top",
            "Loop ; SET $1,5",
            "SETUP - note",
            "Loop → top",
            "\tHALT 5 words",
            "\tPOP - 3",
            "\tTRAP // x",
            "\tSET $1,1 + $2",
            "\tSET $1,2 + 3 % sum",
            "\tSET $1,5 - done here",
            "\tSET $1,5 +",
            "\tSET $1,(5 & Base) ok",
            "\tSET $1,5 - (see below)",
            "\tSET $1,5 - (3) words",
            "\tBYTE \"é\" + 1 rest",
            "\tBYTE \"a;b % c // d\" text",
            "\tSET $1,5 - \"see\"",
            "\tTRAP 0, Halt, 0 done",
            "\tBYTE 1 + , 2",
            "\tSET $1,a - b",
            "\tSET $1,a - b then",
            "\tPREFIX Foo: note",
            "\tLDA\t6,X(1:3)",
            "\tPOP 0 ,; SET $2,6",
            "\tSET $1,5%; SET $2,6",
            "\tBYTE \"Hello wor",
            "Text\tBYTE 1, \"abc",
            "\tLDA $1, (Base + 8",
            "\tSET $1, -($2 + 3",
            "\tBYTE (\")\" + 1",
            "\tSET $1,5 - (see below",
            "\tBYTE 1 + \"see",
            "\tTRAP \"x",
            "\tPOP (a b)",
            "\tLOC @ align",
            "\tTETRA -1 & #ff low",
            "\tBYTE &$2 number",
            "\tOCTA ~0 | 1 << 4 ^ 0x2 all",
            "\tWYDE \"ab\" text",
            "2H\tSWYM; JMP 2B + 4 back",
            "\tSET $1,5 // three",
            "\tSET $1,5 +3",
            "\tSET $1,0x2 + 1 up",
            "\tPREFIX :",
            "\tSET $1,5; Foo INCL $1,5",
            "\tSET $1,5 - see 🎉",
            "x1\u{FE0F}\u{20E3} SWYM",
            "✌🏽 SWYM",
            "\tHALT% stop",
            "\tSET $1,(5 + 3 ) ok",
            "\tSET $1,( 5 - $2 ) up",
            "\tLDA\t6,X(1: 3)",
            "\tLDA\t6,X(1:3) , 2",
            "\tSET $1,5\"a b\"",
            "\tSET $1,($2 + 3",
            "\tSET $1,Foo:Bar + 1",
            "\tSET $1,5, // x",
            "\tSET $1,+$2 one",
            "\tSET $1,8 >> 1 * 3 / 2 up",
            "\tSET $1,1//2>>60 + 3 up",
            "\tTETRA \"ab\" text",
            "\tOCTA \"ab\" text",
            "👩\u{200D}❤\u{200D}👨 SWYM",
            "🏴\u{E0067}\u{E0062}\u{E0065}\u{E006E}\u{E0067}\u{E007F} SWYM",
            "\tSET $1, (5 % 3) ok",
            "\tSET $1,5 - note 2 self",
            "\tSET $1, a words",
            "\tSET $1,5x; SWYM",
            "\tSET $1, :a up",
            "x:y SWYM",
        ];
        for line in lines {
            assert_eq!(reconstruct(line), line, "line: {line:?}");
        }
    }

    #[test]
    fn overlay_current_line_gets_the_class_only_on_that_line() {
        let current_line = Some(2);
        let line_numbers = [1, 2, 3];
        for line in line_numbers {
            let class = overlay_line_class(current_line == Some(line), false);
            assert_eq!(class.contains("overlay-current"), line == 2, "line {line}");
        }
    }

    #[test]
    fn overlay_error_line_gets_the_class_only_on_that_line() {
        let error_row = Some(3);
        let line_numbers = [1, 2, 3];
        for line in line_numbers {
            let class = overlay_line_class(false, error_row == Some(line));
            assert_eq!(class.contains("overlay-error"), line == 3, "line {line}");
        }
    }

    #[test]
    fn overlay_line_class_carries_both_when_current_and_error_coincide() {
        let class = overlay_line_class(true, true);
        assert!(class.contains("overlay-current") && class.contains("overlay-error"));
    }

    #[test]
    fn overlay_row_is_current_maps_zero_based_row_to_one_based_line() {
        // Source line 2 is overlay row index 1 -- an off-by-one here would
        // flag row 2 (line 3) instead.
        let current_line = Some(2);
        for i in 0..4 {
            assert_eq!(overlay_row_is_current(i, current_line), i == 1, "row {i}");
        }
    }

    #[test]
    fn overlay_row_is_error_maps_zero_based_row_to_one_based_line() {
        let error_row = Some(2);
        for i in 0..4 {
            assert_eq!(overlay_row_is_error(i, error_row), i == 1, "row {i}");
        }
    }

    #[test]
    fn error_column_for_row_reads_only_the_matching_line() {
        let error_location = Some(ErrorLocation { line: 2, column: 7 });
        for i in 0..4 {
            let expected = (i == 1).then_some(7);
            assert_eq!(error_column_for_row(i, error_location), expected, "row {i}");
        }
    }

    #[test]
    fn error_column_for_row_is_none_with_no_error() {
        assert_eq!(error_column_for_row(0, None), None);
    }

    #[test]
    fn error_column_byte_range_marks_an_ascii_character() {
        let line = "SET $1,2";
        // S=1 E=2 T=3 (space)=4 $=5: column 5 is the '$'.
        let range = error_column_byte_range(line, 5).expect("column 5 exists");
        assert_eq!(&line[range], "$");
    }

    #[test]
    fn error_column_byte_range_counts_a_tab_as_one_column() {
        let line = "\tADDI\t$1,$2,300";
        // \t=1 A=2 D=3 D=4 I=5 \t=6: column 6 is the second tab, one column
        // wide despite the browser's own multi-column tab-stop rendering.
        let range = error_column_byte_range(line, 6).expect("column 6 exists");
        assert_eq!(&line[range], "\t");
    }

    #[test]
    fn error_column_byte_range_counts_a_multibyte_character_as_one_column() {
        let line = "café SET";
        // c=1 a=2 f=3 é=4: one column despite é's two UTF-8 bytes.
        let range = error_column_byte_range(line, 4).expect("column 4 exists");
        assert_eq!(&line[range], "é");
    }

    #[test]
    fn error_column_byte_range_is_none_past_the_lines_last_character() {
        let line = "SET $1,2";
        assert_eq!(
            error_column_byte_range(line, line.chars().count() + 1),
            None
        );
    }

    fn reconstruct_fragments(fragments: &[MarkedFragment<'_>]) -> String {
        fragments.iter().map(|f| f.text).collect()
    }

    fn marked_text<'a>(fragments: &'a [MarkedFragment<'a>]) -> Vec<&'a str> {
        fragments
            .iter()
            .filter(|f| f.is_error_column)
            .map(|f| f.text)
            .collect()
    }

    #[test]
    fn marked_line_fragments_marks_exactly_the_columns_character() {
        let line = "\tADDI\t$1,$2,300";
        // \t=1 A=2 D=3 D=4 I=5 \t=6 $=7 1=8 ,=9 $=10 2=11 ,=12 3=13 0=14
        // 0=15: column 13 is the '3'.
        let fragments = marked_line_fragments(line, Some(13));
        assert_eq!(reconstruct_fragments(&fragments), line);
        assert_eq!(marked_text(&fragments), vec!["3"]);
    }

    #[test]
    fn marked_line_fragments_marks_a_multibyte_character_whole() {
        let line = "café";
        let fragments = marked_line_fragments(line, Some(4));
        assert_eq!(reconstruct_fragments(&fragments), line);
        assert_eq!(marked_text(&fragments), vec!["é"]);
    }

    #[test]
    fn marked_line_fragments_marks_nothing_past_the_lines_end() {
        let line = "SET $1,2";
        let fragments = marked_line_fragments(line, Some(line.chars().count() + 5));
        assert_eq!(reconstruct_fragments(&fragments), line);
        assert!(marked_text(&fragments).is_empty());
    }

    #[test]
    fn marked_line_fragments_marks_nothing_with_no_column() {
        let line = "SET $1,2";
        let fragments = marked_line_fragments(line, None);
        assert_eq!(reconstruct_fragments(&fragments), line);
        assert!(marked_text(&fragments).is_empty());
    }

    #[test]
    fn scroll_top_to_reveal_line_matches_the_placement_table() {
        // A 20 px line, a 400 px viewport, a 2,000 px maximum scroll top.
        const LINE_HEIGHT: f64 = 20.0;
        const VIEWPORT_HEIGHT: f64 = 400.0;
        const MAX_SCROLL_TOP: f64 = 2_000.0;

        // (line_top, viewport_scroll_top, expected)
        let cases: [(f64, f64, Option<f64>); 8] = [
            (100.0, 0.0, None),                                    // F1: visible
            (380.0, 0.0, None),                                    // F2: bottom == viewport bottom
            (390.0, 0.0, Some(390.0 - VIEWPORT_HEIGHT / 3.0)),     // F3
            (1_000.0, 0.0, Some(1_000.0 - VIEWPORT_HEIGHT / 3.0)), // F4
            (400.0, 500.0, Some(400.0 - VIEWPORT_HEIGHT / 3.0)),   // F5: above the viewport
            (10.0, 500.0, Some(0.0)),                              // F6: clamped at the top
            (2_380.0, 0.0, Some(2_000.0)),                         // F7: clamped at the bottom
            (500.0, 500.0, None),                                  // F8: top == viewport top
        ];

        for (i, (line_top, viewport_scroll_top, expected)) in cases.into_iter().enumerate() {
            let actual = scroll_top_to_reveal_line(
                line_top,
                LINE_HEIGHT,
                viewport_scroll_top,
                VIEWPORT_HEIGHT,
                MAX_SCROLL_TOP,
            );
            match (actual, expected) {
                (None, None) => {}
                (Some(actual), Some(expected)) => assert!(
                    (actual - expected).abs() < 1e-9,
                    "row F{}: expected {expected}, got {actual}",
                    i + 1
                ),
                _ => panic!("row F{}: expected {expected:?}, got {actual:?}", i + 1),
            }
        }
    }

    #[test]
    fn should_follow_current_line_matches_the_trigger_table() {
        // (last_execution_stops, execution_stops, current_line, expected)
        let cases: [(u64, u64, Option<usize>, bool); 5] = [
            (0, 1, Some(9), true),  // T1
            (1, 1, Some(9), false), // T2: a re-render
            (1, 1, Some(4), false), // T3: an edit re-assembled
            (1, 2, Some(9), true),  // T4: a stop onto the line it left
            (1, 2, None, false),    // T5
        ];

        for (i, (last, execution_stops, current_line, expected)) in cases.into_iter().enumerate() {
            assert_eq!(
                should_follow_current_line(last, execution_stops, current_line),
                expected,
                "row T{}",
                i + 1
            );
        }
    }

    #[test]
    fn should_follow_current_line_follows_the_first_stop_after_page_load() {
        // `Editor::create` seeds `last_execution_stops` from the initial
        // props (`App::execution_stops` starts at 0); the first later stop
        // must compare against that real count, not treat page load as
        // unset. `create` itself is outside host reach -- `Editor` can't
        // mount host-side -- so this pins the trigger with the mount-time
        // count `create` seeds, then the first stop.
        let seeded_at_create = 0;
        assert!(should_follow_current_line(seeded_at_create, 1, Some(4)));
    }
}
