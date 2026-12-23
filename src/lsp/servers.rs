use super::Config;
use crate::agents::launch::quoted;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

const EDITORS: [&str; 5] = [
    ".vscode",
    ".vscode-insiders",
    ".cursor",
    ".windsurf",
    ".antigravity",
];
const PYTHONS: [&str; 3] = [".venv", "venv", "env"];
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
        extra: false,
        files: &[("rs", "rust")],
        roots: &["Cargo.toml"],
        needs: &[],
        ways: &[
            Way::Program("rust-analyzer", &[]),
            Way::Bundled("rust-lang.rust-analyzer-", r"server\rust-analyzer.exe"),
        ],
        install: "rustup component add rust-analyzer",
    },
    Known {
        id: "typescript",
        extra: false,
        files: SCRIPTED,
        roots: NODE_ROOTS,
        needs: &[],
        ways: &[
            Way::NativeTypeScript,
            Way::Program("vtsls", &["--stdio"]),
            Way::Program("typescript-language-server", &["--stdio"]),
        ],
        install: "npm install -g typescript-language-server typescript",
    },
    Known {
        id: "python",
        extra: false,
        files: PYTHON,
        roots: PYTHON_ROOTS,
        needs: &[],
        ways: &[
            Way::Program("basedpyright-langserver", &["--stdio"]),
            Way::Program("pyright-langserver", &["--stdio"]),
            Way::Program("pylsp", &[]),
        ],
        install: "npm install -g pyright",
    },
    Known {
        id: "ruff",
        extra: true,
        files: PYTHON,
        roots: PYTHON_ROOTS,
        needs: &[],
        ways: &[Way::Program("ruff", &["server"])],
        install: "pip install ruff",
    },
    Known {
        id: "gopls",
        extra: false,
        files: &[("go", "go")],
        roots: &["go.work", "go.mod"],
        needs: &[],
        ways: &[Way::Program("gopls", &[])],
        install: "go install golang.org/x/tools/gopls@latest",
    },
    Known {
        id: "clangd",
        extra: false,
        files: &[
            ("c", "c"),
            ("h", "cpp"),
            ("cpp", "cpp"),
            ("cc", "cpp"),
            ("cxx", "cpp"),
            ("hpp", "cpp"),
        ],
        roots: &["compile_commands.json", "CMakeLists.txt", ".clangd"],
        needs: &[],
        ways: &[Way::Program("clangd", &[])],
        install: "winget install LLVM.LLVM",
    },
    Known {
        id: "csharp",
        extra: false,
        files: &[("cs", "csharp")],
        roots: &["global.json", "Directory.Build.props"],
        needs: &[],
        ways: &[
            Way::Program("csharp-ls", &[]),
            Way::Program("OmniSharp", &["-lsp"]),
        ],
        install: "dotnet tool install --global csharp-ls",
    },
    Known {
        id: "json",
        extra: false,
        files: &[("json", "json"), ("jsonc", "jsonc")],
        roots: &["package.json"],
        needs: &[],
        ways: &[Way::Program("vscode-json-language-server", &["--stdio"])],
        install: "npm install -g vscode-langservers-extracted",
    },
    Known {
        id: "html",
        extra: false,
        files: &[("html", "html"), ("htm", "html")],
        roots: &["package.json"],
        needs: &[],
        ways: &[Way::Program("vscode-html-language-server", &["--stdio"])],
        install: "npm install -g vscode-langservers-extracted",
    },
    Known {
        id: "css",
        extra: false,
        files: &[("css", "css"), ("scss", "scss"), ("less", "less")],
        roots: &["package.json"],
        needs: &[],
        ways: &[Way::Program("vscode-css-language-server", &["--stdio"])],
        install: "npm install -g vscode-langservers-extracted",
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
            Way::Script("dbaeumer.vscode-eslint-", r"server\out\eslintServer.js"),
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
            r"node_modules\tailwindcss",
        ],
        ways: &[
            Way::Program("tailwindcss-language-server", &["--stdio"]),
            Way::Script("bradlc.vscode-tailwindcss-", r"dist\tailwindServer.js"),
        ],
        install: "npm install -g @tailwindcss/language-server",
    },
    Known {
        id: "yaml",
        extra: false,
        files: &[("yaml", "yaml"), ("yml", "yaml")],
        roots: &[],
        needs: &[],
        ways: &[
            Way::Program("yaml-language-server", &["--stdio"]),
            Way::Script("redhat.vscode-yaml-", r"dist\languageserver.js"),
        ],
        install: "npm install -g yaml-language-server",
    },
    Known {
        id: "bash",
        extra: false,
        files: &[("sh", "shellscript"), ("bash", "shellscript")],
        roots: &[],
        needs: &[],
        ways: &[Way::Program("bash-language-server", &["start"])],
        install: "npm install -g bash-language-server",
    },
    Known {
        id: "powershell",
        extra: false,
        files: &[
            ("ps1", "powershell"),
            ("psm1", "powershell"),
            ("psd1", "powershell"),
        ],
        roots: &[],
        needs: &[],
        ways: &[Way::PowerShell],
        install: "code --install-extension ms-vscode.powershell",
    },
    Known {
        id: "lua",
        extra: false,
        files: &[("lua", "lua")],
        roots: &[".luarc.json"],
        needs: &[],
        ways: &[
            Way::Program("lua-language-server", &[]),
            Way::Bundled("sumneko.lua-", r"server\bin\lua-language-server.exe"),
        ],
        install: "winget install LuaLS.lua-language-server",
    },
];

