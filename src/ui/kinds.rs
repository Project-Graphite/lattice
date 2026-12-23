use gpui_kit::assets::IconName;

pub fn file_icon(name: &str) -> IconName {
    let name = name.to_lowercase();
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
