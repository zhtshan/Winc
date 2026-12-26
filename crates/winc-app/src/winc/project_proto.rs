//! 原型：两个项目共用一个系统窗口，用 `⌃⌥P` 来回切换。
//!
//! 仅在设置了环境变量 `WINC_PROTO_PROJECT`（第二个项目的目录）时启用。关闭窗口和退出时尚未
//! 处理后台项目。

use std::path::PathBuf;

use winit::event::{ElementState, WindowEvent};
use winit::keyboard::{KeyCode, PhysicalKey};

use super::{Recipient, UserEvent, Winc, WindowKey};

/// 共用一个系统窗口的两个项目。
#[derive(Debug, Clone, Copy)]
pub(super) struct Pair {
    keys: [WindowKey; 2],
    /// 当前显示的项目在 `keys` 中的下标。
    shown: usize,
}

impl Winc {
    /// 处理切换快捷键；返回事件是否已处理。
    pub(super) fn proto_switch(&mut self, key: WindowKey, event: &WindowEvent) -> bool {
        let WindowEvent::KeyboardInput { event, .. } = event else {
            return false;
        };
        if event.physical_key != PhysicalKey::Code(KeyCode::KeyP) {
            return false;
        }
        let Some(folder) = std::env::var_os("WINC_PROTO_PROJECT").map(PathBuf::from) else {
            return false;
        };
        let held = self.by_key(key).map(|app| app.pointer.modifiers);
        if !held.is_some_and(|m| m.control_key() && m.alt_key()) {
            return false;
        }
        if event.state != ElementState::Pressed || event.repeat {
            return true;
        }

        // 另一个项目已经关掉时重新建立。
        let alive = |k: &WindowKey| self.windows.iter().any(|slot| slot.key == *k);
        let pair = self.proto.filter(|pair| pair.keys.iter().all(alive));
        let (pair, first) = match pair {
            Some(pair) => (pair, false),
            None => {
                let Some(other) = self.proto_app(&folder) else {
                    return true;
                };
                let pair = Pair {
                    keys: [key, other],
                    shown: 0,
                };
                (pair, true)
            }
        };
        if pair.keys[pair.shown] != key {
            return true;
        }
        let next = 1 - pair.shown;
        let index = |k: WindowKey| self.windows.iter().position(|slot| slot.key == k);
        let (Some(from), Some(to)) = (index(key), index(pair.keys[next])) else {
            return true;
        };
        if let Ok([from, to]) = self.windows.get_disjoint_mut([from, to]) {
            from.app.hand_over_window(&mut to.app, first);
            self.proto = Some(Pair {
                shown: next,
                ..pair
            });
            self.activate(pair.keys[next]);
            self.refresh_shared();
        }
        true
    }

    /// 建立第二个项目的应用状态，暂时没有窗口。
    fn proto_app(&mut self, folder: &std::path::Path) -> Option<WindowKey> {
        let template = self.template.clone()?;
        let folder = winc_editor::given_path(folder);
        // 两个 App 不能打开同一目录，否则会话和备份互相覆盖。
        if self.shared.window_with(&folder, None).is_some() {
            eprintln!(
                "winc: 原型：目录已经打开，不再建立第二个项目：{}",
                folder.display()
            );
            return None;
        }
        let from = self.active_key().and_then(|key| self.by_key(key))?;
        let (config, fonts) = (from.config.clone(), from.fonts());
        let key = self.add_app(template, config, fonts);
        let app = self.by_key(key)?;
        app.open_folder_now(&folder);
        Some(key)
    }

    /// 系统窗口的回调带着建窗口时那个项目的编号，窗口移交后改投给当前显示的项目。
    pub(super) fn proto_recipient(&self, to: Recipient, event: &UserEvent) -> Recipient {
        let from_window = match event {
            UserEvent::TrafficLightsMoved => true,
            #[cfg(target_os = "macos")]
            UserEvent::NativeText(_) => true,
            #[cfg(windows)]
            UserEvent::SystemThemeChanged(_) | UserEvent::TitleBarNewFile => true,
            _ => false,
        };
        match (self.proto, to) {
            (Some(pair), Recipient::Window(key)) if from_window && pair.keys.contains(&key) => {
                Recipient::Window(pair.keys[pair.shown])
            }
            _ => to,
        }
    }
}
