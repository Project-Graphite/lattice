use crate::system::{answer, wide};
use std::io;
use std::path::Path;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW,
};
use windows_sys::w;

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
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(&format!(r"{classes}\{}\command", PLACES[0].0)).as_ptr(),
            std::ptr::null(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        ) == ERROR_SUCCESS
    }
}

fn set_in(classes: &str, program: Option<&Path>) -> io::Result<()> {
    for (place, opens) in PLACES {
        let key = format!(r"{classes}\{place}");
        let Some(program) = program else {
            answer(
                match unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&key).as_ptr()) } {
                    ERROR_FILE_NOT_FOUND => ERROR_SUCCESS,
                    code => code,
                },
            )?;
            continue;
        };
        let program = program.display();
        for (key, name, value) in [
            (
                key.clone(),
                std::ptr::null(),
                "Open with Lattice".to_owned(),
            ),
            (key.clone(), w!("Icon"), program.to_string()),
            (
                format!(r"{key}\command"),
                std::ptr::null(),
                format!("\"{program}\" \"{opens}\""),
            ),
        ] {
            let value = wide(&value);
            answer(unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    wide(&key).as_ptr(),
                    name,
                    REG_SZ,
                    value.as_ptr().cast(),
                    size_of_val(value.as_slice()) as u32,
                )
            })?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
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
