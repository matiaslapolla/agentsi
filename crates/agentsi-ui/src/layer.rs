//! The layers of the window: the fixed levels where the overlays draw, above the panes, the
//! dock and the bars.
//!
//! Each overlay of the app goes through [`layer`], so the order holds wherever an overlay sits
//! in the element tree. The root of the window draws the toasts with the window content, so
//! every layer draws above a toast.
use gpui_kit::{AnyElement, IntoElement, deferred};

/// A layer, from below.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    /// The context menus.
    Menu,
    /// The command palette.
    Palette,
    /// The prompt and each Confirm. It can open over the palette.
    Prompt,
}

impl Layer {
    /// Each layer, from below.
    pub const ALL: [Layer; 3] = [Layer::Menu, Layer::Palette, Layer::Prompt];

    /// The draw priority of the layer among the deferred elements of the window.
    pub const fn priority(self) -> usize {
        match self {
            Layer::Menu => 70,
            Layer::Palette => 80,
            Layer::Prompt => 90,
        }
    }
}

// A select or an input popup inside a layer draws at the popup priority of the components,
// so that priority must stay above each layer.
const _: () = assert!(Layer::Prompt.priority() < gpui_kit::base::POPUP_PRIORITY);

/// Draws `element` in `layer`, above the window content and each lower layer.
pub fn layer(layer: Layer, element: impl IntoElement) -> AnyElement {
    deferred(element)
        .with_priority(layer.priority())
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::Layer;

    #[test]
    fn each_layer_draws_above_the_layers_below_it() {
        let priorities: Vec<usize> = Layer::ALL.iter().map(|l| l.priority()).collect();
        assert!(priorities.windows(2).all(|w| w[0] < w[1]), "{priorities:?}");
        let mut sorted = Layer::ALL;
        sorted.sort();
        assert_eq!(
            sorted,
            Layer::ALL,
            "the order of the enum is the draw order"
        );
    }
}
