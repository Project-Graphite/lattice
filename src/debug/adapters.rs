use super::Config;
use super::client::{Connection, Event};
use crate::lsp::process::{self, Running};
use crate::lsp::servers::{Command, Places, extensions, local};
use crate::mailbox::Mailbox;
use crate::system::Quietly as _;
use serde_json::{Value, json};
use std::env::consts::EXE_SUFFIX;
use std::io;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::thread;

const PORT: &str = "{port}";

enum Way {
    Program(&'static str, &'static [&'static str]),
    Bundled(&'static str, &'static str, &'static [&'static str]),
    Debugpy,
}

struct Known {
    kinds: &'static [&'static str],
    language: &'static str,
    ways: &'static [Way],
    install: &'static str,
}

const KNOWN: &[Known] = &[
    Known {
        kinds: &["debugpy", "python"],
        language: "Python",
        ways: &[Way::Debugpy],
        install: "pip install debugpy",
    },
    Known {
        kinds: &["pwa-node", "node"],
        language: "JavaScript",
        ways: &[Way::Program("js-debug-adapter", &[PORT, "127.0.0.1"])],
        install: "https://github.com/microsoft/vscode-js-debug/releases",
    },
    Known {
        kinds: &["go"],
        language: "Go",
        ways: &[Way::Program("dlv", &["dap", "--listen=127.0.0.1:{port}"])],
        install: "go install github.com/go-delve/delve/cmd/dlv@latest",
    },
    Known {
        kinds: &["lldb", "codelldb"],
        language: "Rust, C and C++ (CodeLLDB)",
        ways: &[
            Way::Bundled(
                "vadimcn.vscode-lldb-",
                "adapter/codelldb",
                &["--port", PORT],
            ),
            Way::Program("codelldb", &["--port", PORT]),
        ],
        install: "code --install-extension vadimcn.vscode-lldb",
    },
    Known {
        kinds: &["lldb-dap", "lldb-vscode"],
        language: "Rust, C and C++ (LLDB)",
        ways: &[
            Way::Program("lldb-dap", &[]),
            Way::Program("lldb-vscode", &[]),
        ],
        install: "winget install LLVM.LLVM",
    },
    Known {
        kinds: &["gdb"],
        language: "Rust, C and C++ (GDB 14 or later)",
        ways: &[Way::Program("gdb", &["-q", "--interpreter=dap"])],
        install: "https://sourceware.org/gdb/download/",
    },
];

fn known(kind: &str) -> Option<&'static Known> {
    KNOWN.iter().find(|known| known.kinds.contains(&kind))
}

pub fn kind(configuration: &Value) -> &str {
    configuration["type"].as_str().unwrap_or_default()
}

pub fn console(kind: &str) -> &'static str {
    match kind {
        "gdb" | "lldb" | "codelldb" => "watch",
        _ => "repl",
    }
}

pub fn for_file(path: &Path) -> Option<Value> {
    let end = path.extension()?.to_string_lossy().to_lowercase();
    let file = path.to_string_lossy();
    let folder = path.parent()?.to_string_lossy();
    Some(match end.as_str() {
        "py" => json!({ "type": "debugpy", "program": file }),
        "js" | "mjs" | "cjs" => json!({ "type": "pwa-node", "program": file }),
        "go" if file.ends_with("_test.go") => {
            json!({ "type": "go", "mode": "test", "program": folder })
        }
        "go" => json!({ "type": "go", "mode": "debug", "program": folder }),
        _ => return None,
    })
}

pub fn prepared(mut configuration: Value, folder: &Path) -> Value {
    let kind = known(kind(&configuration)).map_or("", |known| known.kinds[0]);
    let Some(fields) = configuration.as_object_mut() else {
        return configuration;
    };
    let fixed = match kind {
        "debugpy" => json!({ "console": "internalConsole", "subProcess": false }),
        "pwa-node" => {
            json!({ "type": "pwa-node", "console": "internalConsole", "autoAttachChildProcesses": false })
        }
        "lldb" => json!({ "type": "lldb", "terminal": "console" }),
        _ => json!({}),
    };
    if let Value::Object(fixed) = fixed {
        fields.extend(fixed);
    }
    let usual = match kind {
        "go" => [
            ("outputMode", json!("remote")),
            ("request", json!("launch")),
        ],
        _ => [
            ("cwd", json!(folder.to_string_lossy())),
            ("request", json!("launch")),
        ],
    };
    for (field, value) in usual {
        fields.entry(field).or_insert(value);
    }
    configuration
}

pub fn missing(kind: &str) -> (String, Option<&'static str>) {
    match known(kind) {
        Some(known) => (
            format!("No debugger for {} was found on this PC.", known.language),
            Some(known.install),
        ),
        None => (
            format!(
                "Lattice knows no debugger of the type \"{kind}\". Name its command under debug.adapters in Lattice's settings.json."
            ),
            None,
        ),
    }
}

fn debugpy(near: &Path, folder: &Path, places: &Places) -> Option<Command> {
    let program =
        local("python", near, folder, places).or_else(|| local("python3", near, folder, places))?;
    let bundled = extensions(
        "ms-python.debugpy-",
        "bundled/libs/debugpy/adapter",
        &places.home,
    );
    let args = match bundled {
        Some(adapter) => vec![adapter.to_string_lossy().into_owned()],
        None => {
            let has_it = std::process::Command::new(&program)
                .args(["-c", "import debugpy"])
                .quietly()
                .output()
                .is_ok_and(|ran| ran.status.success());
            has_it.then(|| ["-m", "debugpy.adapter"].map(str::to_owned).to_vec())?
        }
    };
    Some(Command { program, args })
}

