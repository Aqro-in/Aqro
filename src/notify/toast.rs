//! Native Windows toast notifications (WinRT `ToastNotificationManager`).
//!
//! Unpackaged Win32 apps need an AppUserModelID registered under
//! `HKCU\Software\Classes\AppUserModelId\<AUMID>` for toasts to show with a proper name and icon.
//! We register ours lazily on first use. Toasts are silent: Aqro plays its own chime instead.

use std::sync::{Arc, Mutex};

use super::monitor::{AttentionEvent, AttentionKind, AttentionShared};

pub const AUMID: &str = "Aqro.AgentFleet";
const GROUP: &str = "aqro";

/// Escapes text for safe inclusion in toast XML (agent output is untrusted).
pub fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\t' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

pub fn build_toast_xml(title: &str, body: &str, attribution: &str) -> String {
    format!(
        "<toast activationType=\"foreground\" launch=\"aqro\">\
           <visual><binding template=\"ToastGeneric\">\
             <text hint-maxLines=\"1\">{}</text>\
             <text>{}</text>\
             <text placement=\"attribution\">{}</text>\
           </binding></visual>\
           <audio silent=\"true\"/>\
         </toast>",
        xml_escape(title),
        xml_escape(body),
        xml_escape(attribution)
    )
}

/// Stable short tag per pane (toast tags are limited to 64 chars).
fn tag_for(pane_id: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in pane_id.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("p{h:016x}")
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::collections::VecDeque;
    use windows::core::{IInspectable, HSTRING};
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{ToastNotification, ToastNotificationManager, ToastNotifier};

    pub struct Toaster {
        notifier: Option<ToastNotifier>,
        registered: bool,
        failed: bool,
        /// Keep recent toasts referenced so their `Activated` handlers stay alive.
        recent: VecDeque<ToastNotification>,
    }

    impl Toaster {
        pub fn new() -> Self {
            Self {
                notifier: None,
                registered: false,
                failed: false,
                recent: VecDeque::new(),
            }
        }

        fn notifier(&mut self) -> Option<&ToastNotifier> {
            if self.failed {
                return None;
            }
            if !self.registered {
                self.registered = true;
                register_aumid();
            }
            if self.notifier.is_none() {
                match ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID)) {
                    Ok(n) => self.notifier = Some(n),
                    Err(_) => {
                        self.failed = true;
                        return None;
                    }
                }
            }
            self.notifier.as_ref()
        }

        fn send(
            &mut self,
            xml: &str,
            tag: Option<String>,
            jump: Option<(String, String)>,
            shared: &Arc<Mutex<AttentionShared>>,
            ctx: &egui::Context,
            root_hwnd: isize,
        ) -> windows::core::Result<()> {
            let Some(notifier) = self.notifier().cloned() else {
                return Ok(());
            };
            let doc = XmlDocument::new()?;
            doc.LoadXml(&HSTRING::from(xml))?;
            let toast = ToastNotification::CreateToastNotification(&doc)?;
            if let Some(tag) = tag {
                toast.SetTag(&HSTRING::from(tag))?;
            }
            toast.SetGroup(&HSTRING::from(GROUP))?;

            let shared = shared.clone();
            let ctx = ctx.clone();
            toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
                move |_, _| {
                    if let Ok(mut s) = shared.lock() {
                        if jump.is_some() {
                            s.pending_jump = jump.clone();
                        }
                    }
                    crate::notify::win::bring_to_front(root_hwnd);
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                    Ok(())
                },
            ))?;
            notifier.Show(&toast)?;
            if self.recent.len() >= 8 {
                self.recent.pop_front();
            }
            self.recent.push_back(toast);
            Ok(())
        }

        pub fn show(
            &mut self,
            ev: &AttentionEvent,
            shared: &Arc<Mutex<AttentionShared>>,
            ctx: &egui::Context,
            root_hwnd: isize,
        ) {
            let title = ev.kind.headline(&ev.name);
            let attribution = if ev.folder.is_empty() {
                "Aqro".to_string()
            } else {
                format!("Aqro · {}", ev.folder)
            };
            let xml = build_toast_xml(&title, &ev.detail, &attribution);
            let tag = (!ev.pane_id.is_empty()).then(|| tag_for(&ev.pane_id));
            let _ = self.send(&xml, tag, ev.target(), shared, ctx, root_hwnd);
        }

        pub fn show_summary(
            &mut self,
            evs: &[AttentionEvent],
            shared: &Arc<Mutex<AttentionShared>>,
            ctx: &egui::Context,
            root_hwnd: isize,
        ) {
            let needs = evs
                .iter()
                .filter(|e| e.kind == AttentionKind::NeedsInput)
                .count();
            let title = if needs > 0 {
                format!("{needs} agent(s) need your input")
            } else {
                format!("{} agent updates", evs.len())
            };
            let names: Vec<&str> = evs.iter().map(|e| e.name.as_str()).collect();
            let body = names.join(", ");
            let jump = evs
                .iter()
                .max_by_key(|e| e.kind.priority())
                .and_then(|e| e.target());
            let xml = build_toast_xml(&title, &body, "Aqro");
            let _ = self.send(&xml, None, jump, shared, ctx, root_hwnd);
        }

        /// Removes a pane's toast from Action Center once its prompt was answered.
        pub fn withdraw(&mut self, pane_id: &str) {
            if self.notifier.is_none() {
                return;
            }
            if let Ok(history) = ToastNotificationManager::History() {
                let _ = history.RemoveGroupedTagWithId(
                    &HSTRING::from(tag_for(pane_id)),
                    &HSTRING::from(GROUP),
                    &HSTRING::from(AUMID),
                );
            }
        }

        pub fn clear_all(&mut self) {
            if self.notifier.is_none() {
                return;
            }
            clear_history();
            self.recent.clear();
        }
    }

    pub fn clear_history() {
        if let Ok(history) = ToastNotificationManager::History() {
            let _ = history.ClearWithId(&HSTRING::from(AUMID));
        }
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Registers Aqro's AUMID (display name + icon) for the current user. Idempotent and cheap.
    fn register_aumid() {
        use windows_sys::Win32::System::Registry::{
            RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE,
            REG_OPTION_NON_VOLATILE, REG_SZ,
        };

        let icon_path = crate::managers::aqro_home().join("aqro-notify-icon.png");
        if !icon_path.exists() {
            let _ = std::fs::write(&icon_path, include_bytes!("../../public/icon.png"));
        }
        let key_path = to_wide(&format!("Software\\Classes\\AppUserModelId\\{AUMID}"));
        let mut hkey: HKEY = std::ptr::null_mut();
        // SAFETY: valid null-terminated wide strings; hkey is an out-param closed below.
        unsafe {
            if RegCreateKeyExW(
                HKEY_CURRENT_USER,
                key_path.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                std::ptr::null(),
                &mut hkey,
                std::ptr::null_mut(),
            ) != 0
            {
                return;
            }
            let set = |name: &str, value: &str| {
                let n = to_wide(name);
                let v = to_wide(value);
                RegSetValueExW(
                    hkey,
                    n.as_ptr(),
                    0,
                    REG_SZ,
                    v.as_ptr() as *const u8,
                    (v.len() * 2) as u32,
                );
            };
            set("DisplayName", "Aqro");
            set("IconUri", &icon_path.to_string_lossy());
            RegCloseKey(hkey);
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub struct Toaster;

    impl Toaster {
        pub fn new() -> Self {
            Self
        }
        pub fn show(
            &mut self,
            _ev: &AttentionEvent,
            _shared: &Arc<Mutex<AttentionShared>>,
            _ctx: &egui::Context,
            _root_hwnd: isize,
        ) {
        }
        pub fn show_summary(
            &mut self,
            _evs: &[AttentionEvent],
            _shared: &Arc<Mutex<AttentionShared>>,
            _ctx: &egui::Context,
            _root_hwnd: isize,
        ) {
        }
        pub fn withdraw(&mut self, _pane_id: &str) {}
        pub fn clear_all(&mut self) {}
    }

    pub fn clear_history() {}
}

pub use imp::{clear_history, Toaster};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_xml_escapes_untrusted_agent_output() {
        let xml = build_toast_xml(
            "Claude <1> needs you",
            "rm -rf \"/\" && echo 'pwned' </text><text>",
            "Aqro · repo&co",
        );
        assert!(!xml.contains("</text><text>pwned"));
        assert!(xml.contains("Claude &lt;1&gt; needs you"));
        assert!(xml.contains("&amp;&amp; echo &apos;pwned&apos; &lt;/text&gt;&lt;text&gt;"));
        assert!(xml.contains("repo&amp;co"));
        assert!(xml.contains("<audio silent=\"true\"/>"));
        assert_eq!(xml.matches("<text").count(), 3);
    }

    #[test]
    fn toast_tags_are_short_and_stable() {
        let a = tag_for("pane-1234-abcd");
        assert_eq!(a, tag_for("pane-1234-abcd"));
        assert_ne!(a, tag_for("pane-9999"));
        assert!(a.len() <= 64);
    }
}
