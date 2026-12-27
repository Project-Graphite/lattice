use super::{Config, prettier};
use crate::agents::launch::powershell_quoted;
use crate::system::{candidates, is_program};
use serde_json::{Value, json};
use std::env::consts::EXE_SUFFIX;
use std::fs;
use std::path::{Path, PathBuf};

const EDITORS: [(&str, &str); 5] = [
    (".vscode", "VS Code"),
    (".vscode-insiders", "VS Code Insiders"),
    (".cursor", "Cursor"),
    (".windsurf", "Windsurf"),
    (".antigravity", "Antigravity"),
];
const PYTHONS: [&str; 3] = [".venv", "venv", "env"];
const PYTHON_PROGRAMS: &str = if cfg!(windows) { "Scripts" } else { "bin" };
const ENDINGS: [&str; 3] = ["exe", "cmd", "bat"];

#[derive(Clone, Copy)]
enum Way {
    Program(&'static str, &'static [&'static str]),
    Script(&'static str, &'static str),
    Bundled(&'static str, &'static str),
    PowerShell,
    NativeTypeScript,
}

struct Known {
    id: &'static str,
    extra: bool,
    files: &'static [(&'static str, &'static str)],
    roots: &'static [&'static str],
    needs: &'static [&'static str],
    ways: &'static [Way],
    install: &'static str,
}

const PLAIN: Known = Known {
    id: "",
    extra: false,
    files: &[],
    roots: &[],
    needs: &[],
    ways: &[],
    install: "",
};

const SCRIPTED: &[(&str, &str)] = &[
    ("ts", "typescript"),
    ("tsx", "typescriptreact"),
    ("js", "javascript"),
    ("jsx", "javascriptreact"),
    ("mts", "typescript"),
    ("cts", "typescript"),
    ("mjs", "javascript"),
    ("cjs", "javascript"),
];
const PYTHON: &[(&str, &str)] = &[("py", "python"), ("pyi", "python")];
const NODE_ROOTS: &[&str] = &["tsconfig.json", "jsconfig.json", "package.json"];
const PYTHON_ROOTS: &[&str] = &["pyproject.toml", "setup.py", "requirements.txt"];