#[derive(Clone, Debug, PartialEq)]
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
        .flat_map(|folder| ENDINGS.map(|end| folder.join(format!("{name}.{end}"))))
        .find(|candidate| candidate.is_file() && !is_empty_rustup_stub(candidate))
}

fn is_empty_rustup_stub(program: &Path) -> bool {
    let Some(home) = program
        .to_string_lossy()
        .to_lowercase()
        .strip_suffix(r"\.cargo\bin\rust-analyzer.exe")
        .map(PathBuf::from)
    else {
        return false;
    };
    !fs::read_dir(home.join(r".rustup\toolchains"))
        .into_iter()
        .flatten()
        .flatten()
        .any(|toolchain| toolchain.path().join(r"bin\rust-analyzer.exe").is_file())
}

fn local(name: &str, root: &Path, folder: &Path, places: &Places) -> Option<PathBuf> {
    let near = root
        .ancestors()
        .take_while(|at| at.starts_with(folder))
        .flat_map(|at| {
            std::iter::once(at.join(r"node_modules\.bin"))
                .chain(PYTHONS.map(|python| at.join(python).join("Scripts")))
        });
    let shared = places
        .path
        .iter()
        .cloned()
        .chain([places.home.join(r".cargo\bin"), places.home.join(r"go\bin")]);
    program(name, near.chain(shared))
}

fn extensions(prefix: &str, inside: &str, home: &Path) -> Option<PathBuf> {
    EDITORS
        .iter()
        .flat_map(|editor| fs::read_dir(home.join(editor).join("extensions")))
        .flatten()
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(prefix))
        .filter_map(|entry| {
            let found = entry.path().join(inside);
            Some((fs::metadata(&found).ok()?.modified().ok()?, found))
        })
        .max()
        .map(|(_, found)| found)
}

fn native_typescript(root: &Path, folder: &Path) -> Option<Command> {
    root.ancestors()
        .take_while(|at| at.starts_with(folder))
        .find_map(|at| {
            let package = fs::read(at.join(r"node_modules\typescript\package.json")).ok()?;
            let version = serde_json::from_slice::<Value>(&package).ok()?["version"]
                .as_str()?
                .split('.')
                .next()?
                .parse::<u32>()
                .ok()?;
            let program = program("tsc", [at.join(r"node_modules\.bin")])?;
            (version >= 7).then(|| Command {
                program,
                args: vec!["--lsp".to_owned(), "--stdio".to_owned()],
            })
        })
}

