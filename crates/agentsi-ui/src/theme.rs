//! Applies the tokens to the theme of `gpui-component`.
use std::borrow::Cow;
use std::sync::Arc;

use gpui_kit::App;
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::component::input::CursorBlink;
use gpui_kit::component::{Theme, ThemeMode};

use gpui_kit::base::motion::Easing;
use serde_json::json;

use crate::appearance::Appearance;
use crate::palette::current_palette;
use crate::tokens::{
    Color, accent, font, ink, line, motion, radius, size, state, status, surface, switch, text,
};

/// The bundled font files (SIL Open Font License 1.1, see `fonts/`).
const FONTS: [&[u8]; 5] = [
    include_bytes!("../fonts/AtkinsonHyperlegibleNext-Regular.ttf"),
    include_bytes!("../fonts/AtkinsonHyperlegibleNext-Medium.ttf"),
    include_bytes!("../fonts/AtkinsonHyperlegibleNext-SemiBold.ttf"),
    include_bytes!("../fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../fonts/JetBrainsMono-Bold.ttf"),
];

/// The hue of each kind of word of code, in `Palette::hues`.
const HUE_WORD: usize = 5;
const HUE_TEXT: usize = 2;
const HUE_NUMBER: usize = 1;
const HUE_CALL: usize = 4;
const HUE_TYPE: usize = 3;
const HUE_NAME: usize = 6;

/// The toasts that show at once.
pub const MAX_TOASTS: usize = 3;

/// Registers the bundled fonts with the text system.
fn load_fonts(cx: &mut App) -> Result<(), String> {
    cx.text_system()
        .add_fonts(FONTS.iter().map(|f| Cow::Borrowed(*f)).collect())
        .map_err(|e| e.to_string())
}

/// Sets the sizes of the theme that follow the appearance: the font size and the radii.
pub(crate) fn apply_metrics(cx: &mut App) {
    Theme::update(cx, |t| {
        t.font_size = size::base();
        t.radius = radius::md();
        t.radius_lg = radius::lg();
        t.mono_font_size = size::mono();
    });
}

/// Sets the families of the theme.
pub(crate) fn apply_fonts(cx: &mut App) {
    Theme::update(cx, |t| {
        t.font_family = font::ui();
        t.mono_font_family = font::mono();
    });
}

/// The colors of code, from the palette: one hue for each kind of word. The hues of the palette are
/// readable on its surfaces.
fn code_colors(mode: ThemeMode) -> Arc<HighlightTheme> {
    let p = current_palette();
    let color = |c: Color| json!({ "color": c.hsla() });
    let [words, texts, numbers, calls, types, names] =
        [HUE_WORD, HUE_TEXT, HUE_NUMBER, HUE_CALL, HUE_TYPE, HUE_NAME].map(|i| color(p.hues[i]));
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

/// Sets the theme of `gpui-component` from the tokens in effect.
pub(crate) fn apply(cx: &mut App, mode: ThemeMode) {
    Theme::change(mode, None, cx);
    Theme::update(cx, |t| {
        let c = |c: Color| c.hsla();
        t.highlight_theme = code_colors(mode);
        t.font_family = font::ui();
        t.mono_font_family = font::mono();
        t.shadow = false;
        t.focus_ring = true;
        t.cursor_blink =
            CursorBlink::blinking(motion::CARET_BLINK).with_idle_timeout(motion::CARET_IDLE);
        t.motion.duration_fast = motion::HOVER;
        t.motion.duration_normal = motion::PANEL;
        t.motion.duration_slow = motion::DIALOG;
        let (x1, y1, x2, y2) = motion::EASE_OUT;
        let ease_out = Easing::cubic_bezier(x1, y1, x2, y2).expect("a valid ease-out curve");
        t.motion.easing_enter = ease_out.clone();
        t.motion.easing_exit = ease_out.clone();
        t.motion.easing_move = ease_out;

        t.background = c(surface::panel());
        t.foreground = c(text::primary());
        t.muted = c(surface::overlay());
        t.muted_foreground = c(text::secondary());
        t.border = c(line::border());
        t.input = c(line::strong());
        t.ring = c(line::focus());
        t.caret = c(accent::base());
        t.selection = accent::base().alpha(0.32);
        t.accent = c(surface::overlay());
        t.accent_foreground = c(text::primary());
        t.popover = c(surface::raised());
        t.popover_foreground = c(text::primary());
        t.overlay = surface::base().alpha(0.6);
        t.window_border = c(line::border());

        t.primary = c(ink::base());
        t.primary_hover = c(ink::hover());
        t.primary_active = c(ink::pressed());
        t.primary_foreground = c(ink::on());
        t.secondary = c(surface::raised());
        t.secondary_hover = c(surface::overlay());
        t.secondary_active = c(state::pressed(surface::overlay()));
        t.secondary_foreground = c(text::primary());
        t.button_primary = t.primary;
        t.button_primary_hover = t.primary_hover;
        t.button_primary_active = t.primary_active;
        t.button_primary_foreground = t.primary_foreground;
        t.link = c(accent::base());
        t.link_hover = c(accent::hover());
        t.link_active = c(accent::pressed());

        t.success = c(status::ok());
        t.success_hover = c(status::ok());
        t.success_active = c(status::ok());
        t.success_foreground = c(surface::base());
        t.warning = c(status::warn());
        t.warning_hover = c(status::warn());
        t.warning_active = c(status::warn());
        t.warning_foreground = c(surface::base());
        t.danger = c(status::danger());
        t.danger_hover = c(status::danger());
        t.danger_active = c(status::danger());
        t.danger_foreground = c(surface::base());
        t.info = c(status::info());
        t.info_hover = c(status::info());
        t.info_active = c(status::info());
        t.info_foreground = c(surface::base());

        t.sidebar = c(surface::base());
        t.sidebar_border = c(line::border());
        t.sidebar_foreground = c(text::primary());
        t.sidebar_accent = c(surface::overlay());
        t.sidebar_accent_foreground = c(text::primary());
        t.sidebar_primary = c(accent::base());
        t.sidebar_primary_foreground = c(accent::on());

        t.list_hover = c(surface::overlay());
        t.list_active = c(accent::subtle());
        t.list_active_border = c(accent::base());
        t.list_even = c(surface::panel());
        t.list_head = c(surface::raised());
        t.table = c(surface::panel());
        t.table_hover = c(surface::overlay());
        t.table_active = c(accent::subtle());
        t.table_active_border = c(accent::base());
        t.table_even = c(surface::panel());
        t.table_head = c(surface::raised());
        t.table_head_foreground = c(text::secondary());
        t.table_row_border = c(line::border());

        t.tab = c(surface::panel());
        t.tab_active = c(surface::raised());
        t.tab_active_foreground = c(text::primary());
        t.tab_bar = c(surface::base());
        t.tab_foreground = c(text::secondary());
        t.title_bar = c(surface::base());
        t.title_bar_border = c(line::border());
        t.status_bar = c(surface::base());
        t.status_bar_border = c(line::border());

        t.scrollbar = surface::panel().alpha(0.0);
        t.scrollbar_thumb = line::strong().alpha(0.9);
        t.scrollbar_thumb_hover = c(text::tertiary());
        t.switch = c(switch::track());
        t.switch_thumb = c(switch::thumb());
        t.slider_bar = c(accent::base());
        t.slider_thumb = c(text::primary());
        t.progress_bar = c(accent::base());
        t.notification.max_items = MAX_TOASTS;
        t.skeleton = c(surface::overlay());
        t.drag_border = c(accent::base());
        t.drop_target = accent::base().alpha(0.12);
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
