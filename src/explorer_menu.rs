use crate::system::{keep_in_registry, registry_text, removed, wide};
use std::io;
use std::path::Path;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};

const CLASSES: &str = r"Software\Classes";
const PLACES: [(&str, &str); 3] = [
    (r"*\shell\Lattice", "%1"),
    (r"Directory\shell\Lattice", "%1"),
    (r"Directory\Background\shell\Lattice", r"%V\."),
];

pub fn is_on() -> bool {
    shown_in(CLASSES)
}

pub fn set(program: Option<&Path>) -> io::Result<()> {
    set_in(CLASSES, program)
}

fn shown_in(classes: &str) -> bool {
    let command = format!(r"{classes}\{}\command", PLACES[0].0);
    registry_text(HKEY_CURRENT_USER, &command, None).is_some()
}

fn set_in(classes: &str, program: Option<&Path>) -> io::Result<()> {
    for (place, opens) in PLACES {
        let key = format!(r"{classes}\{place}");
        let Some(program) = program else {
            removed(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&key).as_ptr()) })?;
            continue;
        };
        let program = program.display();
        keep_in_registry(&key, "", "Open with Lattice")?;
        keep_in_registry(&key, "Icon", &program.to_string())?;
        keep_in_registry(
            &format!(r"{key}\command"),
            "",
            &format!("\"{program}\" \"{opens}\""),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::answer;
    use std::process::Command;

    #[test]
    fn explorer_offers_files_and_folders_until_it_is_turned_off() {
        let classes = format!(r"Software\lattice-test-{}", std::process::id());
        let read = |key: &str| {
            let asked = Command::new("reg")
                .args(["query", &format!(r"HKCU\{classes}\{key}"), "/ve"])
                .output()
                .unwrap();
            String::from_utf8_lossy(&asked.stdout).into_owned()
        };
        let program = Path::new(r"C:\My Programs\lattice.exe");
        assert!(!shown_in(&classes));
        set_in(&classes, None).unwrap();
        set_in(&classes, Some(program)).unwrap();
        assert!(shown_in(&classes));
        assert!(read(r"Directory\shell\Lattice").contains("Open with Lattice"));
        assert!(read(r"*\shell\Lattice\command").contains(r#""C:\My Programs\lattice.exe" "%1""#));
        assert!(read(r"Directory\Background\shell\Lattice\command").contains(r#""%V\.""#));
        set_in(&classes, None).unwrap();
        assert!(!shown_in(&classes));
        assert!(read(r"Directory\shell\Lattice").is_empty());
        answer(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&classes).as_ptr()) }).unwrap();
    }
}