pub fn command(
    configuration: &Value,
    folder: &Path,
    places: &Places,
    config: &Config,
) -> Option<Command> {
    let kind = kind(configuration);
    let near = configuration["program"]
        .as_str()
        .and_then(|program| Path::new(program).parent())
        .filter(|near| near.starts_with(folder))
        .unwrap_or(folder);
    if let Some((name, args)) = config.adapters.get(kind).and_then(|own| own.split_first()) {
        let given = Path::new(name);
        let program = if given.is_absolute() {
            given.to_owned()
        } else {
            local(name, near, folder, places)?
        };
        return Some(Command {
            program,
            args: args.to_vec(),
        });
    }
    let made = |program: PathBuf, args: &[&str]| Command {
        program,
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
    };
    known(kind)?.ways.iter().find_map(|way| match way {
        Way::Program(name, args) => {
            local(name, near, folder, places).map(|program| made(program, args))
        }
        Way::Bundled(prefix, inside, args) => {
            extensions(prefix, &format!("{inside}{EXE_SUFFIX}"), &places.home)
                .map(|program| made(program, args))
        }
        Way::Debugpy => debugpy(near, folder, places),
    })
}

pub struct Reached {
    pub connection: Connection,
    pub events: Mailbox<Event>,
    pub running: Option<Running>,
    pub port: Option<u16>,
}

pub fn start(command: Command, folder: &Path) -> io::Result<Reached> {
    let port = if command.args.iter().any(|arg| arg.contains(PORT)) {
        let free = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        Some(free.local_addr()?.port())
    } else {
        None
    };
    let args = command
        .args
        .into_iter()
        .map(|arg| match port {
            Some(port) => arg.replace(PORT, &port.to_string()),
            None => arg,
        })
        .collect::<Vec<_>>();
    let (running, input, mut output) = process::start(&command.program, &args, folder)?;
    let events = Mailbox::new();
    let connection = match port {
        Some(port) => {
            thread::Builder::new()
                .name("debugger-said".to_owned())
                .spawn(move || io::copy(&mut output, &mut io::sink()))?;
            Connection::dial(port, events.clone())?
        }
        None => Connection::new(output, input, events.clone())?,
    };
    Ok(Reached {
        connection,
        events,
        running: Some(running),
        port,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn put(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
        #[cfg(unix)]
        fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }

    #[test]
    fn an_adapter_is_found_on_the_path_in_an_extension_or_in_the_settings() {
        let base = std::env::temp_dir().join(format!("lattice-adapters-{}", std::process::id()));
        let (folder, bin, home) = (base.join("project"), base.join("bin"), base.join("home"));
        let dlv = bin.join(format!("dlv{EXE_SUFFIX}"));
        put(&dlv);
        let extensions = home.join(".vscode").join("extensions");
        let lldb = extensions
            .join("vadimcn.vscode-lldb-1.2.3")
            .join("adapter")
            .join(format!("codelldb{EXE_SUFFIX}"));
        put(&lldb);
        let scripts = if cfg!(windows) { "Scripts" } else { "bin" };
        let python = folder
            .join(".venv")
            .join(scripts)
            .join(format!("python{EXE_SUFFIX}"));
        put(&python);
        let debugpy = extensions
            .join("ms-python.debugpy-1.0.0")
            .join("bundled")
            .join("libs")
            .join("debugpy")
            .join("adapter");
        fs::create_dir_all(&debugpy).unwrap();
        let places = Places {
            home,
            path: vec![bin],
            data: base.clone(),
        };
        let mut config = Config::default();
        let found = |configuration: Value, config: &Config| {
            command(&configuration, &folder, &places, config)
                .map(|command| (command.program, command.args))
        };
        assert_eq!(
            found(json!({ "type": "go" }), &config),
            Some((dlv, vec!["dap".into(), "--listen=127.0.0.1:{port}".into()]))
        );
        assert_eq!(found(json!({ "type": "lldb" }), &config).unwrap().0, lldb);
        let script = folder.join("inner").join("main.py");
        assert_eq!(
            found(for_file(&script).unwrap(), &config),
            Some((python, vec![debugpy.to_string_lossy().into_owned()]))
        );
        assert_eq!(found(json!({ "type": "node" }), &config), None);
        assert_eq!(found(json!({ "type": "made-up" }), &config), None);
        assert!(missing("node").1.is_some() && missing("made-up").1.is_none());
        let own = base.join("own");
        config.adapters.insert(
            "made-up".to_owned(),
            vec![own.to_string_lossy().into_owned(), "--stdio".to_owned()],
        );
        assert_eq!(
            found(json!({ "type": "made-up" }), &config),
            Some((own, vec!["--stdio".to_owned()]))
        );
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn the_console_asks_for_an_expression_where_a_debugger_expects_its_own_commands() {
        assert_eq!(
            ["gdb", "lldb", "codelldb", "debugpy"].map(console),
            ["watch", "watch", "watch", "repl"]
        );
    }

    #[test]
    fn a_configuration_keeps_what_it_says_except_where_the_output_goes() {
        let folder = Path::new("project");
        assert_eq!(
            prepared(
                json!({ "type": "node", "console": "integratedTerminal", "cwd": "else" }),
                folder
            ),
            json!({ "type": "pwa-node", "console": "internalConsole", "cwd": "else",
                "request": "launch", "autoAttachChildProcesses": false })
        );
        assert_eq!(
            prepared(json!({ "type": "go", "request": "attach" }), folder),
            json!({ "type": "go", "request": "attach", "outputMode": "remote" })
        );
        assert_eq!(for_file(Path::new("main.rs")), None);
        assert_eq!(for_file(&folder.join("a_test.go")).unwrap()["mode"], "test");
    }
}
