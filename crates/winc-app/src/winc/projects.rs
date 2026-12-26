//! 单窗口多项目：一个系统窗口容纳一组项目，每个项目一个 [`App`](crate::app::App)，只显示
//! 其中一个。
//!
//! 同组的各项目记着相同的 [`Slot::group`]，组内恰有一个持有系统窗口（[`Slot::shown`]）；其余
//! 在后台继续处理终端等事件。后台项目第一次被点到时才创建。关闭窗口和退出时尚未向后台项目
//! 确认未保存的内容和运行中的终端。

use std::path::{Path, PathBuf};

use super::{Recipient, Request, Slot, UserEvent, Winc, WindowKey};

impl Winc {
    /// 在窗口 `from` 所在的系统窗口中显示项目 `folder`。返回需要应用层另行办理的请求：项目开在
    /// 别的系统窗口里时切到那个窗口；`from` 没有打开目录但有未保存的文件时开新窗口，避免这些
    /// 文件随 `from` 转入后台后无法从列表切回。
    pub(super) fn show_project(&mut self, from: WindowKey, folder: PathBuf) -> Option<Request> {
        let group = self.slot(from).filter(|slot| slot.shown)?.group;
        if let Some(found) = self.project_window(&folder) {
            if found == from {
                return None;
            }
            let other = self.slot(found)?.group;
            if other != group && self.shown_in(other).is_some() {
                return Some(Request::Focus(found, None));
            }
            // 原来所在的系统窗口已经关掉的项目并入本组。
            self.slot_mut(found)?.group = group;
            self.switch_to(found);
            return None;
        }

        let app = self.by_key(from)?;
        if app.is_blank() {
            app.open_folder_now(&folder);
            app.relayout();
            app.request_redraw();
            self.refresh_shared();
            return None;
        }
        if app.editor.root().is_none() {
            return Some(Request::NewWindow(Some(folder)));
        }
        let (config, fonts) = (app.config.clone(), app.fonts());
        let template = self.template.clone()?;
        let key = self.add_app(template, config, fonts);
        let slot = self.slot_mut(key)?;
        slot.group = group;
        slot.shown = false;
        slot.adopted = false;
        slot.app.open_folder_now(&folder);
        self.switch_to(key);
        None
    }

    /// 让后台项目 `key` 接过所在组的系统窗口；已在显示时不动。
    pub(super) fn switch_to(&mut self, key: WindowKey) {
        let Some(group) = self.slot(key).map(|slot| slot.group) else {
            return;
        };
        let Some(current) = self.shown_in(group).filter(|current| *current != key) else {
            return;
        };
        let index = |k| self.windows.iter().position(|slot| slot.key == k);
        let (Some(from), Some(to)) = (index(current), index(key)) else {
            return;
        };
        let Ok([from, to]) = self.windows.get_disjoint_mut([from, to]) else {
            return;
        };
        // 项目列表以正在显示的项目为准：它是打开目录时记入列表的那一个。
        to.app.state.projects.clone_from(&from.app.state.projects);
        from.app.hand_over_window(&mut to.app, !to.adopted);
        from.shown = false;
        to.shown = true;
        to.adopted = true;
        self.activate(key);
        self.refresh_shared();
    }

    /// 开着项目 `folder`（目录或项目文件）的窗口，含后台项目。
    fn project_window(&self, folder: &Path) -> Option<WindowKey> {
        let found = (self.windows.iter()).find(|slot| slot.app.session_path() == Some(folder));
        found
            .map(|slot| slot.key)
            .or_else(|| self.shared.window_with(folder, None))
    }

    /// 组 `group` 中正在显示的项目。
    fn shown_in(&self, group: WindowKey) -> Option<WindowKey> {
        let shown = |slot: &&Slot| slot.group == group && slot.shown;
        self.windows.iter().find(shown).map(|slot| slot.key)
    }

    fn slot(&self, key: WindowKey) -> Option<&Slot> {
        self.windows.iter().find(|slot| slot.key == key)
    }

    fn slot_mut(&mut self, key: WindowKey) -> Option<&mut Slot> {
        self.windows.iter_mut().find(|slot| slot.key == key)
    }

    /// 系统窗口的回调带着建窗口时那个项目的编号，窗口移交后改投给同组正在显示的项目。
    pub(super) fn group_recipient(&self, to: Recipient, event: &UserEvent) -> Recipient {
        let from_window = match event {
            UserEvent::TrafficLightsMoved => true,
            #[cfg(target_os = "macos")]
            UserEvent::NativeText(_) => true,
            #[cfg(windows)]
            UserEvent::SystemThemeChanged(_) | UserEvent::TitleBarNewFile => true,
            _ => false,
        };
        let Recipient::Window(key) = to else {
            return to;
        };
        let shown = (self.slot(key))
            .filter(|_| from_window)
            .and_then(|slot| self.shown_in(slot.group));
        shown.map_or(to, Recipient::Window)
    }
}
