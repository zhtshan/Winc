//! 各窗口共用的状态（[`Shared`]）和它用到的类型。

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Weak};

use winc_config::State;
use winit::window::Window;

use super::{Request, UpdateState, WindowKey};

/// 文件树里复制的远端文件（[`Shared::remote_copy`]）。
///
/// 复制时系统剪贴板里写入 `text`；粘贴时剪贴板里仍是这段文字才取 `paths`，被其他程序或别的
/// 复制替换后不再取，也就不会把替换后的内容当成这次复制的文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteCopy {
    /// 复制的各项（虚拟路径）。
    pub paths: Vec<PathBuf>,
    /// 复制时写进系统剪贴板的文字：各项在远端主机上的路径，每行一个。粘贴到终端、聊天窗口时
    /// 得到的就是这些路径。
    pub text: String,
}

impl RemoteCopy {
    /// 剪贴板里读到的文字 `text` 是否还是复制时写入的那段（Windows 上换行可能读回为 `\r\n`）。
    pub fn holds(&self, text: &str) -> bool {
        text == self.text || text.replace("\r\n", "\n") == self.text
    }
}

pub(super) type PluginFsOp = (
    Option<WindowKey>,
    String,
    Box<dyn FnOnce() -> Result<crate::app::plugins::PluginOperation, String> + Send>,
);

#[derive(Default)]
pub(super) struct PendingPluginFs(pub(super) RefCell<Vec<PluginFsOp>>);

impl std::fmt::Debug for PendingPluginFs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("PendingPluginFs")
            .field(&self.0.borrow().len())
            .finish()
    }
}

/// 各窗口共用的一点状态：窗口通过它知道别的窗口开着什么、请本层做事、共用剪切的文件。
///
/// 只在界面线程上用。配置、主题、最近列表不在这里：每个窗口各存一个副本，由 [`Winc`]
/// 同步（见 [`Winc::sync_config`]）。
#[derive(Debug, Default)]
pub struct Shared {
    /// 本次运行中已经给出启用提示的项目和服务器。
    pub(crate) lsp_asked: RefCell<std::collections::HashSet<String>>,
    /// 各窗口共用的语言服务器进程：每个根目录和命令只启动一个进程。
    pub(crate) lsp: Rc<RefCell<crate::app::lsp::Hub>>,
    /// 各窗口共同使用的语言服务器许可。
    pub(crate) lsp_policy: crate::app::lsp::Policy,
    /// 各窗口共用的官方插件安装进度。
    pub(crate) official: crate::app::plugins::OfficialInstalls,
    /// 各窗口共用的保存后命令运行记录。
    pub(crate) plugin_save_runs: RefCell<crate::app::plugins::save_commands::SaveRuns>,
    /// 各窗口打开的目录；每处理完一个事件刷新一次。
    pub(super) roots: RefCell<Vec<(WindowKey, PathBuf)>>,
    /// 各窗口加入工作区的附加目录；与 `roots` 一同刷新。
    pub(super) extra: RefCell<Vec<(WindowKey, PathBuf)>>,
    /// SSH 连接由各窗口共用，重试时间和取消操作也按主机共享。
    pub(super) reconnect:
        RefCell<std::collections::HashMap<winc_backend::Target, super::reconnect::Retry>>,
    /// 各窗口打开的项目文件；每处理完一个事件刷新一次。
    pub(super) projects: RefCell<Vec<(WindowKey, PathBuf)>>,
    /// 各窗口已打开文档的路径（各窗口文档记录的写法，见 `Editor::document_path`）；每处理完
    /// 一个事件刷新一次。
    pub(super) documents: RefCell<Vec<(WindowKey, PathBuf)>>,
    /// 各窗口中尚未保存的插件文件页面所属插件；每处理完一个事件刷新一次。
    pub(super) dirty_plugin_pages: RefCell<Vec<(WindowKey, String)>>,
    pub(super) pending_plugin_fs: PendingPluginFs,
    /// 正在执行目录替换/删除的插件及其引用计数，期间禁止重新启动进程。
    pub(super) fs_locked_plugins: RefCell<std::collections::HashMap<String, usize>>,
    /// 窗口的个数（含关着、等着从程序坞叫回来的窗口）。
    pub(super) count: Cell<usize>,
    pub(super) requests: RefCell<Vec<Request>>,
    /// 文件树里剪切的各项：剪贴板里还是这些文件时，粘贴到文件树是把它们移过去（之后清掉）。
    ///
    /// 在一个窗口里剪切、到另一个窗口里粘贴也是移动，所以各窗口共用。
    pub cut_files: RefCell<Vec<PathBuf>>,
    /// 文件树里复制或剪切的远端文件。系统剪贴板的文件列表只能放本机文件，这些文件记在这里，
    /// 系统剪贴板里写的是它们在远端主机上的路径（见 [`RemoteCopy`]）。
    ///
    /// 在一个窗口里复制、到另一个窗口里粘贴也要认得，所以各窗口共用。
    pub remote_copy: RefCell<Option<RemoteCopy>>,
    /// 剪贴板的写入序号（见 `Clipboard::share_writes`）：在一个窗口中复制的内容使其他窗口中
    /// 尚未完成的复制图片失效，所以各窗口共用。
    pub clipboard_writes: Arc<AtomicU64>,
    /// 最近一次连接时在后台读好的远端项目文件；界面线程上不读取远端文件（见
    /// `App::folder_target`）。
    ///
    /// 项目可能在新窗口中打开，新窗口同样要用，所以各窗口共用。
    pub(crate) remote_project: RefCell<Option<crate::app::workspace::project::ProjectFolders>>,
    /// 退出前是否需要询问用户：有窗口存在未保存的文档，或者终端中有程序在运行。
    ///
    /// `AppKit` 的 `⌘Q` 回调读取该值，决定直接退出还是回到事件
    /// 循环询问。
    pub ask_on_quit: Arc<AtomicBool>,
    /// 后台检查更新找到的新版本号；各窗口的状态栏都提示该版本号，点击提示后打开更新窗口。
    pub update: RefCell<Option<String>>,
    /// 应用内更新的状态。
    pub update_state: RefCell<UpdateState>,
    /// 最近生成的窗口背景图层：各窗口共用同一张，没有窗口使用时释放。
    pub wallpaper: RefCell<std::rc::Weak<crate::app::WallpaperLayer>>,
    /// 各窗口的系统窗口；窗口增减时刷新。查询光标下是哪个窗口时用。
    pub(super) windows: RefCell<Vec<(WindowKey, Weak<Window>)>>,
    /// 进程是否以失败状态退出（见 [`Shared::fail_on_exit`]）。
    pub(super) failed: Cell<bool>,
    /// 测试中代替系统的查询：光标下最上层的窗口；为 `None` 时照常查询（测试中没有系统窗口）。
    #[cfg(test)]
    pub cursor_window: Cell<Option<WindowKey>>,
}

