use gpui_kit::assets::{Assets, icon_assets};
use gpui_kit::{AssetSource, Result, SharedString};
use std::borrow::Cow;

icon_assets!(
    Extra,
    [
        AppWindow,
        Archive,
        ArchiveRestore,
        ArrowDownToLine,
        ArrowUpFromLine,
        BellOff,
        ChartColumn,
        CirclePause,
        CircleStop,
        Clock,
        Code,
        Columns2,
        FolderPlus,
        FolderTree,
        GitBranch,
        GitCommitHorizontal,
        GripVertical,
        Hexagon,
        House,
        Layers,
        Lock,
        MessageSquareText,
        NotebookPen,
        Orbit,
        Pin,
        PinOff,
        RotateCcw,
        Rows2,
        ScrollText,
        ServerCog,
        SquarePen,
        Trash,
        Unplug,
        Eraser,
        KeyRound,
        ListChecks,
        Package,
        Table,
        Terminal,
        Wrench,
        X,
        Camera,
        ChevronDown,
        ChevronUp,
        ChevronRight,
        EllipsisVertical,
        EyeOff,
        Printer,
        Star
    ]
);

pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == "lattice/mark.svg" {
            return Ok(Some(Cow::Borrowed(include_bytes!("../assets/mark.svg"))));
        }
        match Extra.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut icons = Extra.list(path)?;
        icons.extend(Assets.list(path)?);
        Ok(icons)
    }
}
