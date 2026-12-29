mod starts;

pub use starts::name_pages;

use crate::councils::is_agent;
use crate::{TITLE, keeper, system, versions};
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::{from_ref, null, null_mut};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Sender, channel};
use std::thread;
use windows_core::{
    GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, PWSTR, Result, implement,
    interface,
};
use windows_sys::Win32::Foundation::{PROPERTYKEY, S_OK};
use windows_sys::Win32::Media::Audio::{DEVICE_STATE_ACTIVE, MMDeviceEnumerator, eAll};
use windows_sys::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};

const GROUP: GUID = GUID::from_u128(0x6f0c2b1e_93d4_4c57_a8e6_2d1b7f45c930);
const PAGES: &str = "msedgewebview2.exe";
const DONE: HRESULT = HRESULT(S_OK);

#[interface("A95664D2-9614-4F35-A746-DE8DB63617E6")]
unsafe trait IMMDeviceEnumerator: IUnknown {
    unsafe fn enum_audio_endpoints(
        &self,
        flow: i32,
        states: u32,
        devices: *mut Option<IMMDeviceCollection>,
    ) -> HRESULT;
    unsafe fn get_default_audio_endpoint(&self) -> HRESULT;
    unsafe fn get_device(&self) -> HRESULT;
    unsafe fn register_endpoint_notification_callback(&self, client: *mut c_void) -> HRESULT;
}

#[interface("0BD7A1BE-7A1A-44DB-8397-CC5392387B5E")]
unsafe trait IMMDeviceCollection: IUnknown {
    unsafe fn get_count(&self, count: *mut u32) -> HRESULT;
    unsafe fn item(&self, at: u32, device: *mut Option<IMMDevice>) -> HRESULT;
}

#[interface("D666063F-1587-4E43-81F1-B948E807363F")]
unsafe trait IMMDevice: IUnknown {
    unsafe fn activate(
        &self,
        id: *const GUID,
        context: u32,
        parameters: *const c_void,
        found: *mut *mut c_void,
    ) -> HRESULT;
    unsafe fn open_property_store(&self) -> HRESULT;
    unsafe fn get_id(&self, id: *mut PWSTR) -> HRESULT;
}

#[interface("7991EEC9-7E89-4D85-8390-6C703CEC60C0")]
unsafe trait IMMNotificationClient: IUnknown {
    unsafe fn on_device_state_changed(&self, id: PCWSTR, state: u32) -> HRESULT;
    unsafe fn on_device_added(&self, id: PCWSTR) -> HRESULT;
    unsafe fn on_device_removed(&self, id: PCWSTR) -> HRESULT;
    unsafe fn on_default_device_changed(&self, flow: i32, role: i32, id: PCWSTR) -> HRESULT;
    unsafe fn on_property_value_changed(&self, id: PCWSTR, key: PROPERTYKEY) -> HRESULT;
}

#[interface("77AA99A0-1BD6-484F-8BC7-2C654C9A9B6F")]
unsafe trait IAudioSessionManager2: IUnknown {
    unsafe fn get_audio_session_control(&self) -> HRESULT;
    unsafe fn get_simple_audio_volume(&self) -> HRESULT;
    unsafe fn get_session_enumerator(
        &self,
        sessions: *mut Option<IAudioSessionEnumerator>,
    ) -> HRESULT;
    unsafe fn register_session_notification(&self, client: *mut c_void) -> HRESULT;
}

#[interface("641DD20B-4D41-49CC-ABA3-174B9477BB08")]
unsafe trait IAudioSessionNotification: IUnknown {
    unsafe fn on_session_created(&self, session: *mut c_void) -> HRESULT;
}

#[interface("E2F5BB11-0570-40CA-ACDD-3AA01277DEE8")]
unsafe trait IAudioSessionEnumerator: IUnknown {
    unsafe fn get_count(&self, count: *mut i32) -> HRESULT;
    unsafe fn get_session(&self, at: i32, session: *mut Option<IUnknown>) -> HRESULT;
}

