//! 项目列表栏的几何：窗口最左侧的一栏，每行一个项目。

use cpui_render::Rect;
use winc_theme::{
    BUTTON, BUTTON_SMALL, ISLAND_MARGIN, SIDEBAR_HEADER, SIDEBAR_WIDTH, TOP_BAR, TOP_BAR_END,
    TREE_ROW,
};

/// 项目列表栏占据的一列的默认宽度（逻辑像素），含卡片左侧的留白。
pub const PROJECT_LIST_WIDTH: f32 = 160.0;
/// 拖动调整列表栏时的最小宽度（逻辑像素）。
pub const PROJECT_LIST_MIN_WIDTH: f32 = 130.0;
/// 拖动调整列表栏时的最大宽度（逻辑像素）。
pub const PROJECT_LIST_MAX_WIDTH: f32 = 400.0;
/// 列表行与卡片左右两边的距离（逻辑像素）。
const INSET: f32 = 6.0;
/// 项目名后展开、收起箭头的宽度（逻辑像素）。
pub const PROJECT_TOGGLE: f32 = 16.0;

/// 返回项目行 `row` 中左边为 `x` 的展开、收起箭头。`x` 取决于项目名的排版宽度，绘制时确定。
pub fn project_toggle(row: Rect, x: f32) -> Rect {
    Rect::new(x, row.y, PROJECT_TOGGLE, row.h)
}

/// 返回列表卡片 `list` 右缘拖动调整宽度的区域；不含顶栏一行，那里用于拖动窗口。列表栏不显示时
/// 为空矩形。
pub fn project_splitter(list: Rect) -> Rect {
    if list.w <= 0.0 {
        return Rect::default();
    }
    let y = TOP_BAR_END;
    Rect::new(list.right() - 3.0, y, 8.0, (list.bottom() - y).max(0.0))
}

/// 返回顶栏中列表栏的显示、隐藏按钮，位于红绿灯（右端在 `left_end`）右侧，列表栏显示与否位置
/// 不变。
pub fn projects_toggle(left_end: f32) -> Rect {
    let x = crate::workspace::sidebar::first_button_x(SIDEBAR_WIDTH, left_end);
    Rect::new(x, ISLAND_MARGIN + (TOP_BAR - BUTTON) / 2.0, BUTTON, BUTTON)
}

/// 返回列表卡片 `list` 的标题行，与侧栏的标题行等高。
pub fn project_header(list: Rect) -> Rect {
    Rect::new(list.x, TOP_BAR_END, list.w, SIDEBAR_HEADER)
}

/// 返回标题行右端的「添加项目」按钮。
pub fn project_new_button(list: Rect) -> Rect {
    let header = project_header(list);
    let y = header.y + (header.h - BUTTON_SMALL) / 2.0;
    Rect::new(
        header.right() - INSET - BUTTON_SMALL,
        y,
        BUTTON_SMALL,
        BUTTON_SMALL,
    )
}

/// 返回列表卡片 `list` 中各行的可见区域。行从标题行之下开始，顶栏一行留给红绿灯和窗口拖动。
pub fn project_body(list: Rect) -> Rect {
    let y = project_header(list).bottom();
    Rect::new(list.x, y, list.w, (list.bottom() - y).max(0.0))
}

/// 返回列表卡片 `list` 中第 `at` 行向上滚动 `scroll`（逻辑像素）后的位置，可能超出可见区域。
pub fn project_row(list: Rect, at: usize, scroll: f32) -> Rect {
    let y = project_body(list).y + at as f32 * TREE_ROW - scroll;
    Rect::new(list.x + INSET, y, (list.w - 2.0 * INSET).max(0.0), TREE_ROW)
}

/// 返回共 `count` 行时最多能向上滚动的距离（逻辑像素）。
pub fn project_max_scroll(list: Rect, count: usize) -> f32 {
    (count as f32 * TREE_ROW - project_body(list).h).max(0.0)
}

/// 返回项目行 `row` 右端的「+」和「…」两个按钮。
pub fn project_buttons(row: Rect) -> (Rect, Rect) {
    let size = row.h;
    let more = Rect::new(row.right() - size, row.y, size, size);
    (Rect::new(more.x - size, row.y, size, size), more)
}

/// 返回点 (`x`, `y`) 处的行号。共有 `count` 行（项目和其下的终端），只有可见区域内的部分能点击。
pub fn project_at(list: Rect, count: usize, scroll: f32, x: f32, y: f32) -> Option<usize> {
    if !project_body(list).contains(x, y) {
        return None;
    }
    (0..count).find(|&at| project_row(list, at, scroll).contains(x, y))
}
