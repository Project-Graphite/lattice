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
        Boxes,
        ChartColumn,
        Circle,
        CirclePause,
        CircleStop,
        Clock,
        Code,
        Columns2,
        Diamond,
        Ellipsis,
        FolderPlus,
        FolderTree,
        GitBranch,
        GitCommitHorizontal,
        GripVertical,
        Heart,
        Hexagon,
        House,
        Layers,
        ListPlus,
        Lock,
        MessageSquareText,
        NotebookPen,
        Orbit,
        Pin,
        PinOff,
        RotateCcw,
        Rows2,
        ScrollText,
        Send,
        ServerCog,
        Square,
        SquarePen,
        Star,
        Trash,
        Triangle,
        Unplug,
        Users,
        Blocks,
        BookOpen,
        Bookmark,
        Gauge,
        GitPullRequest,
        Info,
        List,
        Package,
        Puzzle,
        Sparkles,
        Table,
        Tablet,
        Zap,
        RefreshCw,
        Eraser,
        KeyRound,
        ListChecks,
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
        Braces,
        CornerDownLeft,
        GitCompare,
        Hash,
        FileArchive,
        FileBraces,
        FileCode,
        FileCog,
        FileImage,
        FileKey,
        FileLock,
        FileMusic,
        FilePlus,
        FileSearch,
        FileSpreadsheet,
        FileTerminal,
        FileVideoCamera,
        ListChevronsDownUp,
        Locate,
        LocateOff,
        Regex,
        ReplaceAll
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