#[interface("F4B1A599-7266-4319-A8CA-E70ACB11E8CD")]
unsafe trait IAudioSessionControl: IUnknown {
    unsafe fn get_state(&self) -> HRESULT;
    unsafe fn get_display_name(&self) -> HRESULT;
    unsafe fn set_display_name(&self, name: PCWSTR, context: *const GUID) -> HRESULT;
    unsafe fn get_icon_path(&self) -> HRESULT;
    unsafe fn set_icon_path(&self, path: PCWSTR, context: *const GUID) -> HRESULT;
    unsafe fn get_grouping_param(&self) -> HRESULT;
    unsafe fn set_grouping_param(&self, group: *const GUID, context: *const GUID) -> HRESULT;
    unsafe fn register_audio_session_notification(&self) -> HRESULT;
    unsafe fn unregister_audio_session_notification(&self) -> HRESULT;
}

#[interface("BFB7FF88-7239-4FC9-8FA2-07C950BE9C6D")]
unsafe trait IAudioSessionControl2: IAudioSessionControl {
    unsafe fn get_session_identifier(&self) -> HRESULT;
    unsafe fn get_session_instance_identifier(&self) -> HRESULT;
    unsafe fn get_process_id(&self, pid: *mut u32) -> HRESULT;
}

#[implement(IMMNotificationClient)]
struct Devices(Sender<String>);

impl Devices_Impl {
    fn changed(&self, id: PCWSTR) -> HRESULT {
        let _ = self.0.send(unsafe { id.to_string() }.unwrap_or_default());
        DONE
    }
}

impl IMMNotificationClient_Impl for Devices_Impl {
    unsafe fn on_device_state_changed(&self, id: PCWSTR, _: u32) -> HRESULT {
        self.changed(id)
    }

    unsafe fn on_device_added(&self, id: PCWSTR) -> HRESULT {
        self.changed(id)
    }

    unsafe fn on_device_removed(&self, id: PCWSTR) -> HRESULT {
        self.changed(id)
    }

    unsafe fn on_default_device_changed(&self, _: i32, _: i32, _: PCWSTR) -> HRESULT {
        DONE
    }

    unsafe fn on_property_value_changed(&self, _: PCWSTR, _: PROPERTYKEY) -> HRESULT {
        DONE
    }
}

#[implement(IAudioSessionNotification)]
struct Sessions;

impl IAudioSessionNotification_Impl for Sessions_Impl {
    unsafe fn on_session_created(&self, session: *mut c_void) -> HRESULT {
        unsafe { IUnknown::from_raw_borrowed(&session) }
            .map_or(DONE, |session| name(session).into())
    }
}

pub fn begin(names_pages: bool) {
    starts::name_agents();
    starts::NAMES_PAGES.store(names_pages, Ordering::Relaxed);
    thread::spawn(|| {
        if let Err(error) = listen() {
            eprintln!("Sounds keep their own names in the volume mixer: {error}");
        }
    });
}

fn listen() -> Result<()> {
    let (changed, changes) = channel();
    let mut found = null_mut();
    let devices = unsafe {
        HRESULT(CoInitializeEx(null(), COINIT_MULTITHREADED as u32)).ok()?;
        HRESULT(CoCreateInstance(
            &MMDeviceEnumerator,
            null_mut(),
            CLSCTX_ALL,
            from_ref(&IMMDeviceEnumerator::IID).cast(),
            &mut found,
        ))
        .ok()?;
        IMMDeviceEnumerator::from_raw(found)
    };
    let client = IMMNotificationClient::from(Devices(changed));
    unsafe { devices.register_endpoint_notification_callback(client.as_raw()) }.ok()?;
    let mut heard = HashMap::new();
    loop {
        for (id, device) in active(&devices)? {
            if !heard.contains_key(&id)
                && let Ok(manager) = hear(&device)
            {
                heard.insert(id, manager);
            }
        }
        let Ok(id) = changes.recv() else {
            return Ok(());
        };
        heard.remove(&id);
    }
}

fn active(devices: &IMMDeviceEnumerator) -> Result<Vec<(String, IMMDevice)>> {
    let (mut found, mut count) = (None, 0);
    unsafe { devices.enum_audio_endpoints(eAll, DEVICE_STATE_ACTIVE, &mut found) }.ok()?;
    let found = found.ok_or_else(windows_core::Error::empty)?;
    unsafe { found.get_count(&mut count) }.ok()?;
    let device = |at| {
        let (mut device, mut id) = (None, PWSTR::null());
        unsafe { found.item(at, &mut device) }.ok().ok()?;
        let device: IMMDevice = device?;
        unsafe { device.get_id(&mut id) }.ok().ok()?;
        let name = unsafe { id.to_string() };
        unsafe { CoTaskMemFree(id.0.cast()) };
        Some((name.ok()?, device))
    };
    Ok((0..count).filter_map(device).collect())
}

