//! 终端标签名字前的运行状态图标，终端面板的标签栏、竖向列表和编辑器标签共用。

use super::*;
use crate::app::terminal::{TabMark, TermActivity};

/// 图标右上角状态点的直径（逻辑像素）。
const BADGE: f32 = 5.0;

/// 以 `center` 为圆心绘制标签 `tab` 的图标：有程序运行时是转动的圆弧，Claude Code 空闲时是它的
/// 星芒图标，其余是终端图标；拆分的标签没有程序运行时是拆分指示器。`active` 时标签正在显示。
///
/// 等待处理、失败、完成未看以右上角的圆点表示；运行中由圆弧表示，不另加圆点。
pub(in crate::view) fn draw_tab_icon(
    app: &App,
    frame: &mut Frame<'_>,
    tab: &TermTab,
    center: (f32, f32),
    active: bool,
    clip: Rect,
) {
    let p = &*app.palette;
    match tab.group_activity() {
        TermActivity::Running => {
            app.link.spin_drawn.set(true);
            icons::spinner(frame, center, 5.0, icons::spin_turn(), p.accent, clip);
        }
        _ if tab.pane_count() > 1 => draw_split_indicator(app, frame, tab, center, active, clip),
        TermActivity::Claude => icons::claude(frame, center, clip),
        TermActivity::Idle => {
            let color = match tab.ended.is_some() {
                true => p.text_dim,
                false => p.text_muted,
            };
            icons::terminal(frame, center, color, clip);
        }
    }
    if let Some(mark) = tab.group_mark().filter(|&mark| mark != TabMark::Busy) {
        let (x, y) = (center.0 + 6.0, center.1 - 5.0);
        let badge = Rect::new(x - BADGE / 2.0, y - BADGE / 2.0, BADGE, BADGE);
        frame.rect_clipped(badge, BADGE / 2.0, mark_color(p, mark), clip);
    }
}
