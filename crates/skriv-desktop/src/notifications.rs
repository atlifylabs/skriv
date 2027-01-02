//! Native desktop notifications (Windows 10/11 WinRT Toast Notifications with click-to-open).

use std::path::Path;

#[cfg(target_os = "windows")]
mod imp {
    use std::collections::HashMap;
    use std::path::Path;
    use std::sync::{Mutex, OnceLock};

    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    use windows_core::{HSTRING, IInspectable, w};

    const APP_USER_MODEL_ID: &str = "com.atlify.skriv";
    const TOAST_GROUP: &str = "messages";
    const LIGHT_ICON: &[u8] = include_bytes!("../assets/skriv.png");
    const DARK_ICON: &[u8] = include_bytes!("../assets/skriv-dark.png");

    // Keep the most recent ToastNotification COM object per thread alive so the
    // in-process `Activated` callback continues firing even from Windows Notification Center.
    static ACTIVE_TOASTS: OnceLock<Mutex<HashMap<i64, ToastNotification>>> = OnceLock::new();

    fn active_toasts() -> &'static Mutex<HashMap<i64, ToastNotification>> {
        ACTIVE_TOASTS.get_or_init(|| Mutex::new(HashMap::new()))
    }

    pub fn init(data_dir: &Path) {
        let _ = std::fs::create_dir_all(data_dir);
        // Toast notifications appear on the Windows shell, even when the
        // app uses a different palette. A distinct URI avoids the shell cache.
        let dark = windows_registry::CURRENT_USER
            .open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
            .and_then(|key| key.get_u32("SystemUsesLightTheme"))
            .is_ok_and(|light| light == 0);
        let (file, bytes) = if dark {
            ("skriv-notif-icon-dark.png", DARK_ICON)
        } else {
            ("skriv-notif-icon.png", LIGHT_ICON)
        };
        let icon_path = data_dir.join(file);
        if !icon_path.exists() {
            let _ = std::fs::write(&icon_path, bytes);
        }

        // Register HKCU AUMID so unpackaged skriv.exe can show branded Windows 10/11 toasts
        // with the real Skriv name and icon (no admin privileges or Start Menu shortcut required).
        let reg_path = format!("Software\\Classes\\AppUserModelId\\{APP_USER_MODEL_ID}");
        if let Ok(key) = windows_registry::CURRENT_USER.create(&reg_path) {
            let _ = key.set_string("DisplayName", "Skriv");
            let _ = key.set_string("IconUri", icon_path.to_string_lossy().as_ref());
            let _ = key.set_string("IconBackgroundColor", "0");
        }

        let _ = unsafe { SetCurrentProcessExplicitAppUserModelID(w!("com.atlify.skriv")) };
    }

    pub fn show_message(
        thread_id: i64,
        title: String,
        body: String,
        on_click_tx: async_channel::Sender<i64>,
    ) {
        std::thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if let Err(err) = show_toast_inner(thread_id, &title, &body, on_click_tx) {
                log::warn!("Windows toast notification failed: {err:?}");
            }
        });
    }

    fn show_toast_inner(
        thread_id: i64,
        title: &str,
        body: &str,
        on_click_tx: async_channel::Sender<i64>,
    ) -> windows_core::Result<()> {
        let xml = format!(
            "<toast launch=\"thread:{thread_id}\"><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",
            escape_xml(title),
            escape_xml(body),
        );
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(xml))?;

        let toast = ToastNotification::CreateToastNotification(&doc)?;
        toast.SetTag(&HSTRING::from(format!("t{thread_id}")))?;
        toast.SetGroup(&HSTRING::from(TOAST_GROUP))?;

        let handler = TypedEventHandler::<ToastNotification, IInspectable>::new(move |_, _| {
            let _ = on_click_tx.try_send(thread_id);
            Ok(())
        });
        toast.Activated(&handler)?;

        let notifier =
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_USER_MODEL_ID))?;
        notifier.Show(&toast)?;

        if let Ok(mut map) = active_toasts().lock() {
            map.insert(thread_id, toast);
        }
        Ok(())
    }

    pub fn clear_thread(thread_id: i64) {
        let had = active_toasts()
            .lock()
            .ok()
            .and_then(|mut map| map.remove(&thread_id))
            .is_some();
        if !had {
            return;
        }
        std::thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if let Ok(history) = ToastNotificationManager::History() {
                let _ = history.RemoveGroupedTagWithId(
                    &HSTRING::from(format!("t{thread_id}")),
                    &HSTRING::from(TOAST_GROUP),
                    &HSTRING::from(APP_USER_MODEL_ID),
                );
            }
        });
    }

    fn escape_xml(s: &str) -> String {
        let mut out = String::with_capacity(s.len() + 16);
        for ch in s.chars() {
            match ch {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '"' => out.push_str("&quot;"),
                '\'' => out.push_str("&apos;"),
                '\r' => {}
                '\n' => out.push(' '),
                c if c.is_control() => {}
                c => out.push(c),
            }
        }
        out
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use std::path::Path;

    pub fn init(_data_dir: &Path) {}

    pub fn show_message(
        _thread_id: i64,
        _title: String,
        _body: String,
        _on_click_tx: async_channel::Sender<i64>,
    ) {
    }

    pub fn clear_thread(_thread_id: i64) {}
}

pub fn init(data_dir: &Path) {
    imp::init(data_dir);
}

pub fn show_message(
    thread_id: i64,
    title: String,
    body: String,
    on_click_tx: async_channel::Sender<i64>,
) {
    imp::show_message(thread_id, title, body, on_click_tx);
}

pub fn clear_thread(thread_id: i64) {
    imp::clear_thread(thread_id);
}