const KNOWN: &[Known] = &[
    Known {
        id: "rust-analyzer",
        files: &[("rs", "rust")],
        roots: &["Cargo.toml"],
        ways: &[
            Way::Program("rust-analyzer", &[]),
            Way::Bundled("rust-lang.rust-analyzer-", "server/rust-analyzer"),
        ],
        install: "rustup component add rust-analyzer",
        ..PLAIN
    },
    Known {
        id: "typescript",
        files: SCRIPTED,
        roots: NODE_ROOTS,
        ways: &[
            Way::NativeTypeScript,
            Way::Program("vtsls", &["--stdio"]),
            Way::Program("typescript-language-server", &["--stdio"]),
        ],
        install: "npm install -g typescript-language-server typescript",
        ..PLAIN
    },
    Known {
        id: "python",
        files: PYTHON,
        roots: PYTHON_ROOTS,
        ways: &[
            Way::Program("basedpyright-langserver", &["--stdio"]),
            Way::Program("pyright-langserver", &["--stdio"]),
            Way::Program("pylsp", &[]),
        ],
        install: "npm install -g pyright",
        ..PLAIN
    },
    Known {
        id: "ruff",
        extra: true,
        files: PYTHON,
        roots: PYTHON_ROOTS,
        ways: &[Way::Program("ruff", &["server"])],
        install: "pip install ruff",
        ..PLAIN
    },
    Known {
        id: "gopls",
        files: &[("go", "go")],
        roots: &["go.work", "go.mod"],
        ways: &[Way::Program("gopls", &[])],
        install: "go install golang.org/x/tools/gopls@latest",
        ..PLAIN
    },
    Known {
        id: "clangd",
        files: &[
            ("c", "c"),
            ("h", "cpp"),
            ("cpp", "cpp"),
            ("cc", "cpp"),
            ("cxx", "cpp"),
            ("hpp", "cpp"),
        ],
        roots: &["compile_commands.json", "CMakeLists.txt", ".clangd"],
        ways: &[Way::Program("clangd", &[])],
        install: "winget install LLVM.LLVM",
        ..PLAIN
    },
    Known {
        id: "csharp",
        files: &[("cs", "csharp")],
        roots: &["global.json", "Directory.Build.props"],
        ways: &[
            Way::Program("csharp-ls", &[]),
            Way::Program("OmniSharp", &["-lsp"]),
        ],
        install: "dotnet tool install --global csharp-ls",
        ..PLAIN
    },
    Known {
        id: "json",
        files: &[("json", "json"), ("jsonc", "jsonc")],
        roots: &["package.json"],
        ways: &[Way::Program("vscode-json-language-server", &["--stdio"])],
        install: "npm install -g vscode-langservers-extracted",
        ..PLAIN
    },
    Known {
        id: "html",
        files: &[("html", "html"), ("htm", "html")],
        roots: &["package.json"],
        ways: &[Way::Program("vscode-html-language-server", &["--stdio"])],
        install: "npm install -g vscode-langservers-extracted",
        ..PLAIN
    },
    Known {
        id: "css",
        files: &[("css", "css"), ("scss", "scss"), ("less", "less")],
        roots: &["package.json"],
        ways: &[Way::Program("vscode-css-language-server", &["--stdio"])],
        install: "npm install -g vscode-langservers-extracted",
        ..PLAIN
    },
    Known {
        id: "eslint",
        extra: true,
        files: SCRIPTED,
        roots: &["package.json"],
        needs: &[
            "eslint.config.js",
            "eslint.config.mjs",
            "eslint.config.cjs",
            "eslint.config.ts",
            ".eslintrc.json",
            ".eslintrc.js",
            ".eslintrc.cjs",
            ".eslintrc",
        ],
        ways: &[
            Way::Program("vscode-eslint-language-server", &["--stdio"]),
            Way::Script("dbaeumer.vscode-eslint-", "server/out/eslintServer.js"),
        ],
        install: "npm install -g vscode-langservers-extracted",
    },
    Known {
        id: "tailwindcss",
        extra: true,
        files: &[
            ("html", "html"),
            ("css", "css"),
            ("scss", "scss"),
            ("tsx", "typescriptreact"),
            ("jsx", "javascriptreact"),
        ],
        roots: &["package.json"],
        needs: &[
            "tailwind.config.js",
            "tailwind.config.ts",
            "tailwind.config.cjs",
            "tailwind.config.mjs",
            "node_modules/tailwindcss",
        ],
        ways: &[
            Way::Program("tailwindcss-language-server", &["--stdio"]),
            Way::Script("bradlc.vscode-tailwindcss-", "dist/tailwindServer.js"),
        ],
        install: "npm install -g @tailwindcss/language-server",
    },
    Known {
        id: "yaml",
        files: &[("yaml", "yaml"), ("yml", "yaml")],
        ways: &[
            Way::Program("yaml-language-server", &["--stdio"]),
            Way::Script("redhat.vscode-yaml-", "dist/languageserver.js"),
        ],
        install: "npm install -g yaml-language-server",
        ..PLAIN
    },
    Known {
        id: "bash",
        files: &[("sh", "shellscript"), ("bash", "shellscript")],
        ways: &[Way::Program("bash-language-server", &["start"])],
        install: "npm install -g bash-language-server",
        ..PLAIN
    },
    Known {
        id: "powershell",
        files: &[
            ("ps1", "powershell"),
            ("psm1", "powershell"),
            ("psd1", "powershell"),
        ],
        ways: &[Way::PowerShell],
        install: "code --install-extension ms-vscode.powershell",
        ..PLAIN
    },
    Known {
        id: "lua",
        files: &[("lua", "lua")],
        roots: &[".luarc.json"],
        ways: &[
            Way::Program("lua-language-server", &[]),
            Way::Bundled("sumneko.lua-", "server/bin/lua-language-server"),
        ],
        install: "winget install LuaLS.lua-language-server",
        ..PLAIN
    },
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wanted {
    pub id: String,
    pub language: String,
    pub root: PathBuf,
    pub extra: bool,
}

#[derive(Debug, PartialEq)]
pub struct Command {
    pub program: PathBuf,
    pub args: Vec<String>,
}

impl Command {
    pub fn new(program: PathBuf, args: &[&str]) -> Self {
        Self {
            program,
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        }
    }

    pub fn own(command: &[String], near: &Path, folder: &Path, places: &Places) -> Option<Self> {
        let (name, args) = command.split_first()?;
        let given = Path::new(name);
        let program = if given.is_absolute() {
            given.to_owned()
        } else {
            local(name, near, folder, places)?
        };
        Some(Self {
            program,
            args: args.to_vec(),
        })
    }
}

#[derive(Clone)]
pub struct Places {
    pub home: PathBuf,
    pub path: Vec<PathBuf>,
    pub data: PathBuf,
}

impl Places {
    pub fn new(home: PathBuf, data: PathBuf) -> Self {
        let path = std::env::var_os("PATH")
            .map(|path| {
                std::env::split_paths(&path)
                    .filter(|folder| folder.is_absolute())
                    .collect()
            })
            .unwrap_or_default();
        Self { home, path, data }
    }
}

fn root(file: &Path, folder: &Path, marks: &[&str]) -> PathBuf {
    file.ancestors()
        .skip(1)
        .take_while(|at| at.starts_with(folder))
        .filter(|at| marks.iter().any(|mark| at.join(mark).exists()))
        .last()
        .unwrap_or(folder)
        .to_owned()
}

pub fn wanted(file: &Path, folder: &Path, config: &Config) -> Vec<Wanted> {
    let Some(end) = file
        .extension()
        .map(|end| end.to_string_lossy().to_lowercase())
    else {
        return Vec::new();
    };
    let mut found = config
        .servers
        .iter()
        .filter(|(_, own)| own.extensions.contains(&end))
        .map(|(id, _)| Wanted {
            id: id.clone(),
            language: KNOWN
                .iter()
                .flat_map(|known| known.files)
                .find(|(known, _)| *known == end)
                .map_or(end.clone(), |(_, language)| (*language).to_owned()),
            root: folder.to_owned(),
            extra: false,
        })
        .collect::<Vec<_>>();
    let replaced = !found.is_empty();
    for known in KNOWN {
        let Some((_, language)) = known.files.iter().find(|(file, _)| *file == end) else {
            continue;
        };
        if (replaced && !known.extra) || found.iter().any(|wanted| wanted.id == known.id) {
            continue;
        }
        let root = root(file, folder, known.roots);
        let needed = known.needs.is_empty()
            || known
                .needs
                .iter()
                .any(|need| root.join(need).exists() || folder.join(need).exists());
        if needed {
            found.push(Wanted {
                id: known.id.to_owned(),
                language: (*language).to_owned(),
                root,
                extra: known.extra,
            });
        }
    }
    if !found.iter().any(|wanted| wanted.id == prettier::ID)
        && let Some(root) = prettier::project(file, folder, &end)
    {
        found.push(Wanted {
            id: prettier::ID.to_owned(),
            language: end,
            root,
            extra: true,
        });
    }
    found
}

pub fn install(id: &str) -> Option<&'static str> {
    KNOWN
        .iter()
        .find(|known| known.id == id)
        .map(|known| known.install)
}

