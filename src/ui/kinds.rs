use super::icon;
use crate::settings::{Colour, FileIcons};
use crate::shades::{contrast, far_from, mix};
use crate::theme::ink;
use gpui_kit::assets::IconName;
use gpui_kit::component::h_flex;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use regex::{Captures, Regex};
use std::cell::Cell;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, LazyLock};

const LEAST_CONTRAST: f32 = 2.;

type Table = HashMap<&'static str, &'static str>;

static NAMES: LazyLock<HashMap<&'static str, Table>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/file-icons/names.json"))
        .expect("the names of the file icons are valid")
});

static PICTURES: LazyLock<Table> = LazyLock::new(|| {
    include_str!("../../assets/file-icons/pictures.txt")
        .lines()
        .filter_map(|line| line.split_once(' '))
        .collect()
});

static HEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"#[0-9a-fA-F]{6}\b").expect("the pattern is valid"));

thread_local! {
    static SHOWN: Cell<FileIcons> = const { Cell::new(FileIcons::Usual) };
}

pub fn set(icons: FileIcons, cx: &mut App) {
    if SHOWN.replace(icons) != icons {
        cx.refresh_windows();
    }
}

pub fn are_coloured() -> bool {
    SHOWN.get() == FileIcons::Material
}

fn lowered(path: Option<&Path>) -> String {
    path.and_then(Path::file_name)
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn undecorated(name: &str) -> &str {
    name.trim_start_matches(['.', '_', '-'])
        .trim_end_matches('_')
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FileIcon {
    usual: IconName,
    picture: &'static str,
    is_open: bool,
}

pub fn file_icon(path: &Path) -> FileIcon {
    let name = lowered(Some(path));
    let within = format!("{}/{name}", lowered(path.parent()));
    let find = |table: &str, name: &str| NAMES[table].get(name).copied();
    let picture = find("names", &within)
        .or_else(|| find("names", &name))
        .or_else(|| {
            name.match_indices('.')
                .find_map(|(at, _)| find("endings", &name[at + 1..]))
        });
    FileIcon {
        usual: usual(&name),
        picture: picture.unwrap_or("file"),
        is_open: false,
    }
}

pub fn folder_icon(path: &Path, is_open: bool) -> FileIcon {
    let name = lowered(Some(path));
    let within = format!("{}/{name}", lowered(path.parent()));
    let picture = [&within, &name]
        .into_iter()
        .find_map(|name| NAMES["folders"].get(undecorated(name)).copied());
    FileIcon {
        usual: match name.as_str() {
            ".agents" => IconName::Bot,
            ".archive" => IconName::Archive,
            _ if is_open => IconName::FolderOpen,
            _ => IconName::Folder,
        },
        picture: picture.unwrap_or("folder"),
        is_open,
    }
}

impl FileIcon {
    pub fn mark(self, size: f32, colour: Option<Hsla>) -> FileMark {
        FileMark {
            icon: self,
            size,
            colour,
            set: SHOWN.get(),
            is_dimmed: false,
        }
    }

    pub fn only_coloured(self, size: f32) -> Option<FileMark> {
        are_coloured().then(|| self.mark(size, None))
    }

    pub fn menu_item(self, name: String) -> PopupMenuItem {
        if !are_coloured() {
            return PopupMenuItem::new(name).icon(icon(self.usual, 13.));
        }
        let name = SharedString::from(name);
        let label = name.clone();
        PopupMenuItem::element(move |_, _| {
            h_flex()
                .min_w_0()
                .gap_1()
                .child(self.mark(13., None))
                .child(div().min_w_0().truncate().child(name.clone()))
        })
        .accessibility_label(label)
    }
}

#[derive(IntoElement)]
pub struct FileMark {
    icon: FileIcon,
    size: f32,
    colour: Option<Hsla>,
    set: FileIcons,
    is_dimmed: bool,
}

impl FileMark {
    pub fn of(self, set: FileIcons) -> Self {
        Self { set, ..self }
    }

    pub fn dimmed(self, is_dimmed: bool) -> Self {
        Self { is_dimmed, ..self }
    }
}

impl RenderOnce for FileMark {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.set == FileIcons::Usual {
            return icon(self.icon.usual, self.size)
                .when_some(self.colour, |this, colour| this.text_color(colour))
                .into_any_element();
        }
        let scale = window.scale_factor();
        let drawn = if self.size < 13. { 14. } else { 16. };
        let side = (drawn * scale).round();
        let spare = (self.size - drawn) / 2.;
        let wanted = Wanted {
            picture: self.icon.picture,
            is_open: self.icon.is_open,
            behind: u32::from(Rgba::from(ink(cx).background)) >> 8,
            side: side as i32,
        };
        img(move |window: &mut Window, cx: &mut App| window.use_asset::<Drawing>(&wanted, cx))
            .size(px(side / scale))
            .mt(px(spare.ceil()))
            .ml(px(spare.ceil()))
            .mb(px(spare.floor()))
            .mr(px(spare.floor()))
            .flex_shrink_0()
            .object_fit(ObjectFit::Fill)
            .when(self.is_dimmed, |this| this.opacity(0.6))
            .into_any_element()
    }
}

#[derive(Clone, Hash)]
struct Wanted {
    picture: &'static str,
    is_open: bool,
    behind: u32,
    side: i32,
}

enum Drawing {}

impl Asset for Drawing {
    type Source = Wanted;
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    fn load(wanted: Wanted, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        async move {
            let is_light = far_from(wanted.behind) == 0;
            let source = source(wanted.picture, wanted.is_open, is_light);
            let drawing = renderer.parse_svg(readable(source, wanted.behind).as_bytes())?;
            let side = DevicePixels(wanted.side);
            Ok(renderer.render_parsed(&drawing, SvgSize::ExactSize(size(side, side)))?)
        }
    }
}

fn source(picture: &str, is_open: bool, is_light: bool) -> &'static str {
    let name = format!("{picture}{}", if is_open { "-open" } else { "" });
    let light = is_light.then(|| PICTURES.get(format!("{name}_light").as_str()));
    light.flatten().unwrap_or_else(|| &PICTURES[name.as_str()])
}

