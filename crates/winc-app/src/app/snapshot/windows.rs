//! 单进程多窗口（`crate::winc`）的测试：关闭单个窗口、⌘Q 退出全部、切换到开着目录的窗口、
//! 窗口之间同步设置与被剪切的文件。
//!
//! 测试没有事件循环，每步之后手动执行一次应用层收尾
//! （`settle_for_test`）。

use super::*;
#[cfg(unix)]
use crate::app::input::context_menu::MenuEntry;
#[cfg(unix)]
use crate::app::workspace::project_list::ProjectRow;
use crate::winc::{Request, Winc};

#[test]
fn remote_reads_follow_the_submitting_window_across_focus_changes_and_reused_threads() {
    use winc_backend::remote::read_window;

    let mut winc = Winc::new(None, None);
    let first = winc.add_detached(blank_app(false));
    let second = winc.add_detached(blank_app(false));
    let check = |key: crate::winc::WindowKey| move || assert_eq!(read_window(), Some(key.number()));
    let delayed = winc.app(first).window_job(check(first));
    winc.set_active(second);
    let active = winc.app(second).window_job(check(second));
    std::thread::spawn(move || {
        delayed();
        active();
        assert_eq!(read_window(), None);
    })
    .join()
    .unwrap();
}

/// 两个窗口：第一个开着 `name` 目录里的 `src/main.rs`，第二个在开始页。
fn two_windows(
    name: &str,
) -> (
    Winc,
    crate::winc::WindowKey,
    crate::winc::WindowKey,
    PathBuf,
) {
    let dir = search_folder(name);
    let mut winc = Winc::new(None, None);
    let a = winc.add_detached(app_with(&dir.join("src/main.rs"), false));
    let b = winc.add_detached(blank_app(false));
    (winc, a, b, dir)
}