fn program(name: &str, folders: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    folders
        .into_iter()
        .flat_map(|folder| candidates(&folder, name, &ENDINGS))
        .find(|candidate| is_program(candidate) && !is_empty_rustup_stub(candidate))
}

fn is_empty_rustup_stub(program: &Path) -> bool {
    let analyzer = format!("rust-analyzer{EXE_SUFFIX}");
    let Some(home) = program.ancestors().nth(3).filter(|home| {
        let bundled = home.join(".cargo").join("bin").join(&analyzer);
        program.as_os_str().eq_ignore_ascii_case(bundled)
    }) else {
        return false;
    };
    !fs::read_dir(home.join(".rustup").join("toolchains"))
        .into_iter()
        .flatten()
        .flatten()
        .any(|toolchain| toolchain.path().join("bin").join(&analyzer).is_file())
}

pub fn local(name: &str, root: &Path, folder: &Path, places: &Places) -> Option<PathBuf> {
    let near = root
        .ancestors()
        .take_while(|at| at.starts_with(folder))
        .flat_map(|at| {
            std::iter::once(at.join("node_modules").join(".bin"))
                .chain(PYTHONS.map(|python| at.join(python).join(PYTHON_PROGRAMS)))
        });
    let shared = places.path.iter().cloned().chain([
        places.home.join(".cargo").join("bin"),
        places.home.join("go").join("bin"),
    ]);
    program(name, near.chain(shared))
}

