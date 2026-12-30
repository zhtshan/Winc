//! 把系统窗口和渲染器从一个 [`App`] 移交给另一个（单窗口多项目）。
//!
//! 移交后原 `App` 没有窗口，仍留在应用层，照常处理终端等后台事件。

use super::*;

impl App {
    /// 把系统窗口交给 `to`；`first` 为 `to` 第一次取得窗口，此时补做建窗口后的初始化。
    pub(crate) fn hand_over_window(&mut self, to: &mut App, first: bool) {
        // winit 只在修饰键和鼠标位置变化时发事件，接收方须沿用当前值，否则切换后按住的组合键
        // 失效，不移动鼠标直接点击时按旧位置命中。
        to.pointer.modifiers = self.pointer.modifiers;
        to.pointer.option_side = self.pointer.option_side;
        to.pointer.mouse = self.pointer.mouse;
        to.pointer.cursor_inside = self.pointer.cursor_inside;
        to.pointer.last_click = self.pointer.last_click;
        to.pointer.project_switched = self.pointer.project_switched;
        to.link.project_scroll = self.link.project_scroll;
        self.cursor_left();
        // 按失去焦点处理：自动保存、收起弹出层、结束拖动、取消组字。
        self.focus_changed(false);
        if let Some(window) = &self.window.handle {
            window.set_ime_allowed(false);
        }
        self.ime.clear_preedit();
        self.ime.allowed = None;
        self.ime.last_area = None;
        self.set_occluded(true);
        self.frame.next_frame = None;

        std::mem::swap(&mut self.window, &mut to.window);
        std::mem::swap(&mut self.frame.renderer, &mut to.frame.renderer);
        #[cfg(any(target_os = "macos", windows))]
        std::mem::swap(&mut self.frame.display_link, &mut to.frame.display_link);
        #[cfg(target_os = "macos")]
        {
            std::mem::swap(&mut self.link.traffic_lights, &mut to.link.traffic_lights);
            std::mem::swap(&mut self.ime.context, &mut to.ime.context);
        }
        #[cfg(windows)]
        {
            std::mem::swap(
                &mut self.input.touch.window_input,
                &mut to.input.touch.window_input,
            );
            std::mem::swap(
                &mut self.input.touch.file_drop,
                &mut to.input.touch.file_drop,
            );
        }
        // 换回来的是没有窗口的状态：按不可见处理，不绘制。
        self.window.focused = false;
        self.window.occluded = true;

        // 失去焦点时置上的现场待记录标记随窗口状态换给了 `to`，本项目的现场仍须记下。
        self.window.session_due = true;
        self.link.background = true;
        to.link.background = false;

        to.adopt_window(first);
    }

    /// 为后台项目建系统窗口失败时撤销失败留下的状态，返回是否失败。
    pub(crate) fn abandon_moved_window(&mut self) -> bool {
        if self.window.handle.is_some() {
            return false;
        }
        self.window.hidden = false;
        self.opening.moved = false;
        true
    }

    /// 为后台项目另建系统窗口之后：恢复绘制并按新窗口重新布局。
    pub(crate) fn show_moved_window(&mut self) {
        self.link.background = false;
        self.set_occluded(false);
        self.relayout();
        self.clamp_scroll();
        self.request_redraw();
    }

    /// 接收移交来的窗口：按本项目的状态更新外观和布局，并画出一帧。
    fn adopt_window(&mut self, first: bool) {
        let theme = forced_theme(&self.appearance.theme_choice)
            .or_else(|| self.system_theme())
            .or_else(|| self.window.handle.as_ref().and_then(|w| w.theme()))
            .unwrap_or(Theme::Dark);
        self.set_theme(theme);
        self.sync_zoom();
        let title = self.window_title();
        self.set_window_title(title.as_deref().unwrap_or(winc_layout::PRODUCT_NAME));
        self.sync_fullscreen();
        self.sync_window_corners();
        self.set_occluded(false);
        if first {
            self.refresh_exclude();
            self.watch_folder();
            self.watch_extra_folders();
            self.load_run_configs_for_window();
            self.restore_terminal_for_window();
            self.restore_aux_for_window();
            self.restore_sidebar_for_window();
            if self.editor.active.is_none() && self.panels.sidebar.visible {
                self.set_focus(Focus::Tree);
            }
        }
        self.relayout();
        self.clamp_scroll();
        self.reveal_current_project();
        let focused = self.window.handle.as_ref().is_none_or(|w| w.has_focus());
        self.focus_changed(focused);
        self.redraw();
        #[cfg(target_os = "macos")]
        self.update_input_context();
    }
}