fn powershell(places: &Places) -> Option<Command> {
    let start = extensions(
        "ms-vscode.powershell-",
        r"modules\PowerShellEditorServices\Start-EditorServices.ps1",
        &places.home,
    )?;
    let modules = start.parent()?.parent()?;
    let shell = program("pwsh", places.path.iter().cloned())
        .or_else(|| program("powershell", places.path.iter().cloned()))?;
    let quoted = |path: &Path| quoted(&path.to_string_lossy());
    let script = format!(
        "& {} -BundledModulesPath {} -LogPath {} -SessionDetailsPath {} -FeatureFlags @() -AdditionalModules @() -HostName Lattice -HostProfileId lattice -HostVersion 1.0.0 -Stdio -LogLevel Warning",
        quoted(&start),
        quoted(modules),
        quoted(&places.data.join("powershell-services")),
        quoted(&places.data.join("powershell-services.json")),
    );
    Some(Command {
        program: shell,
        args: [
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
        ]
        .map(str::to_owned)
        .into_iter()
        .chain([script])
        .collect(),
    })
}

pub fn command(
    wanted: &Wanted,
    folder: &Path,
    places: &Places,
    config: &Config,
) -> Option<Command> {
    if let Some((name, args)) = config
        .servers
        .get(&wanted.id)
        .and_then(|own| own.command.split_first())
    {
        let given = Path::new(name);
        let found = if given.is_absolute() {
            Some(given.to_owned())
        } else {
            local(name, &wanted.root, folder, places)
        };
        return found.map(|program| Command {
            program,
            args: args.to_vec(),
        });
    }
    let known = KNOWN.iter().find(|known| known.id == wanted.id)?;
    known.ways.iter().find_map(|way| match *way {
        Way::Program(name, args) => {
            local(name, &wanted.root, folder, places).map(|program| Command {
                program,
                args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            })
        }
        Way::Script(prefix, inside) => {
            let script = extensions(prefix, inside, &places.home)?;
            Some(Command {
                program: program("node", places.path.iter().cloned())?,
                args: vec![script.to_string_lossy().into_owned(), "--stdio".to_owned()],
            })
        }
        Way::Bundled(prefix, inside) => {
            extensions(prefix, inside, &places.home).map(|program| Command {
                program,
                args: Vec::new(),
            })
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
    }

    #[test]
    fn a_server_is_found_by_its_full_place_and_never_beside_the_files() {
        let base = std::env::temp_dir().join(format!("lattice-servers-{}", std::process::id()));
        let (folder, bin) = (base.join("project"), base.join("bin"));
        put(&folder.join("Cargo.toml"));
        put(&folder.join(r"inner\Cargo.toml"));
        let file = folder.join(r"inner\src\main.rs");
        put(&file);
        put(&folder.join("rust-analyzer.exe"));
        put(&folder.join(r"inner\src\rust-analyzer.cmd"));
        let home = base.join("home");
        let places = Places {
            home: home.clone(),
            path: vec![home.join(r".cargo\bin"), bin.clone()],
            data: base.clone(),
        };
        let config = Config::default();
        let found = wanted(&file, &folder, &config);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].root, folder);
        assert_eq!(command(&found[0], &folder, &places, &config), None);
        put(&home.join(r".cargo\bin\rust-analyzer.exe"));
        assert_eq!(command(&found[0], &folder, &places, &config), None);
        put(&bin.join("rust-analyzer.exe"));
        assert_eq!(
            command(&found[0], &folder, &places, &config)
                .unwrap()
                .program,
            bin.join("rust-analyzer.exe")
        );
        fs::remove_dir_all(base).unwrap();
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