pub fn extensions(prefix: &str, inside: &str, home: &Path) -> Option<PathBuf> {
    EDITORS
        .iter()
        .flat_map(|(editor, _)| fs::read_dir(home.join(editor).join("extensions")))
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let version = name
                .strip_prefix(prefix)?
                .split(['.', '-'])
                .map_while(|part| part.parse::<u64>().ok())
                .collect::<Vec<_>>();
            let mut found = entry.path();
            found.extend(inside.split('/'));
            let modified = fs::metadata(&found).ok()?.modified().ok()?;
            Some((version, modified, found))
        })
        .max()
        .map(|(.., found)| found)
}

pub fn editor_of(program: &Path, home: &Path) -> Option<&'static str> {
    EDITORS
        .iter()
        .find(|(editor, _)| program.starts_with(home.join(editor).join("extensions")))
        .map(|(_, name)| *name)
}

fn native_typescript(root: &Path, folder: &Path) -> Option<Command> {
    root.ancestors()
        .take_while(|at| at.starts_with(folder))
        .find_map(|at| {
            let package = fs::read(
                at.join("node_modules")
                    .join("typescript")
                    .join("package.json"),
            )
            .ok()?;
            let version = serde_json::from_slice::<Value>(&package).ok()?["version"]
                .as_str()?
                .split('.')
                .next()?
                .parse::<u32>()
                .ok()?;
            let program = program("tsc", [at.join("node_modules").join(".bin")])?;
            (version >= 7).then(|| Command::new(program, &["--lsp", "--stdio"]))
        })
}

fn powershell(places: &Places) -> Option<Command> {
    let start = extensions(
        "ms-vscode.powershell-",
        "modules/PowerShellEditorServices/Start-EditorServices.ps1",
        &places.home,
    )?;
    let modules = start.parent()?.parent()?;
    let shell = program("pwsh", places.path.iter().cloned())
        .or_else(|| program("powershell", places.path.iter().cloned()))?;
    let quoted = |path: &Path| powershell_quoted(&path.to_string_lossy());
    let script = format!(
        "& {} -BundledModulesPath {} -LogPath {} -SessionDetailsPath {} -FeatureFlags @() -AdditionalModules @() -HostName Lattice -HostProfileId lattice -HostVersion 1.0.0 -Stdio -LogLevel Warning",
        quoted(&start),
        quoted(modules),
        quoted(&places.data.join("powershell-services")),
        quoted(&places.data.join("powershell-services.json")),
    );
    Some(Command::new(
        shell,
        &[
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &script,
        ],
    ))
}

pub fn command(
    wanted: &Wanted,
    folder: &Path,
    places: &Places,
    config: &Config,
) -> Option<Command> {
    if let Some(own) = config.servers.get(&wanted.id)
        && !own.command.is_empty()
    {
        return Command::own(&own.command, &wanted.root, folder, places);
    }
    let node = || program("node", places.path.iter().cloned());
    if wanted.id == prettier::ID {
        return Some(prettier::command(node()?, &wanted.root));
    }
    let known = KNOWN.iter().find(|known| known.id == wanted.id)?;
    known.ways.iter().find_map(|way| match *way {
        Way::Program(name, args) => Some(Command::new(
            local(name, &wanted.root, folder, places)?,
            args,
        )),
        Way::Script(prefix, inside) => {
            let script = extensions(prefix, inside, &places.home)?;
            Some(Command::new(
                node()?,
                &[&script.to_string_lossy(), "--stdio"],
            ))
        }
        Way::Bundled(prefix, inside) => {
            let inside = format!("{inside}{EXE_SUFFIX}");
            Some(Command::new(
                extensions(prefix, &inside, &places.home)?,
                &[],
            ))
        }
        Way::PowerShell => powershell(places),
        Way::NativeTypeScript => native_typescript(&wanted.root, folder),
    })
}

