# 子目录项目新建工作树后打开对应子目录并归组

记录于 2026-12-31，同日实现。

## 背景

项目列表的右键菜单已有「新建工作树…」。项目是仓库的子目录时
（例：仓库 `trnapp_electron` 中的 `electron-webcache_base`）有两处不足：

- 建好后打开的是新工作树的根目录，不是对应的子目录。
- 新工作树不缩进排在原项目下，也不显示分支。

## 目标

1. 从子目录项目新建工作树后，打开新工作树中相同相对路径的子目录。
2. 该项目归到原项目所在的仓库组，缩进显示。

## 位置

- 打开：`crates/winc-app/src/app/git/worktree.rs` 的 `worktree_done`（`Then::Created`）和
  `open_worktree`（对话框中填了已签出的分支）；仓库状态过期时走 `app/git/branch.rs` 的
  `poll_branch_ops`。
- 归组：`crates/winc-app/src/winc/checkouts.rs` 的 `refresh_checkouts`、`repo_blocks`；
  `winc_editor::git::checkout` 只认工作树根目录，子目录需先用 `find_root` 找到根目录。

## 已确定的规则

- 新工作树中没有该子目录时打开工作树根目录并提示；此时不归组。
- 按“同一仓库 + 相同子目录”归组，同一仓库的不同子目录互不归组，因此每组仍只有一个主项目，上移、
  下移的判断不变。
- 对话框中填的分支已在别的工作树签出时，同样打开其中对应的子目录；远端工作树例外，仍打开根目录
  （界面线程上不能查远端目录）。
- `winc/worktreeCreated` 插件通知中的目录仍为工作树根目录。
- 命令面板等入口共用同一流程，行为一起改变。
- 工作树中的子目录在别的项目中开着时，同样不能移除该工作树。

## 验证

`app/snapshot/windows.rs` 的 `a_worktree_of_a_subfolder_project_opens_the_same_subfolder`。
