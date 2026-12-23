use super::servers::Command;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

pub const ID: &str = "prettier";
const SCRIPT: &str = include_str!("prettier.js");
const FILES: [&str; 24] = [
    "js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts", "json", "json5", "jsonc", "css", "scss",
    "less", "html", "htm", "vue", "md", "markdown", "mdx", "yaml", "yml", "graphql", "gql",
];
const WITH_PLUGINS: [(&str, &str); 2] = [
    ("svelte", "prettier-plugin-svelte"),
    ("astro", "prettier-plugin-astro"),
];

fn package(folder: &Path, name: &str) -> PathBuf {
    folder.join("node_modules").join(name)
}

fn chosen(folder: &Path) -> bool {
    let has_config = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name != ".prettierignore"
                && [".prettierrc", "prettier.config."]
                    .iter()
                    .any(|start| name.starts_with(start))
        });
    has_config
        || fs::read(folder.join("package.json"))
            .ok()
            .and_then(|text| serde_json::from_slice::<Value>(&text).ok())
            .is_some_and(|package| {
                [
                    &package,
                    &package["devDependencies"],
                    &package["dependencies"],
                ]
                .iter()
                .any(|part| part.get(ID).is_some())
            })
}

pub fn project(file: &Path, folder: &Path, end: &str) -> Option<PathBuf> {
    let above = || {
        file.ancestors()
            .skip(1)
            .take_while(|at| at.starts_with(folder))
    };
    let plugin = WITH_PLUGINS.iter().find(|(known, _)| *known == end);
    if plugin.is_none() && !FILES.contains(&end) {
        return None;
    }
    let root = above().find(|at| package(at, ID).is_dir())?;
    let plugged = plugin.is_none_or(|(_, name)| package(root, name).is_dir());
    (plugged && above().any(chosen)).then(|| root.to_owned())
}

pub fn command(node: PathBuf, root: &Path) -> Command {
    Command {
        program: node,
        args: vec![
            "-e".to_owned(),
            SCRIPT.to_owned(),
            package(root, ID).to_string_lossy().into_owned(),
        ],
    }
}