pub fn configuration(id: &str, root: &Path) -> Value {
    match id {
        "eslint" => json!({
            "validate": "on",
            "run": "onType",
            "nodePath": null,
            "rulesCustomizations": [],
            "problems": {},
            "experimental": {},
            "codeActionOnSave": { "mode": "all" },
            "workingDirectory": { "mode": "location" },
            "workspaceFolder": {
                "uri": super::text::uri(root),
                "name": crate::files::name(root),
            },
        }),
        "rust-analyzer" => json!({ "rust-analyzer": { "lens": { "references": {
            "adt": { "enable": true },
            "enumVariant": { "enable": true },
            "method": { "enable": true },
            "trait": { "enable": true },
        } } } }),
        "typescript" => {
            let counted = json!({
                "referencesCodeLens": { "enabled": true },
                "implementationsCodeLens": { "enabled": true },
            });
            json!({ "typescript": counted, "javascript": counted })
        }
        _ => Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lsp::Own;

    fn put(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
        #[cfg(unix)]
        fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }

    #[test]
    fn a_server_is_found_by_its_full_place_and_never_beside_the_files() {
        let base = std::env::temp_dir().join(format!("lattice-full-place-{}", std::process::id()));
        let (folder, bin) = (base.join("project"), base.join("bin"));
        let analyzer = format!("rust-analyzer{EXE_SUFFIX}");
        put(&folder.join("Cargo.toml"));
        put(&folder.join("inner").join("Cargo.toml"));
        let file = folder.join("inner").join("src").join("main.rs");
        put(&file);
        put(&folder.join(&analyzer));
        put(&folder.join("inner").join("src").join("rust-analyzer.cmd"));
        let home = base.join("home");
        let places = Places {
            home: home.clone(),
            path: vec![home.join(".cargo").join("bin"), bin.clone()],
            data: base.clone(),
        };
        let config = Config::default();
        let found = wanted(&file, &folder, &config);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].root, folder);
        assert_eq!(command(&found[0], &folder, &places, &config), None);
        put(&home.join(".cargo").join("bin").join(&analyzer));
        assert_eq!(command(&found[0], &folder, &places, &config), None);
        put(&bin.join(&analyzer));
        assert_eq!(
            command(&found[0], &folder, &places, &config)
                .unwrap()
                .program,
            bin.join(&analyzer)
        );
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn prettier_joins_only_where_it_is_installed_and_the_project_chose_it() {
        let folder = std::env::temp_dir().join(format!("lattice-joins-{}", std::process::id()));
        let inner = folder.join("packages").join("inner");
        let installed = |at: &Path, name| at.join("node_modules").join(name).join("package.json");
        let root = |file: &str| {
            wanted(&inner.join(file), &folder, &Config::default())
                .into_iter()
                .find(|wanted| wanted.id == prettier::ID)
                .map(|wanted| wanted.root)
        };
        put(&installed(&folder, "prettier"));
        assert_eq!(root("a.md"), None);
        fs::write(folder.join("package.json"), r#"{ "devDependencies": {} }"#).unwrap();
        assert_eq!(root("a.md"), None);
        fs::write(
            folder.join("package.json"),
            r#"{ "devDependencies": { "prettier": "3" } }"#,
        )
        .unwrap();
        assert_eq!(root("a.md"), Some(folder.clone()));
        assert_eq!(root("a.rs"), None);
        assert_eq!(root("a.svelte"), None);
        put(&installed(&folder, "prettier-plugin-svelte"));
        assert_eq!(root("a.svelte"), Some(folder.clone()));
        put(&installed(&inner, "prettier"));
        assert_eq!(root("a.md"), Some(inner.clone()));
        fs::remove_file(folder.join("package.json")).unwrap();
        assert_eq!(root("a.md"), None);
        put(&inner.join(".prettierrc.json"));
        assert_eq!(root("a.md"), Some(inner.clone()));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn linters_join_only_where_the_project_uses_them_and_settings_add_servers() {
        let folder = std::env::temp_dir().join(format!("lattice-linters-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("app.tsx");
        let ids = |config: &Config| {
            wanted(&file, &folder, config)
                .into_iter()
                .map(|wanted| wanted.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&Config::default()), ["typescript"]);
        put(&folder.join("eslint.config.mjs"));
        assert_eq!(ids(&Config::default()), ["typescript", "eslint"]);
        let mut config = Config::default();
        config.servers.insert(
            "mine".to_owned(),
            Own {
                command: vec!["mine".to_owned()],
                extensions: vec!["tsx".to_owned()],
            },
        );
        assert_eq!(ids(&config), ["mine", "eslint"]);
        fs::remove_dir_all(folder).unwrap();
    }
}
