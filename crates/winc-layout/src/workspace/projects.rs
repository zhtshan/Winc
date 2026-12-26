//! 项目列表栏的几何：窗口最左侧的一栏，每行一个项目。

use cpui_render::Rect;
use winc_theme::{TOP_BAR_END, TREE_ROW};

/// 项目列表栏占据的一列的宽度（逻辑像素），含卡片左侧的留白。
pub const PROJECT_LIST_WIDTH: f32 = 160.0;
/// 列表行与卡片左右两边的距离（逻辑像素）。
const INSET: f32 = 6.0;
/// 项目名后展开、收起箭头的宽度（逻辑像素）。
pub const PROJECT_TOGGLE: f32 = 16.0;

/// 返回项目行 `row` 中左边为 `x` 的展开、收起箭头。`x` 取决于项目名的排版宽度，绘制时确定。
pub fn project_toggle(row: Rect, x: f32) -> Rect {
    Rect::new(x, row.y, PROJECT_TOGGLE, row.h)
}

/// 返回列表卡片 `list` 中第 `at` 个项目的行。行从顶栏之下开始，顶栏一行留给红绿灯和窗口拖动。
pub fn project_row(list: Rect, at: usize) -> Rect {
    let y = TOP_BAR_END + at as f32 * TREE_ROW;
    Rect::new(list.x + INSET, y, (list.w - 2.0 * INSET).max(0.0), TREE_ROW)
}

/// 返回项目行 `row` 右端的「+」和「…」两个按钮。
pub fn project_buttons(row: Rect) -> (Rect, Rect) {
    let size = row.h;
    let more = Rect::new(row.right() - size, row.y, size, size);
    (Rect::new(more.x - size, row.y, size, size), more)
}

/// 返回点 (`x`, `y`) 处的行号。共有 `count` 行（项目和其下的终端）；超出卡片下沿的行不显示，也不能点击。
pub fn project_at(list: Rect, count: usize, x: f32, y: f32) -> Option<usize> {
    (0..count)
        .map(|at| (at, project_row(list, at)))
        .take_while(|(_, row)| row.bottom() <= list.bottom())
        .find(|(_, row)| row.contains(x, y))
        .map(|(at, _)| at)
}