fn colour(hex: &str) -> u32 {
    Colour::read(hex).expect("the pattern finds colours").0
}

fn readable(source: &str, behind: u32) -> String {
    let far = far_from(behind);
    let colours = HEX
        .find_iter(source)
        .map(|found| colour(found.as_str()))
        .collect::<Vec<_>>();
    let share = (0..=20)
        .map(|step| step as f32 / 20.)
        .find(|&share| {
            colours
                .iter()
                .any(|&colour| contrast(mix(colour, far, share), behind) >= LEAST_CONTRAST)
        })
        .unwrap_or_default();
    HEX.replace_all(source, |found: &Captures| {
        format!("#{:06X}", mix(colour(&found[0]), far, share))
    })
    .into_owned()
}

fn usual(name: &str) -> IconName {
    if name.starts_with(".env") {
        return IconName::FileKey;
    }
    if name.ends_with(".lock") || name.ends_with("-lock.json") {
        return IconName::FileLock;
    }
    let Some((stem, end)) = name.rsplit_once('.') else {
        return IconName::File;
    };
    match end {
        "rs" | "js" | "mjs" | "cjs" | "ts" | "jsx" | "tsx" | "py" | "cs" | "go" | "java" | "kt"
        | "c" | "h" | "cpp" | "hpp" | "rb" | "php" | "swift" | "lua" | "sql" | "html" | "htm"
        | "css" | "scss" | "vue" | "svelte" => IconName::FileCode,
        "json" | "jsonc" | "yaml" | "yml" | "toml" | "xml" => IconName::FileBraces,
        "md" | "mdx" | "markdown" | "txt" | "log" | "pdf" | "docx" | "docm" | "dotx" | "dotm"
        | "doc" => IconName::FileText,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "svg" => IconName::FileImage,
        "zip" | "7z" | "rar" | "tar" | "gz" => IconName::FileArchive,
        "ps1" | "sh" | "bat" | "cmd" => IconName::FileTerminal,
        "csv" | "tsv" | "xlsx" | "xlsm" | "xltx" | "xltm" | "xls" => IconName::FileSpreadsheet,
        "pptx" | "pptm" | "potx" | "potm" | "ppsx" | "ppsm" | "ppt" => IconName::Presentation,
        "mp4" | "mov" | "webm" | "mkv" => IconName::FileVideoCamera,
        "mp3" | "wav" | "flac" | "ogg" => IconName::FileMusic,
        "pem" | "key" | "pfx" | "crt" => IconName::FileKey,
        "ini" | "cfg" | "conf" | "config" => IconName::FileCog,
        _ if stem.is_empty() => IconName::FileCog,
        _ => IconName::File,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::TestAppContext;
    use std::prelude::v1::test;

    fn file(path: &str) -> &'static str {
        file_icon(Path::new(path)).picture
    }

    fn folder(path: &str) -> &'static str {
        folder_icon(Path::new(path), false).picture
    }

    #[test]
    fn a_whole_name_goes_before_an_ending_and_a_long_ending_before_a_short_one() {
        for (path, picture) in [
            ("orchard/package.json", "nodejs"),
            ("orchard/hinges.json", "json"),
            ("Dockerfile", "docker"),
            (".gitignore", "git"),
            ("Cargo.toml", "toml"),
            ("README.md", "readme"),
            ("notes.md", "markdown"),
            ("gate.ts", "typescript"),
            ("gate.d.ts", "typescript-def"),
            ("gate.test.ts", "test-ts"),
            ("gate.old.test.ts", "test-ts"),
            (".github/dependabot.yml", "dependabot"),
        ] {
            assert_eq!(file(path), picture, "{path}");
        }
    }

    #[test]
    fn a_folder_has_its_own_picture_open_and_closed() {
        for (path, picture) in [
            ("orchard/src", "folder-src"),
            ("docs", "folder-docs"),
            ("tests", "folder-test"),
            ("__tests__", "folder-test"),
            ("node_modules", "folder-node"),
            (".github", "folder-github"),
            (".github/workflows", "folder-gh-workflows"),
        ] {
            assert_eq!(folder(path), picture, "{path}");
            assert_ne!(source(picture, true, false), source(picture, false, false));
        }
        let usual = |is_open| folder_icon(Path::new("src"), is_open).usual;
        assert_eq!(
            [usual(false), usual(true)],
            [IconName::Folder, IconName::FolderOpen]
        );
    }

    #[test]
    fn an_unknown_name_gets_the_plain_picture_and_capitals_do_not_matter() {
        assert_eq!([file("gate.hinge"), file("gate"), file("")], ["file"; 3]);
        assert_eq!([folder("orchard"), folder("__"), folder("")], ["folder"; 3]);
        assert_eq!(file("GATE.RS"), "rust");
        assert_eq!(file("PACKAGE.JSON"), "nodejs");
        assert_eq!(folder("SRC"), "folder-src");
        assert_eq!(file_icon(Path::new("GATE.RS")).usual, IconName::FileCode);
    }

    #[test]
    fn what_lattice_opens_has_a_picture_of_its_own() {
        for name in "rs js mjs cjs jsx ts mts cts tsx py pyi cs csx csproj sln kt kts gradle c h cc \
            cpp hpp go java rb php swift lua sql prisma html css scss vue svelte json jsonc yaml yml \
            toml xml md mdx txt log pdf docx docm dotx dotm xlsx xlsm xltx xltm csv tsv pptx pptm \
            potx potm ppsx ppsm png jpg gif webp ico svg zip 7z gz ps1 psm1 psd1 sh bat cmd mp4 mp3 \
            pem key pfx crt ini cfg conf diff patch cmake mk ipynb"
            .split_whitespace()
        {
            assert_ne!(file(&format!("gate.{name}")), "file", "{name}");
        }
        for name in "docker-compose.yml Chart.yaml values.yaml kustomization.yaml Makefile \
            CMakeLists.txt .env .editorconfig .bashrc AGENTS.md CLAUDE.md"
            .split_whitespace()
        {
            assert_ne!(file(name), "file", "{name}");
        }
    }

    #[test]
    fn a_light_background_has_its_own_pictures_where_the_set_has_them() {
        assert_ne!(source("toml", false, true), source("toml", false, false));
        assert_ne!(
            source("folder-jinja", true, true),
            source("folder-jinja", true, false)
        );
        assert_eq!(source("rust", false, true), source("rust", false, false));
    }

    #[test]
    fn every_name_has_its_picture() {
        for table in ["names", "endings"] {
            for picture in NAMES[table].values() {
                assert!(PICTURES.contains_key(picture), "{picture}");
            }
        }
        for picture in NAMES["folders"].values().chain([&"folder"]) {
            assert!(PICTURES.contains_key(picture), "{picture}");
            let open = format!("{picture}-open");
            assert!(PICTURES.contains_key(open.as_str()), "{open}");
        }
        assert!(PICTURES.contains_key("file"));
    }

    #[test]
    fn a_picture_is_readable_on_every_background_and_unchanged_where_it_already_is() {
        for behind in [0xFF_FFFF, 0xDA_DBD9, 0xF3_EADA, 0x34_373B, 0x00_0000] {
            for name in PICTURES.keys().filter(|name| !name.ends_with("_light")) {
                let drawn = readable(source(name, false, far_from(behind) == 0), behind);
                let clearest = HEX
                    .find_iter(&drawn)
                    .map(|found| contrast(colour(found.as_str()), behind))
                    .fold(0., f32::max);
                assert!(clearest >= LEAST_CONTRAST, "{name} on {behind:06X}");
            }
        }
        let json = source("json", false, false);
        assert!(readable(json, 0x1E_1E22).eq_ignore_ascii_case(json));
        assert!(!readable(json, 0xFF_FFFF).eq_ignore_ascii_case(json));
    }

    #[gpui_kit::test]
    fn every_picture_draws_at_the_exact_size_of_every_scale(cx: &mut TestAppContext) {
        let renderer = cx.update(|cx| cx.svg_renderer());
        for (at, (name, source)) in PICTURES.iter().enumerate() {
            let side = DevicePixels([16, 20, 24, 32][at % 4]);
            let drawing = renderer.parse_svg(source.as_bytes()).unwrap();
            let size = size(side, side);
            let image = renderer
                .render_parsed(&drawing, SvgSize::ExactSize(size))
                .unwrap();
            assert_eq!(image.size(0), size, "{name}");
            let (pixels, _) = image.as_bytes(0).unwrap().as_chunks::<4>();
            assert!(pixels.iter().any(|[.., opacity]| *opacity > 0), "{name}");
        }
    }
}
