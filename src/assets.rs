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
        ArrowUpToLine,
        BellOff,
        Boxes,
        ChartColumn,
        Circle,
        CirclePause,
        CircleStop,
        CircleMinus,
        Clock,
        Code,
        Columns2,
        Diamond,
        FolderInput,
        FolderPlus,
        FolderTree,
        GitBranch,
        GitFork,
        MessageCircleQuestionMark,
        GitCommitHorizontal,
        GripVertical,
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
        Shield,
        ShieldAlert,
        SquareKanban,
        SquarePen,
        StickyNote,
        Trash,
        ToggleRight,
        Triangle,
        Unplug,
        Users,
        Blocks,
        Brackets,
        CornerUpLeft,
        Save,
        SaveAll,
        TextCursor,
        Type,
        Bookmark,
        ChevronsRight,
        FoldVertical,
        TextWrap,
        UnfoldVertical,
        Gauge,
        GitPullRequest,
        List,
        Package,
        Puzzle,
        Sparkles,
        Table,
        Smartphone,
        Tablet,
        Gamepad2,
        Zap,
        Eraser,
        ListChecks,
        X,
        Camera,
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
        ListChevronsUpDown,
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
        ArrowUpFromDot,
        Brain,
        FilePen,
        Image,
        ListTodo,
        Paperclip,
        Plug,
        Slash,
        Wrench,
        Bluetooth,
        Clipboard,
        Download,
        Grip,
        Keyboard,
        Lightbulb,
        Link,
        Mic,
        MicOff,
        Monitor,
        MousePointer,
        MoveVertical,
        Music,
        Phone,
        PhoneOff,
        Pointer,
        Power,
        Reply,
        Scissors,
        ScreenShare,
        Signal,
        SkipBack,
        SkipForward,
        Speaker,
        Upload,
        Volume1,
        Volume2,
        VolumeX,
        Wifi,
        SquareDashedText,
        Group,
        Ungroup
    ]
);

macro_rules! material {
    ($($name:literal),* $(,)?) => {
        const MATERIAL: &[(&str, &[u8])] = &[
            $((
                concat!("material/", $name, ".svg"),
                include_bytes!(concat!("../assets/material/", $name, ".svg")),
            )),*
        ];
    };
}

material!(
    "bell",
    "blocks",
    "book-open",
    "bookmark",
    "boxes",
    "chart-column",
    "file",
    "folder",
    "folder-tree",
    "gauge",
    "git-branch",
    "git-pull-request",
    "globe",
    "layers",
    "list",
    "message-square-text",
    "notebook-pen",
    "package",
    "play",
    "puzzle",
    "search",
    "settings",
    "sparkles",
    "square-terminal",
    "star",
    "table",
    "users",
    "zap",
);

pub fn material(icon: &str) -> Option<String> {
    let path = icon.replacen("icons", "material", 1);
    MATERIAL
        .iter()
        .any(|(known, _)| *known == path)
        .then_some(path)
}

pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let own: Option<&'static [u8]> = match path {
            "lattice/mark.svg" => Some(include_bytes!("../assets/mark.svg")),
            _ => MATERIAL
                .iter()
                .find_map(|(known, icon)| (*known == path).then_some(*icon)),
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

    fn missing(from: &Path, folder: &str) -> BTreeSet<String> {
        let named = Regex::new(r"IconName::([A-Z]\w+)").unwrap();
        let word = Regex::new(r"[A-Z][a-z]*|\d+").unwrap();
        let sources = match from.is_dir() {
            true => sources(from),
            false => vec![from.to_owned()],
        };
        sources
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
                    .load(&format!("{folder}/{name}.svg"))
                    .is_ok_and(|icon| icon.is_some())
            })
            .collect()
    }

    #[test]
    fn every_icon_the_app_names_is_inside_it() {
        let missing = missing(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), "icons");
        assert!(missing.is_empty(), "{missing:?}");
    }

    #[test]
    fn every_icon_of_the_side_bar_has_a_material_one() {
        for file in ["src/ui/customised.rs", "src/ui/workspace/custom.rs"] {
            let missing = missing(
                &Path::new(env!("CARGO_MANIFEST_DIR")).join(file),
                "material",
            );
            assert!(missing.is_empty(), "{missing:?}");
        }
    }
}