/// 返回 `path` 解开符号链接后的路径。路径不存在时（例如 `winc 新目录/新文件.txt`）解开最近
/// 一个存在的上级目录，再拼上其余部分；都无法解开时原样返回。
pub(crate) fn real_path(path: &Path) -> PathBuf {
    let real = |path: &Path| winc_config::files::canonicalize(path).ok();
    let found = path
        .ancestors()
        .find_map(|up| Some(real(up)?.join(path.strip_prefix(up).ok()?)));
    found.unwrap_or_else(|| path.to_path_buf())
}

impl Shared {
    /// 首次从启动状态取得许可；之后所有窗口共用同一份内存状态。
    pub(crate) fn lsp_policy(&self, state: &State) -> &RefCell<winc_config::LspState> {
        self.lsp_policy.state(&state.lsp)
    }

    /// 记下事件循环结束后进程以失败状态退出，例如 `--wait` 没有可等的标签。
    pub fn fail_on_exit(&self) {
        self.failed.set(true);
    }

    /// 事件循环结束后进程是否以失败状态退出（见 [`Shared::fail_on_exit`]）。
    pub fn fails_on_exit(&self) -> bool {
        self.failed.get()
    }

    /// 除 `except` 以外开着目录 `folder` 的窗口。
    ///
    /// 窗口记着的是打开时给的路径；写法不同时按真实路径比较（经过符号链接打开的、macOS 上
    /// `/var` 和 `/private/var`），见 [`winc_editor::same_folder`]。
    pub fn window_with(&self, folder: &Path, except: Option<WindowKey>) -> Option<WindowKey> {
        let roots = self.roots.borrow();
        let real = winc_config::files::canonicalize(folder).ok();
        let same = |root: &Path| {
            root == folder
                || real.as_ref().is_some_and(|real| {
                    winc_config::files::canonicalize(root).is_ok_and(|r| r == *real)
                })
        };
        let found = roots
            .iter()
            .find(|(key, root)| Some(*key) != except && same(root));
        found.map(|(key, _)| *key)
    }