#[test]
fn closing_a_window_without_a_folder_asks_about_unsaved_files() {
    let (mut winc, a, b, dir) = two_windows("windows-close-untitled");
    let root = super::workspace::session::backup_root("windows-close-untitled");
    for key in [a, b] {
        winc.app(key).backup.root = Some(root.clone());
    }
    // 没开目录的窗口中有未保存的笔记：备份没有之后恢复的时机，关闭前必须询问。
    winc.app(b).new_file();
    winc.app(b).run(Command::Insert("笔记".into()));
    winc.app(b).request_close_window();
    assert!(winc.app(b).closing.prompt.is_some() && !winc.app(b).window.hidden);
    winc.app(b).answer_save_prompt(SaveChoice::Cancel);
    winc.settle_for_test();
    assert_eq!(winc.keys(), [a, b], "取消了就留着");

    // 开着目录的窗口仍然不询问：内容写入备份，以后打开该目录时恢复。
    winc.app(a).run(Command::Insert("// 还没存\n".into()));
    winc.app(a).request_close_window();
    assert!(winc.app(a).closing.prompt.is_none() && winc.app(a).window.hidden);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_destroyed_window_keeps_its_unsaved_document_in_the_original_slot() {
    let mut winc = Winc::new(None, None);
    let key = winc.add_detached(blank_app(false));
    let other = winc.add_detached(blank_app(false));
    winc.set_active(other);

    let app = winc.app(key);
    app.new_file();
    app.run(Command::Insert("未保存".into()));
    app.window_destroyed();
    assert!(app.frame.renderer.is_none());

    // 按焦点重建会把编辑会话交给另一个窗口，标成已关闭则会在收尾时丢弃它。
    let (requests, exit) = winc.settle_for_test();
    assert!(!exit && requests.contains(&Request::Focus(key, None)));
    let doc = winc.app(key).editor.active().unwrap();
    assert_eq!(doc.text().rope().unwrap(), "未保存");
}

#[test]
fn quitting_still_asks_if_a_terminal_becomes_busy_after_window_destruction() {
    use winit::keyboard::{Key, NamedKey};

    let mut winc = Winc::new(None, None);
    let key = winc.add_detached(blank_app(false));
    let app = winc.app(key);
    let tab = crate::app::terminal::TermTab::new(1, app.terminal_size());
    app.terminal.tabs.push(tab);
    app.config.confirm_close = Some(false);
    app.window_destroyed();
    winc.settle_for_test();

    let app = winc.app(key);
    app.terminal.tabs[0].process = "vim".into();
    app.ask_quit();
    let (requests, exit) = winc.settle_for_test();
    assert!(!exit && requests.contains(&Request::Focus(key, None)));
    let app = winc.app(key);
    assert!(app.alert_key(&Key::Named(NamedKey::Escape), false));
    assert!(!app.closing_pending() && app.terminal_busy());
}

#[test]
fn reopening_a_hidden_window_shows_the_startup_view() {
    let (mut winc, _a, b, dir) = two_windows("windows-reopen-startup");
    winc.app(b).config.startup_view = Some(winc_config::StartupView::NewFile);
    winc.app(b).show_startup_view();
    assert!(winc.app(b).startup_file_index().is_some());

    // 窗口被隐藏时标签已清空，点击程序坞图标时换上启动页面再显示。
    winc.app(b).request_close_window();
    assert!(winc.app(b).window.hidden && winc.app(b).editor.tab_count() == 0);
    winc.app(b).reopen_window();
    assert!(!winc.app(b).window.hidden);
    assert_eq!(winc.app(b).editor.tab_count(), 1);
    assert!(winc.app(b).startup_file_index().is_some());

    // 已显示的窗口不受影响。
    winc.app(b).new_file();
    winc.app(b).reopen_window();
    assert_eq!(winc.app(b).editor.tab_count(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cancelling_in_one_window_calls_the_whole_quit_off() {
    let (mut winc, a, b, dir) = two_windows("windows-quit-cancel");
    // 第二个窗口有不能热退出的修改：退出时要问。
    winc.app(b).config.hot_exit = Some(false);
    winc.app(b).new_file();
    winc.app(b).run(Command::Insert("x".into()));
    winc.set_active(b);

    winc.app(a).request_quit();
    let (_, exit) = winc.settle_for_test();
    assert!(
        !exit && winc.app(b).closing.prompt.is_some(),
        "第二个窗口在问"
    );
    assert!(winc.app(a).closing.quit_requested);

    winc.app(b).answer_save_prompt(SaveChoice::Cancel);
    let (_, exit) = winc.settle_for_test();
    assert!(!exit);
    assert!(
        !winc.app(a).closing.quit_requested,
        "取消了：已经同意退出的窗口照常开着"
    );
    assert!(!winc.app(b).closing.quit_requested);

    // 再退一次，这次不保存：都退了。
    winc.app(a).request_quit();
    winc.settle_for_test();
    winc.app(b).answer_save_prompt(SaveChoice::Discard);
    let (_, exit) = winc.settle_for_test();
    assert!(exit);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 一个窗口同意退出以后、另一个窗口还在询问时又做了修改：全部同意后重新询问它，不直接退出。
#[test]
fn a_window_edited_after_agreeing_to_quit_is_asked_again() {
    let (mut winc, a, b, dir) = two_windows("windows-quit-edited");
    for key in [a, b] {
        winc.app(key).config.hot_exit = Some(false);
    }
    winc.app(b).new_file();
    winc.app(b).run(Command::Insert("x".into()));
    winc.set_active(b);

    winc.app(a).request_quit();
    let (_, exit) = winc.settle_for_test();
    assert!(!exit && winc.app(a).closing.quit_requested);
    assert!(winc.app(b).closing.prompt.is_some());

    // 第二个窗口的询问是窗口内的，第一个窗口仍可编辑。
    winc.app(a).new_file();
    winc.app(a).run(Command::Insert("后来写的".into()));
    winc.app(b).answer_save_prompt(SaveChoice::Discard);
    let (_, exit) = winc.settle_for_test();
    assert!(!exit, "第一个窗口有了新的修改，不能直接退出");
    assert!(winc.app(a).closing.prompt.is_some());

    // 选了不保存、之后没有再修改：这次退出。
    winc.app(a).answer_save_prompt(SaveChoice::Discard);
    let (_, exit) = winc.settle_for_test();
    assert!(exit);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 退出询问期间新开的窗口也要询问，其中未保存的内容不随退出丢失。
#[test]
fn a_window_opened_while_quitting_is_asked_too() {
    let (mut winc, a, b, dir) = two_windows("windows-quit-opened");
    winc.app(b).config.hot_exit = Some(false);
    winc.app(b).new_file();
    winc.app(b).run(Command::Insert("x".into()));
    winc.app(a).request_quit();
    winc.settle_for_test();
    assert!(winc.app(b).closing.prompt.is_some());

    let c = winc.add_detached(blank_app(false));
    winc.app(c).config.hot_exit = Some(false);
    winc.app(c).new_file();
    winc.app(c).run(Command::Insert("后来写的".into()));
    winc.app(b).answer_save_prompt(SaveChoice::Discard);
    let (_, exit) = winc.settle_for_test();
    assert!(!exit && winc.app(c).closing.prompt.is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn settings_written_back_keep_what_was_edited_in_the_file_meanwhile() {
    let (mut winc, a, b, dir) = two_windows("windows-config-edits");
    let path = dir.join("config.json");
    for key in [a, b] {
        winc.app(key).store.config_path = Some(path.clone());
    }
    // 程序运行期间，用户在 winc 之外手动修改了配置文件，之后在设置页中修改了另一项。
    std::fs::write(&path, r#"{"editor": {"size": 16}}"#).unwrap();
    winc.app(a).settings_toggle(Setting::WordWrap);
    winc.settle_for_test();

    let (config, _) = Config::load_from(&path);
    assert_eq!(
        (config.editor_size, config.word_wrap),
        (Some(16.0), Some(true))
    );
    // 手动修改的字号没有被覆盖，两个窗口都已应用。
    for key in [a, b] {
        assert_eq!(winc.app(key).config, config);
        assert_eq!(winc.app(key).fonts.code, 16.0);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn standalone_tabs_reopen_in_order_and_keep_the_requested_file_active() {
    let dir = search_folder("windows-restore-standalone");
    let state_path = dir.join("state.json");
    let a = dir.join("a.txt");
    let b = dir.join("src/main.rs");
    let new = dir.join("new.txt");
    std::fs::write(&a, "a").unwrap();
    std::fs::write(&new, "new").unwrap();
    let mut app = blank_app(false);
    app.open_path(&a);
    app.open_path(&b);
    assert!(app.editor.root().is_none());
    app.activate_tab(0);
    app.panels.sidebar.visible = true;
    app.panels.open_editors.visible = true;
    let template = crate::winc::Template {
        config_path: None,
        state_path: Some(state_path.clone()),
        backup_root: None,
        themes: Arc::new(Themes::built_in()),
    };
    let mut winc = Winc::new(None, Some(template));
    let window = winc.add_detached(app);
    winc.set_active(window);
    winc.remember_windows_for_test();
    let state = State::load_from(&state_path);
    assert!(state.last.is_none() && state.sessions.is_empty());

    // 没有记录开关的无目录窗口默认收起，手动展开后保存的现场应恢复两个面板。
    let legacy = State::parse(r#"{"standalone":{"files":["a.txt"]}}"#);
    let app = winc.app(window);
    app.restore_standalone_panels(legacy.standalone.as_ref().unwrap());
    assert!(!app.sidebar_open() && !app.open_editors_enabled());
    app.restore_standalone_panels(state.standalone.as_ref().unwrap());
    assert!(app.sidebar_open() && app.open_editors_enabled());

    let launch = |args: &crate::cli::Args, config: &Config| {
        let mut editor = Editor::default();
        let opened = crate::open_targets(&mut editor, args);
        assert!(opened.problems.is_empty());
        let session = crate::standalone_at_launch(&state, config, args, &editor, &opened);
        crate::app::restore_at_launch(&mut editor, session, None);
        editor
    };
    let config = Config::default();
    let args = crate::cli::Args::default();
    let editor = launch(&args, &config);
    assert_eq!(editor.active().unwrap().name(), "a.txt");

    let mut args = crate::cli::Args {
        targets: vec![crate::cli::Target::path(new)],
        ..Default::default()
    };
    let editor = launch(&args, &config);
    let names: Vec<_> = editor.documents.iter().map(|doc| doc.name()).collect();
    assert_eq!(names, ["a.txt", "main.rs", "new.txt"]);
    assert_eq!(editor.active().unwrap().name(), "new.txt");
    assert!(editor.root().is_none());

    args.targets[0] = crate::cli::Target::path(a);
    let editor = launch(&args, &config);
    // 打开的文件已在恢复的标签中：留在原来的位置，成为当前标签。
    let names: Vec<_> = editor.documents.iter().map(|doc| doc.name()).collect();
    assert_eq!(names, ["a.txt", "main.rs"]);
    assert_eq!(editor.active().unwrap().name(), "a.txt");

    args.wait = true;
    assert_eq!(launch(&args, &config).documents.len(), 1);
    args.wait = false;
    let disabled = Config {
        restore_folder: Some(false),
        ..Default::default()
    };
    assert_eq!(launch(&args, &disabled).documents.len(), 1);

    args.targets[0] = crate::cli::Target::path(dir.clone());
    let editor = launch(&args, &config);
    assert!(editor.root().is_some() && editor.documents.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 「移到新窗口」把选中的标签整个交出去：本窗口不再有它们，也不记入最近关闭的标签；新窗口里
/// 是同一份内容，未保存的修改、撤销记录和光标都在，未命名的文档同样移过去。
#[test]
fn tabs_moved_to_a_new_window_keep_unsaved_changes_and_undo() {
    let (mut winc, a, _, dir) = two_windows("windows-tab-move");
    let app = winc.app(a);
    let main = app.editor.active().unwrap().id;
    app.select(0, 0);
    app.run(Command::Insert("// 还没存\n".into()));
    app.new_file();
    app.run(Command::Insert("草稿".into()));
    let draft = app.editor.active().unwrap().id;
    app.tabs.marked = vec![main, draft];
    app.open_context_menu(MenuTarget::Tab(draft), (0.0, 0.0));
    assert!(menu_commands(app).contains(&(MenuCommand::MoveToNewWindow, true)));
    app.run_menu_command(MenuCommand::MoveToNewWindow);

    let (requests, _) = winc.settle_for_test();
    let [Request::MoveToNewWindow(from, handoff)] = requests.as_slice() else {
        panic!("{requests:?}");
    };
    assert_eq!(*from, a);
    let source = winc.app(a);
    assert!(source.editor.document(main).is_none() && source.editor.document(draft).is_none());
    assert!(source.history.closed.is_empty());

    let c = winc.add_detached(blank_app(false));
    winc.app(c).adopt_documents(handoff.take());
    let app = winc.app(c);
    let texts: Vec<String> = (app.editor.tabs().iter())
        .map(|d| d.text_range(0, usize::MAX).unwrap())
        .collect();
    assert!(texts[0].starts_with("// 还没存\nfn main"), "{texts:?}");
    assert_eq!(texts[1], "草稿");
    assert_eq!(
        app.editor.tabs()[0].path.as_deref(),
        Some(dir.join("src/main.rs").as_path())
    );
    assert!(app.editor.tabs().iter().all(|d| d.is_dirty()));
    assert_eq!(
        app.editor
            .active()
            .map(|d| d.text_range(0, usize::MAX).unwrap()),
        Some("草稿".into())
    );
    app.run(Command::Undo);
    assert_eq!(
        app.editor
            .active()
            .unwrap()
            .text_range(0, usize::MAX)
            .unwrap(),
        ""
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 「复制到新窗口」在新窗口中打开所选标签的副本（含未保存内容与未命名文档），同时保留原窗口中的标签。
#[test]
fn tabs_copied_to_a_new_window_keep_source_and_unsaved_content() {
    let (mut winc, a, _, dir) = two_windows("windows-tab-copy");
    let app = winc.app(a);
    let main = app.editor.active().unwrap().id;
    app.select(0, 0);
    app.run(Command::Insert("// 副本测试\n".into()));
    app.new_file();
    app.run(Command::Insert("未保存草稿".into()));
    let draft = app.editor.active().unwrap().id;
    app.tabs.marked = vec![main, draft];
    app.open_context_menu(MenuTarget::Tab(draft), (0.0, 0.0));
    assert!(menu_commands(app).contains(&(MenuCommand::CopyToNewWindow, true)));
    app.run_menu_command(MenuCommand::CopyToNewWindow);

    let (requests, _) = winc.settle_for_test();
    let [Request::CopyToNewWindow(handoff)] = requests.as_slice() else {
        panic!("{requests:?}");
    };
    let source = winc.app(a);
    assert!(source.editor.document(main).is_some() && source.editor.document(draft).is_some());

    let c = winc.add_detached(blank_app(false));
    winc.app(c).adopt_documents(handoff.take());
    let copied = winc.app(c);
    let texts: Vec<String> = (copied.editor.tabs().iter())
        .map(|d| d.text_range(0, usize::MAX).unwrap())
        .collect();
    assert!(texts[0].starts_with("// 副本测试\nfn main"), "{texts:?}");
    assert_eq!(texts[1], "未保存草稿");
    assert_eq!(
        copied.editor.tabs()[0].path.as_deref(),
        Some(dir.join("src/main.rs").as_path())
    );
    assert!(copied.editor.tabs().iter().all(|d| d.is_dirty()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 选定目标之后目标窗口才打开同一文件时，原文档留在来源窗口，草稿仍可移入。
#[test]
fn moving_tabs_checks_the_live_target_and_keeps_duplicates() {
    let (mut winc, a, b, dir) = two_windows("windows-tab-target");
    let source = winc.app(a);
    let file = source.editor.active().unwrap().id;
    source.run(Command::Insert("修改".into()));
    source.new_file();
    source.run(Command::Insert("草稿".into()));
    let draft = source.editor.active().unwrap().id;
    source.tabs.marked = vec![file, draft];
    source.open_context_menu(MenuTarget::Tab(draft), (0.0, 0.0));
    assert!(menu_commands(source).contains(&(MenuCommand::MoveToOtherWindow, true)));
    source.run_menu_command(MenuCommand::MoveToOtherWindow);
    let (mut requests, _) = winc.settle_for_test();
    let Some(Request::PickTabWindow(from, ids)) = requests.pop() else {
        panic!("{requests:?}");
    };
    winc.pick_tab_window(from, ids);
    winc.app(a).tabs.marked.clear();
    winc.app(a).picker_accept();
    let (mut requests, _) = winc.settle_for_test();
    let Some(Request::MoveTabs(from, to, tabs)) = requests.pop() else {
        panic!("{requests:?}");
    };
    assert_eq!((from, to), (a, b));
    let closed = winc.add_detached(blank_app(false));
    winc.app(closed).request_close_window();
    winc.settle_for_test();
    winc.move_tabs(from, closed, tabs.clone());
    assert!(winc.app(a).editor.document(draft).is_some());
    winc.app(b).editor.open_tab(&dir.join("src/main.rs"));
    winc.move_tabs(from, to, tabs);
    let source = winc.app(a);
    assert!(source.editor.document(file).unwrap().is_dirty());
    assert!(source.editor.document(draft).is_none());
    let target = winc.app(b);
    assert_eq!(target.editor.documents.len(), 2);
    let moved = target.editor.active().unwrap();
    assert_eq!(moved.text_range(0, usize::MAX).unwrap(), "草稿");
    delete_for_test(&dir).unwrap();
}

#[test]
fn move_tabs_skips_closing_or_busy_target_and_provisional_docs() {
    let mut winc = Winc::new(None, None);
    let a = winc.add_detached(blank_app(false));
    let b = winc.add_detached(blank_app(false));

    // 来源窗口 A 有未保存草稿。
    winc.app(a).press_new_tab();
    winc.app(a).run(Command::Insert("未保存内容".into()));
    let draft = winc.app(a).editor.active().unwrap().id;
    let tabs = vec![crate::winc::MovingTab {
        id: draft,
        path: None,
        real: None,
    }];

    // 目标窗口 B 进入关闭确认流程（P1）：不能作为目标窗口，草稿必须保留在 A。
    winc.app(b).press_new_tab();
    winc.app(b).run(Command::Insert("B修改".into()));
    winc.app(b).request_close_window();
    assert!(winc.app(b).closing_pending());
    assert!(!winc.app(b).accepts_moved_tabs());
    winc.move_tabs(a, b, tabs.clone());
    assert!(winc.app(a).editor.document(draft).is_some());

    // 目标窗口 B 打开「在文件中查找」对话框（P2）：不能抢夺焦点接收标签。
    let c = winc.add_detached(blank_app(false));
    winc.app(c).search_dialog.open = true;
    assert!(!winc.app(c).accepts_moved_tabs());
    winc.move_tabs(a, c, tabs.clone());
    assert!(winc.app(a).editor.document(draft).is_some());

    // 正在进行 LSP 临时重命名的文档（P2）不可移动。
    winc.app(a).editor.active_mut().unwrap().begin_provisional();
    assert!(!crate::app::workspace::tab_windows::movable(
        winc.app(a).editor.active().unwrap()
    ));
    winc.app(a).editor.active_mut().unwrap().end_provisional();
    assert!(crate::app::workspace::tab_windows::movable(
        winc.app(a).editor.active().unwrap()
    ));

    // 目标窗口恢复空闲后正常接收标签，且若 Git 面板处于最大化会先恢复编辑区可见（P2）。
    winc.app(c).search_dialog.open = false;
    winc.app(c).config.git_enabled = Some(true);
    winc.app(c).git.panel.open = true;
    winc.app(c).git.panel.full = true;
    winc.move_tabs(a, c, tabs);
    assert!(winc.app(a).editor.document(draft).is_none());
    assert!(!winc.app(c).git.panel.full);
    assert_eq!(
        winc.app(c)
            .editor
            .active()
            .unwrap()
            .text_range(0, usize::MAX)
            .unwrap(),
        "未保存内容"
    );
}

/// 一个开着项目 `a`、项目列表中另有项目 `b` 的窗口，应用层能新建项目。
fn two_projects(name: &str) -> (Winc, crate::winc::WindowKey, PathBuf, PathBuf) {
    let a = search_folder(&format!("{name}-a"));
    let b = search_folder(&format!("{name}-b"));
    let template = crate::winc::Template {
        config_path: None,
        state_path: None,
        backup_root: None,
        themes: Arc::new(winc_theme::Themes::built_in()),
    };
    let mut winc = Winc::new(None, Some(template));
    let key = winc.add_detached(app_with(&a.join("src/main.rs"), false));
    let other = b.clone();
    let app = winc.app(key);
    let first = a.join("src");
    // 最近打开的排在前面：列表中依次是 a、b。
    app.update_state(move |state| {
        state.remember(&other);
        state.remember(&first);
    });
    app.relayout();
    // 列表栏的内容由应用层同步。
    winc.settle_for_test();
    (winc, key, a, b)
}

/// 在 `from` 的窗口中打开目录 `folder`，作为本窗口的另一个项目。
fn open_project(winc: &mut Winc, from: crate::winc::WindowKey, folder: &Path) {
    winc.app(from).add_picked_project(folder.to_path_buf());
    winc.settle_for_test();
}

/// 点击项目列表中第 `at` 行，返回随后显示的项目。
fn click_project(winc: &mut Winc, from: crate::winc::WindowKey, at: usize) {
    let app = winc.app(from);
    let row = winc_layout::project_row(app.layout.projects, at, 0.0);
    // 与上一次点击分开，不算连击。
    app.pointer.last_click = None;
    click(app, (row.x + row.w / 2.0, row.y + row.h / 2.0));
    winc.settle_for_test();
}

#[test]
fn switching_projects_keeps_the_background_project_as_it_was() {
    let (mut winc, first, a, b) = two_projects("windows-switch-project");
    winc.app(first).run(Command::Insert("// 未保存\n".into()));

    open_project(&mut winc, first, &b);
    let second = winc.keys()[1];
    assert_eq!(winc.app(second).editor.root(), Some(b.as_path()));
    assert!(winc.app(second).frame.renderer.is_some());
    assert!(winc.app(first).frame.renderer.is_none());
    // 正在打开的项目不能从最近列表中单独移除，清空时也保留。
    let app = winc.app(second);
    let listed = app.state.recent.clone();
    assert_eq!(listed, [b.clone(), a.join("src")], "刚切到的项目排在最前");
    app.remove_recent(a.join("src"), true);
    app.clear_recent();
    assert_eq!(app.state.recent, listed);
    // 后台项目不算作窗口：只有一个系统窗口时，关闭它按最后一个窗口处理。
    assert!(!winc.app(second).link.shared.others());
    // 转入后台的项目的现场仍待记录。
    assert!(winc.app(first).window.session_due);

    // 本窗口中的项目顺序固定：a 仍在第一行。
    click_project(&mut winc, second, 0);
    assert_eq!(winc.keys(), [first, second], "切回已建立的项目，不再新建");
    let app = winc.app(first);
    assert!(app.frame.renderer.is_some());
    assert!(app.editor.active().unwrap().history.has_changes());
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}

/// 在此窗口打开另一个目录：作为新项目加入，原项目中运行着程序的终端保留在后台，不询问。
#[cfg(unix)]
#[test]
fn opening_a_folder_keeps_the_running_terminals_of_the_current_project() {
    let (mut winc, first, a, b) = two_projects("windows-open-folder-busy");
    super::terminal::show_terminal(winc.app(first), "");
    let app = winc.app(first);
    app.terminal.tabs[0].process = "vim".into();
    app.config.open_folder_in_new_window = Some(false);
    app.open_folder(&b);
    assert!(app.closing.confirming.is_none());
    winc.settle_for_test();

    let second = winc.keys()[1];
    assert_eq!(winc.app(second).editor.root(), Some(b.as_path()));
    let app = winc.app(first);
    assert_eq!(app.editor.root(), Some(a.join("src").as_path()));
    assert_eq!(app.terminal.tabs[0].process, "vim");
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}

/// 切换项目时本窗口的项目不重排；清空最近列表后仍列出。
#[test]
fn switching_keeps_the_order_of_the_window_projects() {
    let (mut winc, first, a, b) = two_projects("windows-double-click-project");
    open_project(&mut winc, first, &b);
    let second = winc.keys()[1];
    click_project(&mut winc, second, 0);
    let app = winc.app(first);
    assert!(app.frame.renderer.is_some());
    let src = a.join("src");
    let order: Vec<_> = app.window_projects().collect();
    assert_eq!(order, [src.as_path(), b.as_path()]);
    // 最近列表为空时，两个正在打开的项目仍然列出。
    app.state.clear_recent(&[]);
    assert_eq!(app.project_rows().count(), 2);
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}

/// 经「…」菜单上移项目。
#[test]
fn the_project_row_menu_moves_a_project_up() {
    let (mut winc, first, a, b) = two_projects("windows-move-project");
    open_project(&mut winc, first, &b);
    let second = winc.keys()[1];
    click_project(&mut winc, second, 0);

    let app = winc.app(first);
    let row = winc_layout::project_row(app.layout.projects, 1, 0.0);
    let (_, more) = winc_layout::project_buttons(row);
    click(app, (more.x + more.w / 2.0, more.y + more.h / 2.0));
    app.run_menu_command(MenuCommand::ProjectMove(crate::winc::ProjectShift::Up));
    winc.settle_for_test();

    let src = a.join("src");
    let order: Vec<_> = winc.app(first).window_projects().collect();
    assert_eq!(order, [b.as_path(), src.as_path()]);
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}

/// 从项目菜单给后台项目新建工作树：先切到该项目，读到仓库状态后打开对话框；建好后加入列表
/// 并显示，原来的项目和终端都留着。
#[cfg(unix)]
#[test]
fn a_worktree_created_from_the_project_menu_joins_the_list() {
    let (mut winc, first, a, b) = two_projects("windows-new-worktree");
    if !super::git::make_repo(&b) {
        return;
    }
    winc.app(first).config.git_enabled = Some(true);
    open_project(&mut winc, first, &b);
    let second = winc.keys()[1];
    super::terminal::show_terminal(winc.app(second), "");
    winc.app(second).terminal.tabs[0].process = "vim".into();
    click_project(&mut winc, second, 0);

    let app = winc.app(first);
    let has_item = |app: &mut App, folder: &Path| {
        let items = app.project_worktree_items(folder);
        items.contains(&MenuEntry::Item(MenuCommand::NewWorktree, true))
    };
    assert!(has_item(app, &b) && !has_item(app, &a.join("src")));
    assert!(has_item(app, &b.join("src")), "仓库的子目录也能新建");
    app.run_project_command(MenuCommand::NewWorktree, b.clone());
    winc.settle_for_test();
    let app = winc.app(second);
    super::git::git_wait(app, |app| app.overlays.form_dialog.is_some());
    let dialog = app.overlays.form_dialog.as_mut().unwrap();
    dialog.name.set_text("feat-x");
    let dir = app.new_worktree_dir("feat-x").unwrap();
    app.submit_form_dialog();
    super::git::git_wait(app, |app| app.overlays.form_dialog.is_none());
    winc.settle_for_test();
    // 新项目排进来之后再按仓库归组。
    winc.settle_for_test();

    let shown = *winc
        .keys()
        .iter()
        .find(|k| ![first, second].contains(k))
        .unwrap();
    let app = winc.app(shown);
    assert!(app.frame.renderer.is_some());
    let listed: Vec<_> = app.window_projects().map(Path::to_path_buf).collect();
    assert_eq!(listed, [a.join("src"), b.clone(), dir.clone()]);
    assert_eq!(app.project_checkout(&dir), (Some("feat-x"), true));
    assert_eq!(winc.app(second).terminal.tabs[0].process, "vim");
    for dir in [&a, &b, dir.parent().unwrap()] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// 项目是仓库的子目录时，新工作树打开相同位置的子目录并排在原项目下，同一仓库的其他子目录不
/// 归在一起；起点中没有该子目录时打开根目录并说明。子目录开着时不能移除所在的工作树。
#[cfg(unix)]
#[test]
fn a_worktree_of_a_subfolder_project_opens_the_same_subfolder() {
    let (mut winc, first, a, b) = two_projects("windows-subfolder-worktree");
    if !super::git::make_repo(&b) {
        return;
    }
    winc.app(first).config.git_enabled = Some(true);
    let (project, sibling) = (b.join("app"), b.join("other"));
    for dir in [&project, &sibling] {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("a.txt"), "a\n").unwrap();
    }
    super::git::git_in(&b, &["branch", "old"]);
    super::git::git_in(&b, &["add", "-A"]);
    super::git::git_in(&b, &["commit", "-q", "-m", "子目录"]);
    open_project(&mut winc, first, &project);
    let main = winc.project_key_for_test(&project);
    open_project(&mut winc, main, &sibling);

    // 名称是已有的分支时签出它：`old` 中没有这个子目录。
    let mut create = |name: &str| {
        let shown = winc.shown_for_test();
        let app = winc.app(shown);
        app.run_project_command(MenuCommand::NewWorktree, project.clone());
        winc.settle_for_test();
        let app = winc.app(main);
        super::git::git_wait(app, |app| app.overlays.form_dialog.is_some());
        let dialog = app.overlays.form_dialog.as_mut().unwrap();
        dialog.name.set_text(name);
        let dir = app.new_worktree_dir(name).unwrap();
        app.submit_form_dialog();
        super::git::git_wait(app, |app| app.overlays.form_dialog.is_none());
        winc.settle_for_test();
        winc.settle_for_test();
        dir
    };
    let new = create("feat-x");
    let old = create("old");

    let shown = winc.shown_for_test();
    let app = winc.app(shown);
    assert_eq!(app.editor.root(), Some(old.as_path()));
    assert!(app.notices.take_text().unwrap().contains("app"));
    let opened = new.join("app");
    let listed: Vec<_> = app.window_projects().map(Path::to_path_buf).collect();
    let at = |folder: &Path| listed.iter().position(|f| f == folder).unwrap();
    assert_eq!(at(&opened), at(&project) + 1);
    assert_eq!(app.project_checkout(&opened), (Some("feat-x"), true));
    assert!(!app.project_checkout(&sibling).1 && !app.project_checkout(&old).1);

    // 从后台项目 `app` 的菜单切换工作树：进入相同位置的子目录；其中没有时打开根目录。
    let row = app
        .project_rows()
        .position(|row| matches!(row, ProjectRow::Project(folder) if folder == project));
    app.open_project_row_menu(row.unwrap(), false);
    let mut trees = Vec::new();
    for (command, _) in menu_commands(app) {
        if let MenuCommand::ProjectWorktree(i) = command {
            let label = app.project_worktree_label(i).subtitle.unwrap();
            trees.push((label, app.project_worktree_current(i), command));
        }
    }
    let labels: Vec<_> = trees.iter().map(|(b, on, _)| (b.as_str(), *on)).collect();
    assert_eq!(labels, [("main", true), ("feat-x", false), ("old", false)]);
    app.run_menu_command(trees[1].2);
    winc.settle_for_test();
    let shown = winc.shown_for_test();
    let app = winc.app(shown);
    assert_eq!(app.editor.root(), Some(opened.as_path()));
    assert_eq!(
        app.window_projects().count(),
        listed.len(),
        "切回已打开的项目"
    );

    let app = winc.app(main);
    super::git::git_wait(app, |app| app.git.worktrees.len() == 3);
    let i = app.git.worktrees.iter().position(|w| w.path == new);
    app.remove_worktree(i.unwrap());
    assert!(app.git.branch.running.is_none() && new.exists());
    for dir in [&a, &b, new.parent().unwrap()] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// 经「…」菜单移除后台项目：从列表去掉并关闭它，当前项目继续显示，磁盘上的文件保留。
#[test]
fn removing_a_background_project_keeps_the_current_one_and_the_files() {
    let (mut winc, first, a, b) = two_projects("windows-remove-project");
    open_project(&mut winc, first, &b);
    let second = winc.keys()[1];
    click_project(&mut winc, second, 0);

    let app = winc.app(first);
    let row = winc_layout::project_row(app.layout.projects, 1, 0.0);
    let (_, more) = winc_layout::project_buttons(row);
    click(app, (more.x + more.w / 2.0, more.y + more.h / 2.0));
    app.run_menu_command(MenuCommand::ProjectRemove);
    // 一次处理请求、关闭目录，下一次完成移除。
    winc.settle_for_test();
    winc.settle_for_test();

    assert_eq!(winc.keys(), [first]);
    let app = winc.app(first);
    let src = a.join("src");
    assert_eq!(app.state.recent, std::slice::from_ref(&src));
    assert_eq!(app.editor.root(), Some(src.as_path()));
    assert!(app.frame.renderer.is_some());
    assert!(b.join("src/main.rs").exists());
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}

/// 后台项目中有程序运行时退出：先把它切到前台，确认框才有窗口可显示。
#[cfg(unix)]
#[test]
fn quitting_brings_a_busy_background_project_to_the_front() {
    let (mut winc, first, a, b) = two_projects("windows-quit-busy-project");
    super::terminal::show_terminal(winc.app(first), "");
    winc.app(first).terminal.tabs[0].process = "vim".into();
    open_project(&mut winc, first, &b);
    let second = winc.keys()[1];
    assert!(winc.app(first).frame.renderer.is_none());

    winc.app(second).request_quit();
    winc.settle_for_test();

    assert!(winc.app(first).frame.renderer.is_some());
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}

/// 重启后其余项目按原来的顺序回到列表中，第一次点到时才打开。
#[test]
fn restored_projects_keep_their_order_and_open_when_first_shown() {
    let (mut winc, first, a, b) = two_projects("windows-restore-projects");
    let current = winc.app(first).session_path().unwrap().to_path_buf();
    let saved = vec![current.clone(), b.clone()];
    winc.restore_projects(vec![saved.clone()], std::slice::from_ref(&current));
    winc.settle_for_test();

    let second = winc.keys()[1];
    let listed: Vec<_> = (winc.app(first).window_projects())
        .map(Path::to_path_buf)
        .collect();
    assert_eq!(listed, saved);
    assert!(winc.app(second).editor.root().is_none());
    // 从别处打开同一目录时找到占位项目，不另开一份。
    assert!(winc.app(first).focus_window_with(&b));
    winc.settle_for_test();
    // 退出时记下的顺序不随当前项目改变。
    winc.record_exit_for_test();
    assert_eq!(winc.project_groups_for_test(), [saved]);

    click_project(&mut winc, first, 1);

    assert_eq!(winc.app(second).editor.root(), Some(b.as_path()));
    assert!(winc.app(second).frame.renderer.is_some());
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}

/// 同一仓库的工作树排在主工作树下缩进显示；快捷键按列表顺序切换项目。
#[test]
fn worktrees_group_under_the_main_one_and_projects_step_in_list_order() {
    let (mut winc, first, a, b) = two_projects("windows-worktree-group");
    let c = search_folder("windows-worktree-group-c");
    // 打开 a（`two_projects` 开的是它的 src）、c、b，其中 b 是 a/src 的工作树。
    let main = a.join("src");
    let linked = main.join(".git/worktrees/b");
    std::fs::create_dir_all(&linked).unwrap();
    std::fs::write(main.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(linked.join("HEAD"), "ref: refs/heads/feat/x\n").unwrap();
    std::fs::write(linked.join("commondir"), "../..\n").unwrap();
    std::fs::write(b.join(".git"), format!("gitdir: {}\n", linked.display())).unwrap();
    winc.forget_checkouts_for_test();
    open_project(&mut winc, first, &c);
    let second = winc.keys()[1];
    open_project(&mut winc, second, &b);
    let third = winc.keys()[1];

    let app = winc.app(third);
    let listed: Vec<_> = app.window_projects().map(Path::to_path_buf).collect();
    assert_eq!(listed, [main.clone(), b.clone(), c.clone()]);
    assert_eq!(app.project_checkout(&main), (Some("main"), false));
    assert_eq!(app.project_checkout(&b), (Some("feat/x"), true));
    super::shoot_if_asked(app, "project-list-worktrees");

    app.run_action(winc_keymap::Action::NextProject);
    winc.settle_for_test();
    let shown = winc.app(second);
    assert_eq!(shown.session_path(), Some(c.as_path()));
    assert!(shown.frame.renderer.is_some());
    for dir in [a, b, c] {
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// 后台项目当前选中的终端发出通知：列表中记为未看，并转给正在显示的项目提示。
#[cfg(unix)]
#[test]
fn an_alert_from_a_background_project_reaches_the_shown_one() {
    let (mut winc, first, a, b) = two_projects("windows-background-alert");
    super::terminal::show_terminal(winc.app(first), "");
    open_project(&mut winc, first, &b);
    let second = winc.keys()[1];

    // 不在前台时提示留到回到窗口时显示，这里据此检查内容。
    winc.app(second).window.focused = false;
    let id = winc.app(first).terminal.tabs[0].id;
    winc.app(first).terminal_alert(id, Some("构建完成".into()));
    winc.settle_for_test();

    let app = winc.app(second);
    let folder = app.link.projects[0].folder.clone();
    assert!(app.project_mark(&folder).is_some());
    let notice = app.terminal.pending_notice.as_deref();
    assert!(notice.is_some_and(|notice| notice.contains("构建完成")));
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}

/// 在项目列表中关闭后台项目里运行着程序的终端：先切到该项目确认，不直接关闭。
#[cfg(unix)]
#[test]
fn closing_a_busy_background_terminal_brings_its_project_to_the_front() {
    let (mut winc, first, a, b) = two_projects("windows-close-busy-terminal");
    super::terminal::show_terminal(winc.app(first), "");
    winc.app(first).terminal.tabs[0].process = "vim".into();
    open_project(&mut winc, first, &b);
    let second = winc.keys()[1];

    let app = winc.app(second);
    // 第一行是刚切到的项目，其后是另一个项目和它的终端。
    let row = winc_layout::project_row(app.layout.projects, 1, 0.0);
    let (_, close) = winc_layout::project_buttons(row);
    click(app, (close.x + close.w / 2.0, close.y + close.h / 2.0));
    winc.settle_for_test();

    assert!(winc.app(first).frame.renderer.is_some());
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}

/// 关闭了热退出时退出：后台项目中未保存的内容要询问，先切到前台。
#[test]
fn quitting_asks_about_unsaved_changes_in_a_background_project() {
    let (mut winc, first, a, b) = two_projects("windows-quit-unsaved-project");
    winc.app(first).config.hot_exit = Some(false);
    winc.app(first).run(Command::Insert("// 未保存\n".into()));
    open_project(&mut winc, first, &b);
    let second = winc.keys()[1];

    winc.app(second).request_quit();
    winc.settle_for_test();

    assert!(winc.app(first).frame.renderer.is_some());
    assert!(winc.app(first).awaits_save_choice());
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}

/// 关闭窗口时后台项目一并关闭。其他平台上关闭最后一个窗口即退出，走退出流程。
#[cfg(target_os = "macos")]
#[test]
fn closing_the_window_also_closes_background_projects() {
    let (mut winc, first, a, b) = two_projects("windows-close-with-projects");
    open_project(&mut winc, first, &b);
    let second = winc.keys()[1];

    winc.app(second).request_close_window();
    winc.settle_for_test();
    winc.settle_for_test();

    assert_eq!(winc.keys(), [second]);
    assert!(winc.app(second).window.hidden);
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}

/// 放弃修改地关闭窗口（`:qa!`）同样关闭后台项目，不留下切不回去的会话。
#[cfg(target_os = "macos")]
#[test]
fn discarding_the_window_also_closes_background_projects() {
    let (mut winc, first, a, b) = two_projects("windows-discard-with-projects");
    open_project(&mut winc, first, &b);
    let second = winc.keys()[1];

    winc.app(second).close_window(true);
    winc.settle_for_test();
    winc.settle_for_test();

    assert_eq!(winc.keys(), [second]);
    assert!(winc.app(second).window.hidden);
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}

/// 右键后台项目的终端行选「重命名标题」：切到该项目，输入框里是原来的名称。
#[cfg(unix)]
#[test]
fn renaming_a_listed_terminal_from_its_menu_starts_with_the_old_name() {
    let (mut winc, first, a, b) = two_projects("windows-rename-terminal");
    super::terminal::show_terminal(winc.app(first), "");
    winc.app(first).terminal.tabs[0].name = "构建".into();
    open_project(&mut winc, first, &b);
    let second = winc.keys()[1];

    let app = winc.app(second);
    app.open_project_row_menu(1, false);
    app.run_menu_command(MenuCommand::ProjectTerminalRename);
    winc.settle_for_test();

    let app = winc.app(first);
    assert!(app.frame.renderer.is_some());
    assert!(app.terminal.rename_in_list);
    assert_eq!(app.terminal.rename.as_ref().unwrap().1.text(), "构建");
    shoot_if_asked(app, "project-list-terminal-rename");
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}

/// 点项目名后的箭头收起终端行，不切换项目；再点展开。
#[cfg(unix)]
#[test]
fn the_project_chevron_collapses_and_expands_its_terminals() {
    let (mut winc, key, a, b) = two_projects("windows-collapse-project");
    super::terminal::show_terminal(winc.app(key), "");
    winc.settle_for_test();
    let app = winc.app(key);
    let rows = app.project_rows().count();
    assert_eq!(rows, 2);

    for expected in [rows - 1, rows] {
        shoot(app, "project-list-collapse");
        let toggle = app.link.project_toggles[0].1;
        click(app, (toggle.x + toggle.w / 2.0, toggle.y + toggle.h / 2.0));
        assert_eq!(app.project_rows().count(), expected);
    }
    winc.settle_for_test();
    assert_eq!(winc.keys(), [key]);
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}

/// 项目列表栏与侧栏、终端面板、插件面板同时打开时的布局截图。
#[cfg(unix)]
#[test]
#[ignore = "只用于截图"]
fn project_list_beside_every_panel() {
    let (mut winc, key, a, b) = two_projects("windows-project-list-shot");
    let app = winc.app(key);
    shoot(app, "project-list");
    super::terminal::show_terminal(app, "$ cargo test\r\n");
    winc.settle_for_test();
    let app = winc.app(key);
    app.plugins = Some(Box::default());
    app.code_fake_file_page("acme.panel", "chat", &[]);
    app.fake_panel_page("acme.panel");
    app.relayout();
    shoot(app, "project-list-panels");
    app.toggle_sidebar();
    app.relayout();
    shoot(app, "project-list-sidebar-closed");
    let row = winc_layout::project_row(app.layout.projects, 0, 0.0);
    let (_, more) = winc_layout::project_buttons(row);
    click(app, (more.x + more.w / 2.0, more.y + more.h / 2.0));
    shoot(app, "project-list-menu");
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}

/// 顶栏的开关隐藏、显示列表栏并记入状态；「添加项目」选中的目录加入列表并显示。
#[test]
fn project_list_can_be_toggled_and_extended() {
    let (mut winc, first, a, b) = two_projects("windows-toggle-project-list");
    let app = winc.app(first);
    for hidden in [true, false] {
        let button = app.layout.projects_toggle;
        click(app, (button.x + button.w / 2.0, button.y + button.h / 2.0));
        assert_eq!(app.state.projects_hidden, hidden);
        assert_eq!(app.layout.projects.w == 0.0, hidden);
        assert!(app.layout.sidebar_button.x >= app.layout.projects_toggle.right());
    }
    super::shoot_if_asked(app, "project-list");
    let added = search_folder("windows-toggle-project-list-c");
    app.add_picked_project(added.clone());
    winc.settle_for_test();
    let shown = winc.keys()[1];
    let app = winc.app(shown);
    assert_eq!(app.editor.root(), Some(added.as_path()));
    assert_eq!(app.state.recent[0], added);
    // 目录选定时发起的项目已在后台：仍然打开。
    let late = search_folder("windows-toggle-project-list-d");
    winc.app(first).add_picked_project(late.clone());
    winc.settle_for_test();
    let shown = winc.keys()[2];
    assert_eq!(winc.app(shown).editor.root(), Some(late.as_path()));
    for dir in [a, b, added, late] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// 列表放不下时可以滚动：滚到底后点击命中的是画在该处的那一行。
#[test]
fn a_scrolled_project_list_hits_the_row_under_the_pointer() {
    let (mut winc, first, a, b) = two_projects("windows-scroll-projects");
    let app = winc.app(first);
    app.link.projects = (0..100)
        .map(|i| crate::app::workspace::project_list::ProjectView {
            folder: PathBuf::from(format!("/projects/{i}")),
            terminals: Vec::new(),
            here: true,
            branch: None,
            nested: false,
        })
        .collect();
    app.relayout();
    let count = app.project_rows().count();
    app.scroll_project_list(f32::MAX);

    let body = winc_layout::project_body(app.layout.projects);
    let last = app.project_at(body.x + body.w / 2.0, body.bottom() - 1.0);
    assert_eq!(last, Some(count - 1));
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}

/// 项目面板调整顺序后切换项目不重排；「关闭」的项目仍留在最近列表中，不会随即重新打开。
#[test]
fn the_project_picker_reorders_and_closes_without_forgetting() {
    use crate::app::PickerPart;
    use crate::app::workspace::project_picker::ProjectAction;
    let (mut winc, first, a, b) = two_projects("windows-project-picker");
    open_project(&mut winc, first, &b);
    let second = winc.keys()[1];
    let src = a.join("src");
    let order = |winc: &mut Winc| {
        let app = winc.app(second);
        app.window_projects()
            .map(Path::to_path_buf)
            .collect::<Vec<_>>()
    };
    assert_eq!(order(&mut winc), [src.clone(), b.clone()]);

    // 行依次是分组标题、a、b：把 b 上移。
    let app = winc.app(second);
    app.open_project_picker();
    app.overlays.picker.selected = 1;
    super::shoot_if_asked(app, "project-picker");
    // 选中项跟着项目走，回车不会打开换到原行号上的另一个项目。
    app.overlays.picker.selected = 2;
    app.press_picker_part(PickerPart::Project(2, ProjectAction::Up));
    winc.settle_for_test();
    assert_eq!(order(&mut winc), [b.clone(), src.clone()]);
    assert_eq!(winc.app(second).overlays.picker.selected, 1);

    // 关闭正在显示的 b：切到同组的 a，b 仍在最近列表中。
    let app = winc.app(second);
    app.press_picker_part(PickerPart::Project(1, ProjectAction::Close));
    winc.settle_for_test();
    winc.settle_for_test();
    assert_eq!(winc.keys(), [first]);
    let app = winc.app(first);
    assert_eq!(app.editor.root(), Some(src.as_path()));
    assert!(app.state.recent.contains(&b));
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}

/// 关闭后台项目后回到原来显示的项目。
#[test]
fn closing_a_background_project_returns_to_the_shown_one() {
    let (mut winc, first, a, b) = two_projects("windows-close-returns");
    open_project(&mut winc, first, &b);
    let second = winc.keys()[1];
    let c = search_folder("windows-close-returns-c");
    winc.app(second).add_picked_project(c.clone());
    winc.settle_for_test();
    let third = winc.keys()[2];

    winc.app(third).open_project_picker();
    // 行依次是分组标题、a、b、c：关闭后台的 b。
    let close = crate::app::PickerPart::Project(
        2,
        crate::app::workspace::project_picker::ProjectAction::Close,
    );
    winc.app(third).press_picker_part(close);
    winc.settle_for_test();
    winc.settle_for_test();

    assert_eq!(winc.keys(), [first, third]);
    assert!(winc.app(third).frame.renderer.is_some());
    for dir in [a, b, c] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// 开着文件时点项目名弹出项目面板，再点一次收起。
#[test]
fn clicking_the_project_name_toggles_the_picker() {
    let (mut winc, first, a, b) = two_projects("windows-click-name");
    let app = winc.app(first);
    // 项目名的点击区域在绘制时记下。
    super::shoot_if_asked(app, "project-picker-before-click");
    let hit = app.hits.project;
    let at = (hit.right() - 6.0, hit.y + hit.h / 2.0);
    click(app, at);
    assert!(app.overlays.picker.project_items().is_some() && app.overlays.picker.open);
    super::shoot_if_asked(app, "project-picker-click");
    app.pointer.last_click = None;
    click(app, at);
    assert!(!app.overlays.picker.open);
    let _ = std::fs::remove_dir_all(&a);
    let _ = std::fs::remove_dir_all(&b);
}
