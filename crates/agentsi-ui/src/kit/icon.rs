use gpui_kit::assets::{Assets as KitAssets, IconName, icon_assets};
use gpui_kit::*;

use super::scale;

/// The icons that a screen can use. Each name says what the icon means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Add,
    Agent,
    Archive,
    Attach,
    Back,
    Book,
    Branch,
    Chart,
    Check,
    Close,
    Copy,
    Detail,
    Done,
    Down,
    Edit,
    Eye,
    EyeOff,
    Failed,
    File,
    Folder,
    Idle,
    Image,
    Info,
    Merge,
    Message,
    More,
    NeedsYou,
    Next,
    Open,
    OpenList,
    Play,
    Running,
    Search,
    Send,
    Settings,
    Sidebar,
    Skip,
    SkipPart,
    Smaller,
    Stop,
    Table,
    Terminal,
    Ticket,
    Trash,
    TryAgain,
    Undo,
    Wider,
}

impl Icon {
    fn name(self) -> IconName {
        match self {
            Icon::Add => IconName::Plus,
            Icon::Agent => IconName::Bot,
            Icon::Archive => IconName::Archive,
            Icon::Attach => IconName::AtSign,
            Icon::Back => IconName::ArrowLeft,
            Icon::Book => IconName::BookOpen,
            Icon::Branch => IconName::GitBranch,
            Icon::Chart => IconName::ChartColumn,
            Icon::Check => IconName::Check,
            Icon::Close => IconName::Close,
            Icon::Copy => IconName::Copy,
            Icon::Detail => IconName::PanelRight,
            Icon::Down => IconName::ArrowDown,
            Icon::Done => IconName::CircleCheck,
            Icon::Edit => IconName::Pencil,
            Icon::Eye => IconName::Eye,
            Icon::EyeOff => IconName::EyeOff,
            Icon::Failed => IconName::CircleX,
            Icon::File => IconName::File,
            Icon::Folder => IconName::Folder,
            Icon::Image => IconName::Image,
            Icon::Idle => IconName::Circle,
            Icon::Info => IconName::Info,
            Icon::Merge => IconName::GitMerge,
            Icon::Message => IconName::MessageSquare,
            Icon::More => IconName::Ellipsis,
            Icon::NeedsYou => IconName::TriangleAlert,
            Icon::Next => IconName::ChevronRight,
            Icon::Open => IconName::ArrowUpRight,
            Icon::OpenList => IconName::ChevronDown,
            Icon::Play => IconName::Play,
            Icon::Running => IconName::CircleDot,
            Icon::Search => IconName::Search,
            Icon::Send => IconName::ArrowUp,
            Icon::Settings => IconName::Settings,
            Icon::Sidebar => IconName::PanelLeft,
            Icon::Skip => IconName::StepForward,
            Icon::SkipPart => IconName::SkipForward,
            Icon::Smaller => IconName::Minimize2,
            Icon::Stop => IconName::Square,
            Icon::Table => IconName::Table,
            Icon::Terminal => IconName::SquareTerminal,
            Icon::Ticket => IconName::Ticket,
            Icon::Trash => IconName::Trash,
            Icon::TryAgain => IconName::RotateCw,
            Icon::Undo => IconName::Undo2,
            Icon::Wider => IconName::Maximize2,
        }
    }

    /// The icon in the color of the text around it, or in `color`.
    pub(super) fn draw(self, small: bool, color: Option<Hsla>) -> Drawn {
        Icon::draw_path(self.path(), small, color)
    }

    pub(super) fn path(self) -> SharedString {
        self.name().path()
    }

    /// The icon at a path of [`Assets`].
    pub(super) fn draw_path(icon: SharedString, small: bool, color: Option<Hsla>) -> Drawn {
        Drawn { icon, small, color }
    }
}

#[derive(IntoElement)]
pub(super) struct Drawn {
    icon: SharedString,
    small: bool,
    color: Option<Hsla>,
}

impl RenderOnce for Drawn {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        svg()
            .path(self.icon)
            .flex_none()
            .size(scale::icon(self.small))
            .text_color(self.color.unwrap_or_else(|| window.text_style().color))
    }
}

icon_assets!(
    OwnIcons,
    [
        Archive,
        ArrowLeft,
        ArrowUpRight,
        AtSign,
        ChartColumn,
        Circle,
        CircleDot,
        GitBranch,
        GitMerge,
        Image,
        Maximize2,
        MessageSquare,
        Minimize2,
        PanelLeft,
        PanelRight,
        SkipForward,
        StepForward,
        Pencil,
        Table,
        Ticket,
        Trash
    ]
);

/// The icons of the kit and of `gpui-component`. An app gives it to `with_assets`.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        match OwnIcons.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => KitAssets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut icons = OwnIcons.list(path)?;
        icons.extend(KitAssets.list(path)?);
        Ok(icons)
    }
}