    /// 除 `except` 以外的窗口开着的目录中，`folder` 本身或位于其中的一个；路径的比较同
    /// [`Self::window_with`]。
    pub fn root_inside(&self, folder: &Path, except: Option<WindowKey>) -> Option<PathBuf> {
        let roots = self.roots.borrow();
        let real = winc_config::files::canonicalize(folder).ok();
        let inside = |root: &Path| {
            root.starts_with(folder)
                || real.as_ref().is_some_and(|real| {
                    winc_config::files::canonicalize(root).is_ok_and(|r| r.starts_with(real))
                })
        };
        let found = (roots.iter()).find(|(key, root)| Some(*key) != except && inside(root));
        found.map(|(_, root)| root.clone())
    }

    /// 各窗口开着的目录，连同它们规范化后的路径（[`Self::window_with`] 认作同一个目录的写法），
    /// 以及打开的项目文件：现场以项目文件为键（见 `App::session_key`）。
    pub fn open_roots(&self) -> Vec<PathBuf> {
        let roots = self.roots.borrow();
        let real = |root: &PathBuf| winc_config::files::canonicalize(root).ok();
        let roots = roots
            .iter()
            .flat_map(|(_, root)| [Some(root.clone()), real(root)]);
        let projects = self.projects.borrow();
        let projects = projects.iter().map(|(_, project)| project.clone());
        roots.flatten().chain(projects).collect()
    }

    /// 开着包含 `path` 的目录（打开的目录或加入工作区的附加目录）的窗口；有几个时（嵌套的
    /// 目录）取最里面的一个。
    pub fn window_containing(&self, path: &Path) -> Option<WindowKey> {
        let (roots, extra) = (self.roots.borrow(), self.extra.borrow());
        // 写法不同时按真实路径比较。
        let real = real_path(path);
        let inside = roots.iter().chain(extra.iter()).filter(|(_, root)| {
            path.starts_with(root)
                || winc_config::files::canonicalize(root).is_ok_and(|r| real.starts_with(r))
        });
        let deepest = inside.max_by_key(|(_, root)| root.components().count());
        deepest.map(|(key, _)| *key)
    }

    /// 返回光标所在位置最上层的、`except` 以外的本进程窗口；光标下是其他应用的窗口、桌面，或
    /// 平台不支持查询时返回 `None`。
    ///
    /// 只在 macOS 和 Windows 上查询：X11 上光标下的顶层窗口是窗口管理器的外框，Wayland 不提供
    /// 光标的全局位置。耗时与窗口数成正比，每个窗口一次系统调用。
    pub fn window_at_cursor(&self, except: Option<WindowKey>) -> Option<WindowKey> {
        #[cfg(test)]
        if let Some(key) = self.cursor_window.get() {
            return (Some(key) != except).then_some(key);
        }
        #[cfg(target_os = "macos")]
        let topmost = crate::macos::topmost_at_cursor;
        #[cfg(windows)]
        let topmost = crate::windows::topmost_at_cursor;
        #[cfg(not(any(target_os = "macos", windows)))]
        let topmost = |_: &Window| false;
        let windows = self.windows.borrow();
        let found = windows.iter().find(|(key, window)| {
            Some(*key) != except && window.upgrade().is_some_and(|window| topmost(&window))
        });
        found.map(|(key, _)| *key)
    }

    /// 除 `except` 以外是否有窗口打开了 `path`；按各窗口文档记录的路径逐字比较，不访问磁盘。
    ///
    /// 耗时与各窗口打开的文档数成正比。
    pub fn opened_elsewhere(&self, path: &Path, except: Option<WindowKey>) -> bool {
        let documents = self.documents.borrow();
        documents
            .iter()
            .any(|(key, open)| Some(*key) != except && open == path)
    }

    /// 是否还有别的窗口。
    pub fn others(&self) -> bool {
        self.count.get() > 1
    }

    /// 除 `except` 以外是否有窗口持有指定插件（`None` 表示任意插件）的未保存文件页面。
    pub(crate) fn has_other_dirty_plugin_page(
        &self,
        except: Option<WindowKey>,
        plugin: Option<&str>,
    ) -> bool {
        self.dirty_plugin_pages
            .borrow()
            .iter()
            .any(|(key, id)| Some(*key) != except && plugin.is_none_or(|p| p == id))
    }

    /// 登记一个须先在所有窗口停止指定插件进程再执行的安装或移除操作。
    pub(crate) fn queue_plugin_fs_op(
        &self,
        from: Option<WindowKey>,
        plugin: String,
        work: Box<dyn FnOnce() -> Result<crate::app::plugins::PluginOperation, String> + Send>,
    ) {
        self.pending_plugin_fs
            .0
            .borrow_mut()
            .push((from, plugin, work));
    }

    /// 记录请求 `request`，由 [`Winc`] 在处理完当前事件后执行。
    pub fn request(&self, request: Request) {
        self.requests.borrow_mut().push(request);
    }
}
