//! Gives the look of the kit to the parts of `gpui-component` that the kit and the screens use:
//! the text input, Markdown, the chart, the dock and the diff.
use std::borrow::Cow;
use std::sync::Arc;

use gpui_kit::App;
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::input::CursorBlink;
use gpui_kit::component::{Theme, ThemeMode};

use gpui_kit::base::motion::Easing;
use serde_json::json;

use crate::appearance::Appearance;
use crate::kit::scale::{self, Type, motion, radius};
use crate::palette::{Color, current_palette};
use crate::tokens::{CARET_BLINK, CARET_IDLE, font, terminal};

/// The bundled font files (SIL Open Font License 1.1, see `fonts/`).
const FONTS: [&[u8]; 5] = [
    include_bytes!("../fonts/AtkinsonHyperlegibleNext-Regular.ttf"),
    include_bytes!("../fonts/AtkinsonHyperlegibleNext-Medium.ttf"),
    include_bytes!("../fonts/AtkinsonHyperlegibleNext-SemiBold.ttf"),
    include_bytes!("../fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../fonts/JetBrainsMono-Bold.ttf"),
];

/// Registers the bundled fonts with the text system.
fn load_fonts(cx: &mut App) -> Result<(), String> {
    cx.text_system()
        .add_fonts(FONTS.iter().map(|f| Cow::Borrowed(*f)).collect())
        .map_err(|e| e.to_string())
}

/// Sets the sizes of the theme that follow the appearance: the font size and the radii.
pub(crate) fn apply_metrics(cx: &mut App) {
    Theme::update(cx, |t| {
        t.font_size = Type::UI.size();
        t.radius = radius::CONTROL;
        t.radius_lg = radius::SURFACE;
        t.mono_font_size = terminal::font_size();
    });
}

/// Sets the families of the theme.
pub(crate) fn apply_fonts(cx: &mut App) {
    Theme::update(cx, |t| {
        t.font_family = font::ui();
        t.mono_font_family = font::mono();
    });
}

/// The colors of code, from the palette: one for each kind of word.
fn code_colors(mode: ThemeMode) -> Arc<HighlightTheme> {
    let p = current_palette();
    let color = |c: Color| json!({ "color": c.hsla() });
    let c = &p.code;
    let [words, texts, numbers, calls, types, names] =
        [c.word, c.text, c.number, c.call, c.kind, c.name].map(color);
    let quiet = color(p.text_3);
    let plain = color(p.text);
    let theme = json!({
        "name": "AgentSI",
        "appearance": mode,
        "style": {"syntax": {
            "keyword": words, "boolean": numbers, "constant": numbers, "number": numbers,
            "string": texts, "string.escape": numbers, "string.regex": texts,
            "string.special": texts, "string.special.symbol": texts,
            "function": calls, "constructor": types, "type": types, "enum": types,
            "variant": types, "attribute": names, "property": names, "label": names,
            "tag": words, "preproc": words, "variable.special": words, "title": words,
            "comment": quiet, "comment.doc": quiet, "comment_doc": quiet, "hint": quiet,
            "variable": plain, "operator": plain, "punctuation": plain, "embedded": plain,
        }}
    });
    Arc::new(serde_json::from_value(theme).expect("the colors of code"))
}

/// Sets the theme of `gpui-component` from the palette in effect.
pub(crate) fn apply(cx: &mut App, mode: ThemeMode) {
    Theme::change(mode, None, cx);
    let p = current_palette();
    Theme::update(cx, |t| {
        let c = |c: Color| c.hsla();
        t.highlight_theme = code_colors(mode);
        t.font_family = font::ui();
        t.mono_font_family = font::mono();
        t.shadow = false;
        t.focus_ring = true;
        t.cursor_blink = CursorBlink::blinking(CARET_BLINK).with_idle_timeout(CARET_IDLE);
        t.motion.duration_fast = motion::HOVER;
        t.motion.duration_normal = motion::OVERLAY_IN;
        t.motion.duration_slow = motion::OVERLAY_IN;
        let (x1, y1, x2, y2) = motion::EASE;
        let ease = Easing::cubic_bezier(x1, y1, x2, y2).expect("a valid curve");
        t.motion.easing_enter = ease.clone();
        t.motion.easing_exit = ease.clone();
        t.motion.easing_move = ease;

        t.background = c(p.surface);
        t.foreground = c(p.text);
        t.muted = c(p.hover);
        t.muted_foreground = c(p.text_2);
        t.border = c(p.line);
        t.input = c(p.control_border);
        t.ring = c(p.accent);
        t.caret = c(p.accent);
        t.selection = p.accent.alpha(scale::SELECTION);
        t.accent = c(p.hover);
        t.accent_foreground = c(p.text);
        t.popover = c(p.raised);
        t.popover_foreground = c(p.text);
        t.overlay = p.canvas.alpha(scale::SCRIM);
        t.window_border = c(p.line);

        t.primary = c(p.text);
        t.primary_hover = c(p.surface.over(p.text, scale::INK_HOVER));
        t.primary_active = c(p.surface.over(p.text, scale::INK_PRESS));
        t.primary_foreground = c(p.surface);
        t.secondary = c(p.raised);
        t.secondary_hover = c(p.hover);
        t.secondary_active = c(p.text.over(p.hover, scale::PRESS));
        t.secondary_foreground = c(p.text);
        t.button_primary = t.primary;
        t.button_primary_hover = t.primary_hover;
        t.button_primary_active = t.primary_active;
        t.button_primary_foreground = t.primary_foreground;
        t.link = c(p.accent);
        t.link_hover = c(p.text.over(p.accent, scale::INK_HOVER));
        t.link_active = c(p.text.over(p.accent, scale::INK_PRESS));

        t.success = c(p.ok);
        t.success_foreground = c(p.canvas);
        t.warning = c(p.warn);
        t.warning_foreground = c(p.canvas);
        t.danger = c(p.danger);
        t.danger_foreground = c(p.canvas);
        t.info = c(p.accent);
        t.info_foreground = c(p.canvas);

        t.list_hover = c(p.hover);
        t.list_active = c(p.selected);
        t.list_active_border = c(p.accent);
        t.list_even = c(p.surface);
        t.list_head = c(p.raised);
        t.table = c(p.surface);
        t.table_hover = c(p.hover);
        t.table_active = c(p.selected);
        t.table_active_border = c(p.accent);
        t.table_even = c(p.surface);
        t.table_head = c(p.raised);
        t.table_head_foreground = c(p.text_2);
        t.table_row_border = c(p.line);

        t.tab = c(p.surface);
        t.tab_active = c(p.raised);
        t.tab_active_foreground = c(p.text);
        t.tab_bar = c(p.canvas);
        t.tab_foreground = c(p.text_2);
        t.title_bar = c(p.canvas);
        t.title_bar_border = c(p.line);

        t.scrollbar = p.surface.alpha(0.);
        t.scrollbar_thumb = c(p.control_border);
        t.scrollbar_thumb_hover = c(p.text_3);
        t.drag_border = c(p.accent);
        t.drop_target = p.accent.alpha(scale::DROP);
    });
}

/// Loads the fonts and applies the theme. Call it after `gpui_kit::init`.
pub(crate) fn init(cx: &mut App) {
    if let Err(e) = load_fonts(cx) {
        eprintln!("agentsi-ui: the bundled fonts did not load: {e}");
    }
    apply(cx, ThemeMode::Dark);
    // The app sets the saved appearance after this. A fresh app starts at the default.
    Appearance::default().apply(cx);
    apply_metrics(cx);
}