fn hear(device: &IMMDevice) -> Result<IAudioSessionManager2> {
    let (mut found, mut sessions, mut count) = (null_mut(), None, 0);
    let manager = unsafe {
        device
            .activate(&IAudioSessionManager2::IID, CLSCTX_ALL, null(), &mut found)
            .ok()?;
        IAudioSessionManager2::from_raw(found)
    };
    let client = IAudioSessionNotification::from(Sessions);
    unsafe { manager.register_session_notification(client.as_raw()) }.ok()?;
    unsafe { manager.get_session_enumerator(&mut sessions) }.ok()?;
    let sessions = sessions.ok_or_else(windows_core::Error::empty)?;
    unsafe { sessions.get_count(&mut count) }.ok()?;
    for at in 0..count {
        let mut session = None;
        if unsafe { sessions.get_session(at, &mut session) }.is_ok()
            && let Some(session) = session
        {
            let _ = name(&session);
        }
    }
    Ok(manager)
}

fn name(session: &IUnknown) -> Result<()> {
    let session = session.cast::<IAudioSessionControl2>()?;
    let mut pid = 0;
    unsafe { session.get_process_id(&mut pid) }.ok()?;
    let lineage = system::lineage(pid);
    let own = [Some(std::process::id()), keeper::pid()];
    if !own.into_iter().flatten().any(|own| is_ours(&lineage, own)) {
        return Ok(());
    }
    let icon = HSTRING::from(format!("{},0", versions::program()?.display()));
    unsafe {
        session
            .set_display_name(PCWSTR(HSTRING::from(TITLE).as_ptr()), null())
            .ok()?;
        session.set_icon_path(PCWSTR(icon.as_ptr()), null()).ok()?;
        session.set_grouping_param(&GROUP, null()).ok()
    }
}

fn is_ours(lineage: &[(u32, String)], own: u32) -> bool {
    let Some(at) = lineage.iter().position(|(pid, _)| *pid == own) else {
        return false;
    };
    let below = &lineage[..at];
    below.iter().all(|(_, name)| name == PAGES)
        || below.first().is_some_and(|(_, name)| is_agent(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: u32 = 10;

    fn plays_as_lattice(lineage: &[(u32, &str)]) -> bool {
        let lineage = lineage.iter().map(|(pid, name)| (*pid, (*name).to_owned()));
        is_ours(&lineage.collect::<Vec<_>>(), OWN)
    }

    #[test]
    fn lattice_its_pages_and_its_agents_play_as_lattice() {
        assert!(plays_as_lattice(&[
            (OWN, "lattice.exe"),
            (1, "explorer.exe")
        ]));
        assert!(plays_as_lattice(&[
            (12, PAGES),
            (11, PAGES),
            (OWN, "lattice.exe"),
            (1, "explorer.exe"),
        ]));
        for agent in ["claude.exe", "codex.exe", "agy.exe"] {
            assert!(plays_as_lattice(&[(11, agent), (OWN, "lattice.exe")]));
            assert!(plays_as_lattice(&[
                (12, agent),
                (11, "pwsh.exe"),
                (OWN, "lattice.exe"),
            ]));
        }
    }

    #[test]
    fn other_programs_keep_their_own_names() {
        assert!(!plays_as_lattice(&[]));
        assert!(!plays_as_lattice(&[(0, "[System Process]")]));
        assert!(!plays_as_lattice(&[
            (12, PAGES),
            (11, PAGES),
            (5, "WhatsApp.Root.exe")
        ]));
        assert!(!plays_as_lattice(&[(11, "claude.exe"), (5, "Code.exe")]));
        assert!(!plays_as_lattice(&[
            (12, "ffplay.exe"),
            (11, "pwsh.exe"),
            (OWN, "lattice.exe"),
        ]));
        assert!(!plays_as_lattice(&[
            (13, "ffplay.exe"),
            (12, "claude.exe"),
            (OWN, "lattice.exe"),
        ]));
        assert!(!plays_as_lattice(&[
            (13, PAGES),
            (12, PAGES),
            (11, "other.exe"),
            (OWN, "lattice.exe"),
        ]));
        assert!(!plays_as_lattice(&[
            (13, PAGES),
            (12, PAGES),
            (11, "lattice.exe"),
            (OWN, "lattice.exe"),
        ]));
    }
}
