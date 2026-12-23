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
        CircleCheck,
        CircleMinus,
        CircleX,
        TriangleAlert,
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
        LayoutGrid,
        ListPlus,
        Lock,
        MessageSquareText,
        NotebookPen,
        Orbit,
        Pin,
        PinOff,
        Presentation,
        RadioTower,
        RotateCcw,
        RotateCcwClock,
        Rows2,
        ScrollText,
        Send,
        ServerCog,
        Shield,
        ShieldAlert,
        Square,
        SquarePen,
        Star,
        Trash,
        Triangle,
        Unplug,
        Users,
        Blocks,
        BookOpen,
        Brackets,
        CornerUpLeft,
        Save,
        TextCursor,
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
        Gamepad2,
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
        FileCheck,
        FileClock,
        FileCode,
        FileCog,
        FileDiff,
        FileImage,
        FileKey,
        FileLock,
        FileMusic,
        FilePlus,
        FolderGit2,
        FileSearch,
        FileSpreadsheet,
        FileTerminal,
        FileVideoCamera,
        ListChevronsDownUp,
        Locate,
        LocateOff,
        Regex,
        ReplaceAll,
        BotMessageSquare,
        ListOrdered,
        FlaskConical,
        ListFilter,
        ZoomIn,
        ZoomOut,
        Bug,
        RedoDot,
        ArrowDownToDot,
        ArrowUpFromDot
    ]
);

pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let own: Option<&'static [u8]> = match path {
            "lattice/mark.svg" => Some(include_bytes!("../assets/mark.svg")),
            "lattice/breakpoint.svg" => Some(include_bytes!("../assets/breakpoint.svg")),
            "lattice/breakpoint-condition.svg" => {
                Some(include_bytes!("../assets/breakpoint-condition.svg"))
            }
            _ => None,
        };
        if let Some(own) = own {
            return Ok(Some(Cow::Borrowed(own)));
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

#[cfg(test)]
mod tests {
    use super::*;
    use regex::Regex;
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::{Path, PathBuf};

    fn sources(folder: &Path) -> Vec<PathBuf> {
        fs::read_dir(folder)
            .unwrap()
            .flat_map(|entry| match entry.unwrap().path() {
                path if path.is_dir() => sources(&path),
                path => vec![path],
            })
            .collect()
    }

    #[test]
    fn every_icon_the_app_names_is_inside_it() {
        let named = Regex::new(r"IconName::([A-Z]\w+)").unwrap();
        let word = Regex::new(r"[A-Z][a-z]*|\d+").unwrap();
        let missing = sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"))
            .into_iter()
            .filter_map(|path| fs::read_to_string(path).ok())
            .flat_map(|source| {
                named
                    .captures_iter(&source)
                    .map(|name| {
                        word.find_iter(&name[1])
                            .map(|part| part.as_str().to_lowercase())
                            .collect::<Vec<_>>()
                            .join("-")
                    })
                    .collect::<Vec<_>>()
            })
            .filter(|name| {
                !AppAssets
                    .load(&format!("icons/{name}.svg"))
                    .is_ok_and(|icon| icon.is_some())
            })
            .collect::<BTreeSet<_>>();
        assert!(missing.is_empty(), "{missing:?}");
    }
}
